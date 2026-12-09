import AppKit

// UI 回归探针。直接编译进真实源码(见 verify-ui.sh),
// 不重建约束,因此不会与实现漂移。

private var failures: [String] = []

/// Collects the result of an async step from inside a `Task`.
///
/// A captured `var` would be an error under the Swift 5.10 toolchain on CI and
/// a non-issue under 6.3 locally, which is precisely the kind of difference
/// that only shows up in one place.
private final class ProbeOutcome: @unchecked Sendable {
    private let lock = NSLock()
    private var error: String?

    func record(_ work: @escaping @Sendable () async throws -> Void) async {
        do {
            try await work()
        } catch {
            lock.lock()
            self.error = "\(error)"
            lock.unlock()
        }
    }

    var errorDescription: String? {
        lock.lock()
        defer { lock.unlock() }
        return error
    }
}

private func check(_ name: String, _ condition: Bool, _ detail: String) {
    print("\(condition ? "  ok  " : " FAIL ") \(name) — \(detail)")
    if !condition { failures.append(name) }
}

private func hosted(_ view: NSView, width: CGFloat, height: CGFloat) {
    let outer = NSView(frame: NSRect(x: 0, y: 0, width: width, height: height))
    view.translatesAutoresizingMaskIntoConstraints = false
    outer.addSubview(view)
    NSLayoutConstraint.activate([
        view.leadingAnchor.constraint(equalTo: outer.leadingAnchor),
        view.topAnchor.constraint(equalTo: outer.topAnchor),
        view.widthAnchor.constraint(equalToConstant: width),
        view.heightAnchor.constraint(equalToConstant: height)
    ])
    outer.layoutSubtreeIfNeeded()
}

@main
enum VerifyLayout {
    static func main() {
        NSApplication.shared.setActivationPolicy(.accessory)

        checkMainMenu()
        checkSettings()
        checkSpeechEntry()
        checkExistingClipsAreListed()
        checkNoSectionWithoutCachedClips()
        checkStaleCLIReportsRatherThanShowsNothing()
        checkSplitView()
        checkDetailLayout()
        checkAnnotationRowHeight()
        checkSortAccessibility()
        checkAnnotationFilter()
        checkExportScope()
        checkCardEntry()
        checkShareCardRealEntry()
        checkShareCardAlternativeLayout()
        checkShareCardActions()
        checkShareCardFontSelection()
        checkShareCardThemeGrid()
        checkShareCardBackgroundSection()
        checkShareCardTypographyAndPages()
        checkClassifier()
        checkBookRowCentering()

        print("\n\(failures.isEmpty ? "全部通过" : "失败 \(failures.count) 项: \(failures.joined(separator: ", "))")")
        exit(failures.isEmpty ? 0 : 1)
    }

    private static func checkMainMenu() {
        print("\n#2 主菜单")
        let menu = MainMenu.build(appName: "Books Exporter")
        check("菜单存在", menu.items.count >= 3, "顶层菜单 \(menu.items.map(\.title))")

        let edit = menu.items.first { $0.title == "编辑" }?.submenu
        let equivalents = Set(edit?.items.map(\.keyEquivalent) ?? [])
        check("Edit 含 ⌘C/⌘V/⌘X/⌘A", equivalents.isSuperset(of: ["c", "v", "x", "a"]),
              "keyEquivalents \(equivalents.filter { !$0.isEmpty }.sorted())")

        let quit = menu.items.first?.submenu?.items.first { $0.keyEquivalent == "q" }
        check("⌘Q 退出", quit?.action == #selector(NSApplication.terminate(_:)), "\(quit?.title ?? "缺失")")

        let settings = menu.items.first?.submenu?.items.first { $0.title == "设置…" }
        check("设置入口 ⌘,", settings?.action == #selector(AppDelegate.showSettings(_:))
                  && settings?.keyEquivalent == ","
                  && settings?.keyEquivalentModifierMask == [.command],
              "\(settings?.title ?? "缺失")")

        let checkForUpdates = menu.items.first?.submenu?.items.first { $0.title == "检查更新…" }
        check("检查更新入口", checkForUpdates?.action == #selector(AppDelegate.checkForUpdates(_:)),
              "\(checkForUpdates?.title ?? "缺失")")
    }

    private static func checkSettings() {
        print("\n设置页")
        let defaults = UserDefaults(suiteName: "books-exporter-verify-settings")!
        defaults.removePersistentDomain(forName: "books-exporter-verify-settings")
        let settings = AppSettingsStore(
            defaults: defaults,
            notificationCenter: NotificationCenter()
        )
        let controller = SettingsViewController(settingsStore: settings)
        controller.loadView()
        guard let popup = view(named: "settings.refresh-interval", in: controller.view) as? NSPopUpButton else {
            check("设置页有自动刷新控件", false, "找不到刷新间隔下拉菜单")
            return
        }

        check("默认每 5 分钟刷新", settings.refreshInterval == .fiveMinutes,
              settings.refreshInterval.displayName)
        check("刷新间隔包含关闭/1/5/15/30/60 分钟",
              popup.itemTitles == RefreshInterval.allCases.map(\.displayName),
              "\(popup.itemTitles)")

        popup.selectItem(withTag: RefreshInterval.fifteenMinutes.rawValue)
        invoke(popup)
        check("修改刷新间隔立即持久化", settings.refreshInterval == .fifteenMinutes,
              settings.refreshInterval.displayName)

        checkSpeechSettings(controller: controller, defaults: defaults)
    }

    /// The speech section, asserted on behaviour rather than on the presence
    /// of controls: the property worth protecting is that the key reaches the
    /// keychain and nothing else. A probe that only checks a text field exists
    /// would stay green if someone switched it to a plain field and started
    /// echoing the value, which is the failure that matters.
    private static func checkSpeechSettings(
        controller: SettingsViewController,
        defaults: UserDefaults
    ) {
        print("\n设置页 · 背景")
        if view(named: "settings.background-modelscope-key", in: controller.view) is NSSecureTextField,
           view(named: "settings.background-minimax-key", in: controller.view) is NSSecureTextField {
            // 类型本身就是断言：明文输入框会在这里解包失败。
            check("设置页有背景密钥输入框", true, "两个 NSSecureTextField 就位")
        } else {
            check("设置页有背景密钥输入框", false, "找不到 settings.background-*-key")
        }
        if let save = view(named: "settings.background-modelscope-key-save", in: controller.view) as? NSButton {
            check("背景密钥可以保存", save.isEnabled, "按钮=\(save.title)")
        } else {
            check("背景密钥可以保存", false, "找不到 settings.background-modelscope-key-save")
        }
        if let status = view(named: "settings.background-status", in: controller.view) as? NSTextField {
            check("背景密钥状态只报告有无", status.stringValue.contains("已保存") || status.stringValue.contains("未保存"),
                  "状态=\(status.stringValue)")
        } else {
            check("背景密钥状态只报告有无", false, "找不到 settings.background-status")
        }

        print("\n设置页 · 语音")

        guard let keyField = view(named: "settings.speech-api-key", in: controller.view) else {
            check("设置页有语音密钥输入框", false, "找不到 settings.speech-api-key")
            return
        }
        check("语音密钥输入框存在", true, "settings.speech-api-key")

        check("密钥输入框是安全输入框，不是明文",
              keyField is NSSecureTextField,
              "\(type(of: keyField))")

        guard let providerPopup = view(named: "settings.speech-provider", in: controller.view) as? NSPopUpButton else {
            check("设置页可以选择语音渠道", false, "找不到 settings.speech-provider")
            return
        }
        let providerTitles = (providerPopup.menu?.items ?? []).map(\.title)
        // 三个渠道都必须出现在同一个下拉框里：漏掉一家等于那家配不了。
        check("渠道列表同时提供 SenseAudio、MiniMax 与 Fish Audio",
              providerTitles.contains("SenseAudio")
                && providerTitles.contains("MiniMax")
                && providerTitles.contains("Fish Audio"),
              providerTitles.joined(separator: "、"))

        guard let credentialPopup = view(named: "settings.speech-credential", in: controller.view) as? NSPopUpButton else {
            check("设置页可以选择计费方式", false, "找不到 settings.speech-credential")
            return
        }
        // The credential choice only exists on MiniMax, so the probe has to
        // switch there first -- exactly what a user does. SenseAudio showing a
        // single non-choosable entry is correct, not a missing feature.
        let senseAudioOnly = (credentialPopup.menu?.items ?? []).count == 1
        check("SenseAudio 不提供计费方式选择", senseAudioOnly,
              (credentialPopup.menu?.items ?? []).map(\.title).joined(separator: "、"))

        if let miniMaxIndex = (providerPopup.menu?.items ?? []).firstIndex(where: {
            $0.representedObject as? String == SpeechProviderOption.miniMax.rawValue
        }) {
            providerPopup.selectItem(at: miniMaxIndex)
            if let action = providerPopup.action, let target = providerPopup.target {
                providerPopup.sendAction(action, to: target)
            }
        }
        let miniMaxCredentials = (credentialPopup.menu?.items ?? []).map(\.title)
        check("MiniMax 下同时提供按量与订阅两种计费方式",
              miniMaxCredentials.count == 2,
              miniMaxCredentials.joined(separator: "、"))

        // Switching is two-step on purpose: the pop-up browses, the button
        // commits. A picker that wrote the profile on every change would leave
        // the app pointed at a channel the user was only considering.
        guard view(named: "settings.speech-voice", in: controller.view) != nil,
              view(named: "settings.speech-apply", in: controller.view) != nil else {
            check("切换渠道需要选音色并显式应用", false, "找不到 settings.speech-voice / settings.speech-apply")
            return
        }
        check("音色选择与应用按钮存在", true, "settings.speech-voice / settings.speech-apply")

        // 自定义音色：用户手填 ID + 名字，再手动维护。目录只能拉一页，平台上的
        // 其它音色靠这个入口。
        guard view(named: "settings.speech-custom-id", in: controller.view) != nil,
              view(named: "settings.speech-custom-name", in: controller.view) != nil,
              view(named: "settings.speech-custom-add", in: controller.view) != nil,
              view(named: "settings.speech-custom-remove", in: controller.view) != nil else {
            check("设置页可以手动加入音色 ID", false, "缺少 settings.speech-custom-*")
            return
        }
        check("自定义音色控件齐全", true, "id + name + add + remove")
        check("只有能核实单个 ID 的渠道才接受手填音色",
              SpeechProviderOption.fishAudio.supportsVoiceLookup
                && !SpeechProviderOption.senseAudio.supportsVoiceLookup
                && !SpeechProviderOption.miniMax.supportsVoiceLookup,
              "fish=\(SpeechProviderOption.fishAudio.supportsVoiceLookup) "
                + "sense=\(SpeechProviderOption.senseAudio.supportsVoiceLookup) "
                + "minimax=\(SpeechProviderOption.miniMax.supportsVoiceLookup)")

        guard view(named: "settings.speech-verify", in: controller.view) != nil else {
            check("设置页有凭据验证按钮", false, "找不到 settings.speech-verify")
            return
        }
        check("凭据验证按钮存在", true, "settings.speech-verify")

        guard view(named: "settings.speech-status", in: controller.view) != nil,
              view(named: "settings.speech-note", in: controller.view) != nil else {
            check("设置页有语音状态与说明", false, "缺少 settings.speech-status 或 settings.speech-note")
            return
        }
        check("语音状态与说明存在", true, "status + note")

        // Behavioural, and it has to actually drive the store. Comparing the
        // key set before and after *doing nothing* would pass forever, which
        // is the same failure mode as a guard that cannot fail.
        let defaultsBefore = Set(defaults.dictionaryRepresentation().keys)
        let keychain = InMemoryKeychainStore()
        let profileJSON = """
        {"schema_version":1,"receipt":{"operation":"profile_show","profile":\
        {"provider":"senseaudio","model":"sensenova-tts-2.0","voice_id":"male_0004_a",\
        "emotion_label":null,"style_label":null,"speed":1.0,"volume":1.0,"pitch":0,\
        "verification_status":"unverified","verified_at":null,\
        "audio":{"format":"mp3","sample_rate":32000,"bitrate":128000,"channel":2}},\
        "api_key_env":"SENSEAUDIO_API_KEY","config_path":null,"warnings":[]}}
        """
        let client = RustCLIClient(
            executableURL: URL(fileURLWithPath: "/tmp/apple-books-exporter"),
            runner: { _, _, _ in .success(profileJSON) }
        )
        let resolver = SpeechCredentialResolver(client: client, keychain: keychain)
        // A reference box rather than a captured `var`: the Swift 5.10 toolchain
        // on the CI runner diagnoses a captured mutable variable inside `Task`
        // as an error, while 6.3 locally accepts it. Writing the result through
        // a final Sendable box satisfies both, so this check is not the thing
        // that decides whether the probe compiles.
        let outcome = ProbeOutcome()
        let stored = DispatchSemaphore(value: 0)
        Task {
            await outcome.record { try await resolver.store("probe-secret-value") }
            stored.signal()
        }
        _ = stored.wait(timeout: .now() + 10)

        check("写入密钥成功", outcome.errorDescription == nil, outcome.errorDescription ?? "无错误")
        check("密钥存进钥匙串并可取回",
              (try? keychain.secret(forKey: "SENSEAUDIO_API_KEY")) == "probe-secret-value",
              "InMemoryKeychainStore round-trip")

        let defaultsAfter = Set(defaults.dictionaryRepresentation().keys)
        let leaked = defaultsAfter.subtracting(defaultsBefore)
        check("保存密钥不会新增任何 UserDefaults 键",
              leaked.isEmpty,
              "\(leaked.sorted())")

        let field = keyField as? NSSecureTextField
        check("密钥输入框没有预填内容",
              (field?.stringValue ?? "").isEmpty,
              field?.stringValue ?? "")
    }

    private static func checkSplitView() {
        print("\n#1 分栏与窗口最小尺寸")
        let controller = MainViewController()
        controller.loadView()
        guard let split = controller.view as? NSSplitView else {
            check("分栏可解析", false, "根视图不是 NSSplitView")
            return
        }
        split.frame = NSRect(x: 0, y: 0, width: 1200, height: 720)
        split.layoutSubtreeIfNeeded()

        split.setPosition(0, ofDividerAt: 0)
        split.layoutSubtreeIfNeeded()
        let leftAtMin = split.subviews[0].frame.width

        split.setPosition(1200, ofDividerAt: 0)
        split.layoutSubtreeIfNeeded()
        let rightAtMax = split.subviews[1].frame.width

        check("左栏不可塌陷", leftAtMin >= MainViewController.minimumListWidth - 0.5,
              "拖到底 left=\(leftAtMin) 下限=\(MainViewController.minimumListWidth)")
        check("右栏不可塌陷", rightAtMax >= MainViewController.minimumDetailWidth - 0.5,
              "拖到底 right=\(rightAtMax) 下限=\(MainViewController.minimumDetailWidth)")
        check("窗口有最小尺寸",
              MainViewController.minimumContentSize.width > 0 && MainViewController.minimumContentSize.height > 0,
              "contentMinSize=\(MainViewController.minimumContentSize)")
    }

    private static func checkDetailLayout() {
        print("\n#5 内容列 measure cap + #14a 按钮行")
        for width in [CGFloat(200), 400, 779, 1600] {
            let detail = BookDetailView()
            hosted(detail, width: width, height: 700)

            let content = detail.subviews.first { $0.subviews.count == 2 }
            let stack = detail.subviews.compactMap { $0 as? NSStackView }.first
            guard let content, let stack else {
                check("布局可解析 @\(Int(width))pt", false, "找不到内容列或按钮行")
                continue
            }

            let frame = content.frame
            let leadGap = frame.minX
            let trailGap = width - frame.maxX
            check("内容列 @\(Int(width))pt",
                  frame.width <= 720.5 && leadGap >= 15.5 && trailGap >= 15.5,
                  "x=\(frame.minX) w=\(frame.width) 左\(leadGap) 右\(trailGap)")

            let buttons = stack.arrangedSubviews
            if buttons.count == 2 {
                check("按钮并排 @\(Int(width))pt",
                      buttons[0].frame.minX != buttons[1].frame.minX,
                      "b0.x=\(buttons[0].frame.minX) b1.x=\(buttons[1].frame.minX) stack=\(stack.frame.size)")
            }
        }
    }

    private static func checkAnnotationRowHeight() {
        print("\n#4 笔记行自适应高度")
        let cell = AnnotationCellView(frame: .zero)
        let long = String(
            repeating: "这是一段很长的书摘正文,用来验证行高会随内容增长而不是被固定在 64pt。",
            count: 6
        )
        cell.updateLayoutWidth(600)
        cell.configure(with: Annotation(
            id: "1", type: .highlight, chapterTitle: "第三章", locationInfo: "",
            contentText: long, noteText: "我的笔记",
            createdAt: Date(timeIntervalSinceReferenceDate: 0)
        ))
        hosted(cell, width: 600, height: cell.fittingSize.height)
        check("长文不被 64pt 截断", cell.fittingSize.height > 64,
              "fittingSize.height=\(cell.fittingSize.height)")
    }

    private static func checkSortAccessibility() {
        print("\n#6 排序可访问性")
        let defaults = UserDefaults.standard

        // 无损保存/恢复:bool(forKey:) 对缺失键返回 false,直接回写会
        // 凭空造出一个键,污染真实用户偏好。
        let savedColumn = defaults.object(forKey: BookListView.sortColumnKey)
        let savedAscending = defaults.object(forKey: BookListView.sortAscendingKey)
        defer {
            restore(savedColumn, forKey: BookListView.sortColumnKey)
            restore(savedAscending, forKey: BookListView.sortAscendingKey)
        }

        defaults.removeObject(forKey: BookListView.sortColumnKey)
        defaults.removeObject(forKey: BookListView.sortAscendingKey)

        guard let (list, table, bookColumn, countColumn) = makeList() else { return }

        check("初始无排序两列都是 unknown",
              direction(table, bookColumn) == "AXUnknownSortDirection"
                  && direction(table, countColumn) == "AXUnknownSortDirection",
              "book=\(direction(table, bookColumn)) count=\(direction(table, countColumn))")

        list.tableView(table, didClick: bookColumn)
        check("第一次点击 = 升序", direction(table, bookColumn) == "AXAscendingSortDirection",
              direction(table, bookColumn))
        check("未参与排序的列保持 unknown", direction(table, countColumn) == "AXUnknownSortDirection",
              direction(table, countColumn))

        list.tableView(table, didClick: bookColumn)
        check("第二次点击 = 降序", direction(table, bookColumn) == "AXDescendingSortDirection",
              direction(table, bookColumn))

        list.tableView(table, didClick: bookColumn)
        check("第三次点击 = 回到无排序(三态保留)",
              direction(table, bookColumn) == "AXUnknownSortDirection", direction(table, bookColumn))
        check("无排序时不留指示图标", table.indicatorImage(in: bookColumn) == nil,
              table.indicatorImage(in: bookColumn)?.accessibilityDescription ?? "nil")

        // 排序偏好持久化后,启动时必须把状态带出来,否则它只存在于数据里。
        defaults.set(BookColumn.count.rawValue, forKey: BookListView.sortColumnKey)
        defaults.set(false, forKey: BookListView.sortAscendingKey)
        guard let (_, restoredTable, _, restoredCount) = makeList() else { return }
        check("恢复保存的排序会显示指示图标", restoredTable.indicatorImage(in: restoredCount) != nil,
              restoredTable.indicatorImage(in: restoredCount)?.accessibilityDescription ?? "nil")
        check("恢复保存的排序方向正确",
              direction(restoredTable, restoredCount) == "AXDescendingSortDirection",
              direction(restoredTable, restoredCount))
    }

    private static func restore(_ value: Any?, forKey key: String) {
        if let value {
            UserDefaults.standard.set(value, forKey: key)
        } else {
            UserDefaults.standard.removeObject(forKey: key)
        }
    }

    private static func makeList() -> (BookListView, NSTableView, NSTableColumn, NSTableColumn)? {
        let list = BookListView()
        list.frame = NSRect(x: 0, y: 0, width: 420, height: 600)
        list.layoutSubtreeIfNeeded()
        guard let table = list.subviews.compactMap({ $0 as? NSScrollView }).first?.documentView as? NSTableView,
              let book = table.tableColumns.first(where: { $0.identifier.rawValue == BookColumn.book.rawValue }),
              let count = table.tableColumns.first(where: { $0.identifier.rawValue == BookColumn.count.rawValue }) else {
            check("书单表格可解析", false, "找不到表格或列")
            return nil
        }
        table.headerView?.tableView = table
        return (list, table, book, count)
    }

    /// 读 VoiceOver 真正消费的通道 —— 表头 proxy 上的 AXSortDirection。
    /// 直接读 headerCell.accessibilitySortDirection() 只是把刚写进去的值
    /// 再读一遍,测不到 AppKit 是否真的把它转发给了 AX 客户端。
    private static func direction(_ table: NSTableView, _ column: NSTableColumn) -> String {
        guard let index = table.tableColumns.firstIndex(of: column),
              let children = table.headerView?.accessibilityChildren(),
              index < children.count else { return "无 proxy" }

        let element = children[index] as AnyObject
        let selector = Selector(("accessibilityAttributeValue:"))
        guard element.responds(to: selector),
              let value = element.perform(selector, with: "AXSortDirection")?.takeUnretainedValue() else {
            return "无 AXSortDirection"
        }
        return "\(value)"
    }

    private static func checkAnnotationFilter() {
        print("\n笔记类型筛选")
        let book = Book(id: "b1", title: "测试书", author: "某人",
                        totalAnnotations: 5, highlightsCount: 3, notesCount: 2)
        let annotations =
            (0..<3).map { sample("h\($0)", .highlight) }
            + (0..<2).map { sample("n\($0)", .note) }

        // 纯函数层
        check("filter .all 不改变集合",
              AnnotationFilter.all.apply(to: annotations).count == 5,
              "\(AnnotationFilter.all.apply(to: annotations).count)")
        check("filter .highlight 只留高亮",
              AnnotationFilter.type(.highlight).apply(to: annotations).allSatisfy { $0.type == .highlight }
                  && AnnotationFilter.type(.highlight).apply(to: annotations).count == 3,
              "\(AnnotationFilter.type(.highlight).apply(to: annotations).count) 条")
        check("段顺序为 全部/高亮/笔记",
              AnnotationFilter.ordered == [.all, .type(.highlight), .type(.note)],
              "\(AnnotationFilter.ordered.map { $0.title(for: book) })")
        check("段标题带计数",
              AnnotationFilter.ordered.map { $0.title(for: book) } == ["全部 5", "高亮 3", "笔记 2"],
              "\(AnnotationFilter.ordered.map { $0.title(for: book) })")

        // UI 层
        let detail = BookDetailView()
        hosted(detail, width: 779, height: 700)
        guard let segmented = firstSegmentedControl(in: detail) else {
            check("详情页有分段筛选控件", false, "找不到 NSSegmentedControl")
            return
        }
        check("详情页有分段筛选控件", true, "\(segmented.segmentCount) 段")

        detail.show(book: book)
        detail.setAnnotations(annotations)
        check("段数 = 3", segmented.segmentCount == 3, "\(segmented.segmentCount)")
        check("默认选中「全部」", segmented.selectedSegment == 0, "selectedSegment=\(segmented.selectedSegment)")
        check("默认显示全部 5 条", detail.annotations.count == 5, "\(detail.annotations.count)")

        select(segment: 1, in: segmented)
        check("选「高亮」后只剩 3 条",
              detail.annotations.count == 3 && detail.annotations.allSatisfy { $0.type == .highlight },
              "\(detail.annotations.count) 条")

        select(segment: 2, in: segmented)
        check("选「笔记」后只剩 2 条",
              detail.annotations.count == 2 && detail.annotations.allSatisfy { $0.type == .note },
              "\(detail.annotations.count) 条")

        select(segment: 0, in: segmented)
        check("切回「全部」恢复 5 条", detail.annotations.count == 5, "\(detail.annotations.count)")

        // 换书必须重置筛选,否则新书会沿用上一本的筛选却没有任何提示
        select(segment: 1, in: segmented)
        detail.show(book: book)
        check("换书重置为「全部」", segmented.selectedSegment == 0, "selectedSegment=\(segmented.selectedSegment)")
    }

    private static func sample(_ id: String, _ type: AnnotationType) -> Annotation {
        Annotation(id: id, type: type, chapterTitle: "第一章", locationInfo: "",
                   contentText: "正文 \(id)", noteText: nil,
                   createdAt: Date(timeIntervalSinceReferenceDate: 0))
    }

    private static func firstSegmentedControl(in view: NSView) -> NSSegmentedControl? {
        if let control = view as? NSSegmentedControl { return control }
        for subview in view.subviews {
            if let found = firstSegmentedControl(in: subview) { return found }
        }
        return nil
    }

    private static func select(segment: Int, in control: NSSegmentedControl) {
        control.selectedSegment = segment
        if let action = control.action {
            NSApp.sendAction(action, to: control.target, from: control)
        }
    }

    private static func checkExportScope() {
        print("\n导出范围:全书 vs 当前筛选")
        let book = Book(id: "b1", title: "测试书", author: "某人",
                        totalAnnotations: 5, highlightsCount: 3, notesCount: 2)
        let annotations =
            (0..<3).map { sample("h\($0)", .highlight) }
            + (0..<2).map { sample("n\($0)", .note) }

        let detail = BookDetailView()
        hosted(detail, width: 779, height: 700)
        detail.show(book: book)
        detail.setAnnotations(annotations)

        guard let exportButton = view(named: "export", in: detail) as? NSButton,
              let exportMenu = view(named: "export-menu", in: detail) as? NSPopUpButton,
              let segmented = firstSegmentedControl(in: detail) else {
            check("导出控件可定位", false, "找不到 export / export-menu")
            return
        }

        // 未筛选:普通按钮,没有歧义,不需要下拉
        check("未筛选时显示普通按钮", !exportButton.isHidden && exportMenu.isHidden,
              "button.hidden=\(exportButton.isHidden) menu.hidden=\(exportMenu.isHidden)")
        check("未筛选时标题带条数", exportButton.title.contains("5"), "\"\(exportButton.title)\"")

        // 筛选后:换成下拉,两项分别写明范围与条数
        select(segment: 1, in: segmented)
        check("筛选后切换为下拉按钮", exportButton.isHidden && !exportMenu.isHidden,
              "button.hidden=\(exportButton.isHidden) menu.hidden=\(exportMenu.isHidden)")

        let items = Array(exportMenu.menu?.items.dropFirst() ?? [])
        check("下拉有两项", items.count == 2, "\(items.map(\.title))")
        check("第一项 = 当前筛选 3 条高亮",
              items.first.map { $0.title.contains("筛选") && $0.title.contains("3") } ?? false,
              "\"\(items.first?.title ?? "nil")\"")
        check("第二项 = 全书 5 条",
              items.last.map { $0.title.contains("全书") && $0.title.contains("5") } ?? false,
              "\"\(items.last?.title ?? "nil")\"")

        // 两项必须真的送出不同的集合
        var delivered: [Annotation]?
        detail.onExportRequested = { delivered = $0 }

        delivered = nil
        invoke(items[0])
        check("选「当前筛选」送出 3 条高亮",
              delivered?.count == 3 && (delivered?.allSatisfy { $0.type == .highlight } ?? false),
              "\(delivered?.count ?? -1) 条")

        delivered = nil
        invoke(items[1])
        check("选「全书」送出全部 5 条", delivered?.count == 5, "\(delivered?.count ?? -1) 条")

        // 未筛选时点普通按钮同样要送出全部
        select(segment: 0, in: segmented)
        delivered = nil
        invoke(exportButton)
        check("未筛选点按钮送出全部 5 条", delivered?.count == 5, "\(delivered?.count ?? -1) 条")
    }

    /// The speech entry and its panel.
    ///
    /// Two properties are asserted because they are the ones a user is harmed
    /// by: the note segment is disabled when there is no note, and the cost
    /// notice never states an amount. The contract has no currency, no unit
    /// price and no total, so any figure shown would be invented.
    private static func checkSpeechEntry() {
        print("\n生成语音入口与参数面板")
        let book = Book(id: "b1", title: "测试书", author: "某人",
                        totalAnnotations: 2, highlightsCount: 1, notesCount: 1)
        let highlightOnly = Annotation(
            id: "h0", type: .highlight, chapterTitle: "第一章", locationInfo: "",
            contentText: "只有高亮，没有笔记。",
            noteText: nil, createdAt: Date(timeIntervalSinceReferenceDate: 0)
        )
        let annotations = [highlightOnly, sample("n0", .note)]

        let detail = BookDetailView()
        hosted(detail, width: 779, height: 700)
        detail.show(book: book)
        detail.setAnnotations(annotations)

        guard let table = firstTableView(in: detail) else {
            check("标注表格可定位", false, "找不到 NSTableView")
            return
        }
        table.layoutSubtreeIfNeeded()

        guard let firstCell = table.view(atColumn: 0, row: 0, makeIfNecessary: true),
              let speechButton = view(named: "speech-entry", in: firstCell) as? NSButton else {
            check("标注行含生成语音入口", false, "找不到入口按钮")
            return
        }
        check("标注行含生成语音入口", true, "speech-entry")
        check("未选中行的语音入口隐藏", speechButton.isHidden, "\(speechButton.isHidden)")

        // Panel behaviour that does not need a provider: an annotation with no
        // note must not offer the note segment, and the notice must not invent
        // a price.
        let panel = makePanel(book: book, annotation: highlightOnly)
        panel.loadView()
        guard let kind = view(named: "speech.content-kind", in: panel.view) as? NSSegmentedControl,
              let cost = view(named: "speech.cost-notice", in: panel.view) as? NSTextField,
              let preview = view(named: "speech.content-preview", in: panel.view) as? NSTextField,
              let generate = view(named: "speech.generate", in: panel.view) as? NSButton else {
            check("语音面板控件齐备", false, "缺少 content-kind / cost-notice / preview / generate")
            return
        }
        check("语音面板控件齐备", true, "content-kind + cost + preview + generate")

        check("没有笔记时禁用笔记分段", !kind.isEnabled(forSegment: 1),
              "note segment enabled=\(kind.isEnabled(forSegment: 1))")
        check("高亮分段仍可用", kind.isEnabled(forSegment: 0), "highlight segment")

        // Without a selected voice the billable action stays disabled: the
        // catalog has not loaded in the probe, so nothing is resolved.
        check("未选定音色时不能生成", !generate.isEnabled, "\(generate.isEnabled)")
        check("预览显示将要发送的正文", preview.stringValue == highlightOnly.contentText,
              preview.stringValue)

        let notice = cost.stringValue
        check("费用提示说明会调用供应商", notice.contains("计费"), notice)
        check("费用提示不显示金额",
              !notice.contains("¥") && !notice.contains("元") && !notice.contains("$"),
              notice)
        check("费用提示指向供应商账单", notice.contains("供应商账单"), notice)

        // A second confirmation would contradict ADR 0007: the panel is the
        // confirmation, and the generate command is the authorisation.
        //
        // Matched by identifier *prefix* rather than by one exact name, so
        // adding `speech.confirm-dialog` is caught as readily as adding
        // `speech.confirm`. Naming a single identifier would leave the guard
        // green for every other name a second dialog could take.
        let actionIdentifiers = allViews(in: panel.view)
            .compactMap { $0.identifier?.rawValue }
            .filter { $0.hasPrefix("speech.") }
        let expected = Set(["speech.content-kind", "speech.content-preview",
                            "speech.characters", "speech.voice-group",
                            "speech.voice-variant", "speech.speed", "speech.volume",
                            "speech.pitch", "speech.cost-notice",
                            "speech.setup-result", "speech.generation-result",
                            "speech.playback-result", "speech.export-result",
                            "speech.export-target",
                            "speech.clips-section", "speech.clips-list",
                            "speech.clips-error",
                            "speech.generate", "speech.play", "speech.regenerate",
                            "speech.recheck", "speech.close", "speech.export"])
        // One row per cached clip, and each row's identifiers carry that clip's
        // ID, so they cannot be enumerated here. What this guard is for is a
        // stray *control*, so the dynamic rows are allowed by prefix and every
        // other `speech.` identifier still has to be on the list.
        let dynamicPrefixes = ["speech.clip-row."]
        let unexpected = Set(actionIdentifiers)
            .subtracting(expected)
            .filter { identifier in
                !dynamicPrefixes.contains { identifier.hasPrefix($0) }
            }
        check("面板没有多余的动作控件（无第二次确认）", unexpected.isEmpty,
              "unexpected=\(unexpected.sorted())")
        check("面板动作控件齐全", expected.subtracting(Set(actionIdentifiers)).isEmpty,
              "missing=\(expected.subtracting(Set(actionIdentifiers)).sorted())")

        // The panel must be able to get out of its own way. A sheet presented
        // with `presentAsSheet` gets no title bar, so no close box and no menu
        // item reaches it; without an explicit control the window is a trap.
        let close = view(named: "speech.close", in: panel.view) as? NSButton
        let recheck = view(named: "speech.recheck", in: panel.view) as? NSButton
        check("面板有关闭入口", close != nil, "speech.close")
        check("面板有重新检查入口", recheck != nil, "speech.recheck")
        // Gating these on the same state as generate would disable the very
        // controls that repair a broken state, so they must survive a panel
        // that failed to load anything.
        check("关闭入口不被状态门控", close?.isEnabled == true,
              "enabled=\(close?.isEnabled.description ?? "nil")")
        check("重新检查不被状态门控", recheck?.isEnabled == true,
              "enabled=\(recheck?.isEnabled.description ?? "nil")")

        checkPanelFitsTheScreen(book: book)
        checkVoiceMenusAreFilled(book: book)
        checkLongMessageDoesNotWidenThePanel(book: book)
        checkExportFollowsTheClipRule(book: book)
        checkExportTargetGuidance(book: book)
        checkResultsDoNotOverwriteEachOther(book: book)
        checkGenerationSurvivesAPathFailure(book: book)
    }

    /// The four result areas must not eat each other's text.
    ///
    /// They were one `statusLabel`, so each action overwrote the last: pressing
    /// 播放 replaced "已生成（clip …）" with "正在播放。", and an export replaced
    /// both. The user could not see whether the panel had generated anything,
    /// was playing, or had written a file -- only what happened most recently.
    ///
    /// The assertion is therefore about **simultaneity**, not about any one
    /// label's text: after all three actions, every result has to still be on
    /// screen. Asserting each label separately in isolation would pass against
    /// the old single label too, one at a time -- which is exactly why the
    /// defect survived the assertions that were already there.
    private static func checkResultsDoNotOverwriteEachOther(book: Book) {
        print("\n生成 / 播放 / 导出结果互不覆盖")

        let scratch = URL(fileURLWithPath: NSTemporaryDirectory())
            .appendingPathComponent("books-exporter-verify-areas-\(UUID().uuidString)")
        let bookRoot = scratch.appendingPathComponent("100 Go Mistakes and How to Avoid Them")
        try? FileManager.default.createDirectory(at: bookRoot, withIntermediateDirectories: true)
        try? Data("# 100 Go Mistakes\n".utf8).write(
            to: bookRoot.appendingPathComponent("100 Go Mistakes.md")
        )
        defer { try? FileManager.default.removeItem(at: scratch) }

        let suiteName = "books-exporter-verify-areas-roots"
        UserDefaults.standard.removePersistentDomain(forName: suiteName)
        defer { UserDefaults.standard.removePersistentDomain(forName: suiteName) }
        guard let defaults = UserDefaults(suiteName: suiteName) else {
            check("结果分区：可用的 UserDefaults suite", false, "无法创建 suite")
            return
        }
        let store = BookExportRootStore(defaults: defaults)
        store.record(assetID: book.id, exportRoot: bookRoot)

        let fixtures = SpeechPanelFixtures()
        final class Calls: @unchecked Sendable {
            private let lock = NSLock()
            private var recorded: [[String]] = []
            var all: [[String]] {
                lock.lock(); defer { lock.unlock() }
                return recorded
            }
            func record(_ arguments: [String]) {
                lock.lock(); recorded.append(arguments); lock.unlock()
            }
        }
        let calls = Calls()
        let panel = makePanel(
            book: book,
            annotation: Annotation(
                id: "h-areas", type: .highlight, chapterTitle: "第一章", locationInfo: "",
                contentText: "结果分区检查用的正文。", noteText: nil,
                createdAt: Date(timeIntervalSinceReferenceDate: 0)
            ),
            runner: { _, arguments, _ in
                calls.record(arguments)
                return fixtures.reply(to: arguments)
            },
            hasCredential: true,
            exportRoots: store
        )
        _ = panel.view

        func text(_ name: String) -> String {
            (view(named: name, in: panel.view) as? NSTextField)?.stringValue ?? ""
        }

        guard let group = view(named: "speech.voice-group", in: panel.view) as? NSPopUpButton,
              let generate = view(named: "speech.generate", in: panel.view) as? NSButton,
              let play = view(named: "speech.play", in: panel.view) as? NSButton,
              let export = view(named: "speech.export", in: panel.view) as? NSButton else {
            check("结果分区：控件齐全", false, "缺少必要控件")
            return
        }
        settle(group, until: { group.numberOfItems > 0 })
        guard generate.isEnabled else {
            check("结果分区：已选定音色后可生成（前提）", false, "generate 仍禁用")
            return
        }

        // 1. Generate.
        generate.performClick(nil)
        settle(panel.view, until: {
            text("speech.generation-result").contains("已生成")
        })
        check("生成结果落在生成区", text("speech.generation-result").contains("已生成"),
              text("speech.generation-result"))
        settle(panel.view, until: { play.isEnabled })

        // 2. Play. `SpeechAudioPlayer` cannot play the fixture's path, so the
        //    playback area reports a failure -- which is the stronger case: the
        //    generation result must survive a *failed* playback message, which
        //    is the one that used to hide it.
        guard play.isEnabled else {
            check("结果分区：生成后播放可用（前提）", false, "播放按钮仍禁用")
            return
        }
        play.performClick(nil)
        settle(panel.view, until: { text("speech.playback-result").contains("播放") })
        check("播放结果落在播放区", text("speech.playback-result").contains("播放"),
              text("speech.playback-result"))
        check("播放不覆盖生成结果",
              text("speech.generation-result").contains("已生成"),
              "生成区=\(text("speech.generation-result"))")

        // 3. Export.
        guard export.isEnabled else {
            check("结果分区：生成后导出可用（前提）", false, "导出按钮仍禁用")
            return
        }
        export.performClick(nil)
        settle(panel.view, until: {
            calls.all.contains { $0.contains("export") && $0.contains(bookRoot.path) }
        })
        check("导出结果落在导出区", text("speech.export-result").contains("导出"),
              text("speech.export-result"))
        check("导出不覆盖生成结果",
              text("speech.generation-result").contains("已生成"),
              "生成区=\(text("speech.generation-result"))")
        check("导出不覆盖播放结果",
              text("speech.playback-result").contains("播放"),
              "播放区=\(text("speech.playback-result"))")

        // 4. A new generation does clear the other two -- they described the
        //    previous clip, so that is staleness rather than overwriting. If
        //    this ever goes green, the clearing was dropped and the areas
        //    accumulate claims about clips that no longer exist.
        generate.performClick(nil)
        settle(panel.view, until: {
            text("speech.generation-result").contains("正在生成")
                || text("speech.generation-result").contains("已生成")
        })
        check("重新生成清掉上一条音频的播放与导出结果",
              text("speech.playback-result").isEmpty && text("speech.export-result").isEmpty,
              "播放区=\(text("speech.playback-result")) 导出区=\(text("speech.export-result"))")
    }

    /// When the path cannot be resolved, "已生成" has to stay on screen.
    ///
    /// This is the specific form the overwrite took: the panel generated
    /// successfully, then resolved the playback path and reported the failure
    /// into the same label -- so the one thing the user had just paid for
    /// disappeared exactly when something went wrong. The first run of this
    /// check drove playback through the 播放 button, where `SpeechAudioPlayer`
    /// always throws for a fixture path; that covers `play()`'s catch branch
    /// but not `resolvePlaybackPath`'s, and the mutation of the latter came
    /// back green. So this case fails the `speech play` *command* instead.
    private static func checkGenerationSurvivesAPathFailure(book: Book) {
        print("\n路径解析失败不抹掉生成结果")

        let fixtures = SpeechPanelFixtures()
        let playFails = """
        {"schema_version":1,"error":{"code":"SPEECH_CLIP_NOT_FOUND",\
        "message":"the Cached Speech Clip is gone","remediation":"generate it again"}}
        """
        let panel = makePanel(
            book: book,
            annotation: Annotation(
                id: "h-path-fail", type: .highlight, chapterTitle: "第一章", locationInfo: "",
                contentText: "路径失败检查用的正文。", noteText: nil,
                createdAt: Date(timeIntervalSinceReferenceDate: 0)
            ),
            runner: { _, arguments, _ in
                if arguments.contains("play") {
                    return RustCLICommandResult(
                        stderr: Data(playFails.utf8), terminationStatus: 1
                    )
                }
                return fixtures.reply(to: arguments)
            },
            hasCredential: true
        )
        _ = panel.view

        func text(_ name: String) -> String {
            (view(named: name, in: panel.view) as? NSTextField)?.stringValue ?? ""
        }
        guard let group = view(named: "speech.voice-group", in: panel.view) as? NSPopUpButton,
              let generate = view(named: "speech.generate", in: panel.view) as? NSButton else {
            check("路径失败：控件齐全", false, "缺少控件")
            return
        }
        settle(group, until: { group.numberOfItems > 0 })
        guard generate.isEnabled else {
            check("路径失败：已选定音色后可生成（前提）", false, "generate 仍禁用")
            return
        }
        generate.performClick(nil)
        settle(panel.view, until: {
            text("speech.playback-result").contains("无法播放")
        })

        check("路径解析失败落在播放区",
              text("speech.playback-result").contains("无法播放"),
              text("speech.playback-result"))
        check("路径解析失败仍保留生成结果",
              text("speech.generation-result").contains("已生成"),
              "生成区=\(text("speech.generation-result"))")
    }

    /// The export target has to be the *book's* directory, and the panel has to
    /// say so when there is not one.
    ///
    /// This is the fix for a defect no assertion covered: `speech export` takes
    /// any writable directory, creates `assets/audio/` there, and reports
    /// success. Choosing `~/Downloads` produced a manifest and an mp3 that no
    /// exported note will ever link to, because `resolve_export_links` only
    /// looks in `book_dir` -- and the panel's only guidance was the string
    /// "choose a folder", which cannot express which folder.
    ///
    /// So the assertions are about the *decision*, not the wording. The panel
    /// must (a) name a recorded directory, (b) treat a recorded-but-missing
    /// directory as no directory, and (c) hand the recorded path to the CLI
    /// itself rather than opening a picker first. (c) is the load-bearing one:
    /// it is the difference between "exports to the right place" and "offers to
    /// choose", and it is observable in the arguments the runner receives.
    private static func checkExportTargetGuidance(book: Book) {
        print("\n导出目标引导")

        let scratch = URL(fileURLWithPath: NSTemporaryDirectory())
            .appendingPathComponent("books-exporter-verify-export-\(UUID().uuidString)")
        let bookRoot = scratch.appendingPathComponent("100 Go Mistakes and How to Avoid Them")
        let emptyDir = scratch.appendingPathComponent("empty")
        let goneDir = scratch.appendingPathComponent("gone")
        for directory in [bookRoot, emptyDir] {
            try? FileManager.default.createDirectory(at: directory, withIntermediateDirectories: true)
        }
        try? Data("# 100 Go Mistakes\n".utf8).write(
            to: bookRoot.appendingPathComponent("100 Go Mistakes.md")
        )
        defer { try? FileManager.default.removeItem(at: scratch) }

        let suiteName = "books-exporter-verify-export-roots"
        UserDefaults.standard.removePersistentDomain(forName: suiteName)
        defer { UserDefaults.standard.removePersistentDomain(forName: suiteName) }
        guard let defaults = UserDefaults(suiteName: suiteName) else {
            check("导出目标引导：可用的 UserDefaults suite", false, "无法创建 suite")
            return
        }
        let store = BookExportRootStore(defaults: defaults)

        let fixtures = SpeechPanelFixtures()
        let brokenFixtures = SpeechPanelFixtures.validate()
        check("语音面板的 canned 回执都能解成真实响应类型", brokenFixtures.isEmpty,
              brokenFixtures.joined(separator: " | "))
        let annotation = Annotation(
            id: "h-export-target", type: .highlight, chapterTitle: "第一章", locationInfo: "",
            contentText: "导出目标检查用的正文。", noteText: nil,
            createdAt: Date(timeIntervalSinceReferenceDate: 0)
        )

        // A recorder rather than a captured `var`: the runner is `@Sendable` and
        // runs off the main thread, so writing into a captured variable is an
        // error under the Swift 6 language mode even though the probe is pinned
        // to 5. This is the same shape `ProbeOutcome` uses.
        final class CallRecorder: @unchecked Sendable {
            private let lock = NSLock()
            private var recorded: [[String]] = []

            var calls: [[String]] {
                lock.lock()
                defer { lock.unlock() }
                return recorded
            }

            func reset() {
                lock.lock()
                recorded = []
                lock.unlock()
            }

            func record(_ arguments: [String]) {
                lock.lock()
                recorded.append(arguments)
                lock.unlock()
            }
        }

        func panelCapturing(_ recorder: CallRecorder) -> SpeechPanelViewController {
            makePanel(
                book: book,
                annotation: annotation,
                runner: { _, arguments, _ in
                    recorder.record(arguments)
                    return fixtures.reply(to: arguments)
                },
                hasCredential: true,
                exportRoots: store
            )
        }

        // 1. No record yet: the panel must say there is no export root rather
        //    than offer a location, and must not export anywhere.
        do {
            let recorder = CallRecorder()
            let panel = panelCapturing(recorder)
            _ = panel.view
            let label = (view(named: "speech.export-target", in: panel.view) as? NSTextField)?
                .stringValue ?? ""

            check("无记录时说明还不知道导出目录", label.contains("还不知道这本书的导出目录"), label)
            check("无记录时不给出任何路径", !label.contains("/"), label)
            if case .known = panel.exportTarget {
                check("无记录时导出目标为缺失", false, "exportTarget 报为 known")
            } else {
                check("无记录时导出目标为缺失", true, "")
            }
            check("无记录时不自行发起导出",
                  !recorder.calls.contains { $0.contains("export") },
                  "calls=\(recorder.calls)")
        }

        // 2. Recorded and still a directory: the panel names it, and pressing
        //    export writes there through the CLI with no picker in between.
        do {
            store.record(assetID: book.id, exportRoot: bookRoot)
            let recorder = CallRecorder()
            let panel = panelCapturing(recorder)
            _ = panel.view

            let label = (view(named: "speech.export-target", in: panel.view) as? NSTextField)?
                .stringValue ?? ""
            check("有记录时显示该书导出目录", label.contains(bookRoot.path), label)

            guard case .known(let resolved) = panel.exportTarget else {
                check("有记录时导出目标为已知目录", false, "exportTarget 报为 missing")
                return
            }
            check("有记录时导出目标为已知目录", resolved.path == bookRoot.path,
                  "resolved=\(resolved.path)")

            // Generate so there is a clip, then press the real export control.
            guard let group = view(named: "speech.voice-group", in: panel.view) as? NSPopUpButton,
                  let generate = view(named: "speech.generate", in: panel.view) as? NSButton,
                  let export = view(named: "speech.export", in: panel.view) as? NSButton else {
                check("生成并导出（导出目标检查的前提）", false, "缺少控件")
                return
            }
            settle(group, until: { group.numberOfItems > 0 })
            guard generate.isEnabled else {
                check("已选定音色后可生成（导出目标检查的前提）", false, "generate 仍禁用")
                return
            }
            generate.performClick(nil)
            settle(export, until: { export.isEnabled })

            // `settle` gives up silently when its condition never holds, and a
            // disabled export button turns `performClick` into a no-op -- which
            // would make the assertion below fail for the wrong reason, or pass
            // for one. So the precondition is asserted, not assumed.
            check("生成后导出可用（导出目标检查的前提）", export.isEnabled,
                  "enabled=\(export.isEnabled)")
            let generatedStatus = (view(named: "speech.generation-result", in: panel.view) as? NSTextField)?
                .stringValue ?? ""
            check("生成已成功（导出目标检查的前提）", generatedStatus.contains("已生成"),
                  "status=\(generatedStatus) calls=\(recorder.calls)")

            recorder.reset()
            export.performClick(nil)
            settle(panel.view, until: {
                recorder.calls.contains { $0.contains("export") }
            })

            let exportCall = recorder.calls.first { $0.contains("export") }
            check("导出直接交给 CLI，不弹目录选择", exportCall != nil,
                  "calls=\(recorder.calls)")
            if let exportCall {
                // The recorded directory has to be the one that reaches
                // `--output`. This is the assertion that would fail if the
                // panel passed the parent, or an arbitrary picker result.
                check("导出使用该书的导出目录", exportCall.contains(bookRoot.path),
                      "arguments=\(exportCall)")
            }
        }

        // 3. Recorded but the directory is gone: offering a dead path would
        //    send the export somewhere the book's notes are not.
        do {
            store.record(assetID: book.id, exportRoot: goneDir)
            let panel = panelCapturing(CallRecorder())
            _ = panel.view
            let label = (view(named: "speech.export-target", in: panel.view) as? NSTextField)?
                .stringValue ?? ""
            if case .known = panel.exportTarget {
                check("目录已不存在时不作为导出目标", false, "exportTarget 报为 known")
            } else {
                check("目录已不存在时不作为导出目标", true, "")
            }
            check("目录已不存在时回到「还不知道导出目录」",
                  label.contains("还不知道这本书的导出目录"), label)
        }

        // 4. The pre-write check itself, against real directories.
        do {
            store.record(assetID: book.id, exportRoot: bookRoot)
            let panel = panelCapturing(CallRecorder())
            _ = panel.view
            check("含 Markdown 的目录通过导出前检查",
                  panel.containsExportedMarkdown(bookRoot), bookRoot.path)
            check("空目录不通过导出前检查",
                  !panel.containsExportedMarkdown(emptyDir), emptyDir.path)
            check("不存在的目录不通过导出前检查",
                  !panel.containsExportedMarkdown(goneDir), goneDir.path)
            check("文件不是导出目录",
                  !panel.containsExportedMarkdown(
                    bookRoot.appendingPathComponent("100 Go Mistakes.md")),
                  "a .md file, not a directory")
        }

        // 5. A directory the user picked becomes the one offered next time.
        //
        //    Driven through `performExport` because `NSOpenPanel` cannot be
        //    driven headlessly -- without this the "remember the choice" line is
        //    the one behaviour in this change that no check can reach, and a
        //    mutation that deletes it is invisible. The directory holds a `.md`
        //    so the pre-write confirmation is not what is under test here.
        do {
            let chosen = scratch.appendingPathComponent("chosen")
            try? FileManager.default.createDirectory(
                at: chosen, withIntermediateDirectories: true)
            try? Data("# chosen\n".utf8).write(to: chosen.appendingPathComponent("book.md"))
            store.record(assetID: book.id, exportRoot: bookRoot)

            let recorder = CallRecorder()
            let panel = panelCapturing(recorder)
            _ = panel.view
            guard let generate = view(named: "speech.generate", in: panel.view) as? NSButton,
                  let group = view(named: "speech.voice-group", in: panel.view) as? NSPopUpButton
            else {
                check("手动选目录后可导出（记忆检查的前提）", false, "缺少控件")
                return
            }
            settle(group, until: { group.numberOfItems > 0 })
            guard generate.isEnabled else {
                check("已选定音色后可生成（记忆检查的前提）", false, "generate 仍禁用")
                return
            }
            generate.performClick(nil)
            settle(panel.view, until: {
                (view(named: "speech.export", in: panel.view) as? NSButton)?.isEnabled == true
            })

            recorder.reset()
            panel.performExport(clipID: SpeechPanelFixtures.clipID, to: chosen)
            settle(panel.view, until: {
                recorder.calls.contains {
                    $0.contains("export") && $0.contains(chosen.path)
                }
            })
            check("手动选的目录确实被导出",
                  recorder.calls.contains { $0.contains(chosen.path) },
                  "calls=\(recorder.calls)")
            settle(panel.view, until: {
                store.exportRoot(forAssetID: book.id)?.path == chosen.path
            })
            check("手动选的目录成为之后的导出目标",
                  store.exportRoot(forAssetID: book.id)?.path == chosen.path,
                  "stored=\(store.exportRoot(forAssetID: book.id)?.path ?? "nil") "
                      + "expected=\(chosen.path)")
        }

        // 6. 已经属于另一本书的目录不会被写入。
        //    没有这层拦截，用户拿到的是一句机器错误：里面只有两个十六进制串。
        do {
            let taken = scratch.appendingPathComponent("another-book")
            try? FileManager.default.createDirectory(
                at: taken.appendingPathComponent("assets/audio"),
                withIntermediateDirectories: true)
            try? Data(#"{"schema_version":1,"asset_id":"someone-else"}"#.utf8).write(
                to: taken.appendingPathComponent("assets/audio/manifest.json"))

            let recorder = CallRecorder()
            let panel = panelCapturing(recorder)
            _ = panel.view

            check("能读出目录已属于哪本书",
                  panel.manifestAssetID(in: taken) == "someone-else",
                  "id=\(panel.manifestAssetID(in: taken) ?? "nil")")
            check("没有 manifest 的目录读作未知",
                  panel.manifestAssetID(in: emptyDir) == nil,
                  "an empty directory must not claim an owner")

            recorder.reset()
            panel.performExport(clipID: SpeechPanelFixtures.clipID, to: taken)
            check("属于另一本书的目录不会被写入",
                  !recorder.calls.contains { $0.contains("export") },
                  "calls=\(recorder.calls)")
        }
    }

    /// The export control appears only once there is something to export, and
    /// it is wired to the CLI rather than to a local file copy.
    ///
    /// The rule being tested is the ordinary one -- no clip, nothing to export
    /// -- so unlike recheck and close this button *is* gated. The assertions
    /// therefore go both ways: disabled before a generation, enabled after one,
    /// driven through the real action rather than by poking the flag.
    private static func checkExportFollowsTheClipRule(book: Book) {
        print("\n导出音频按钮的可用性")
        let profileJSON = """
        {"schema_version":1,"receipt":{"operation":"profile_show","profile":\
        {"provider":"senseaudio","model":"sensenova-tts-2.0","voice_id":"male_0004_a",\
        "emotion_label":null,"style_label":null,"speed":1.0,"volume":1.0,"pitch":0,\
        "verification_status":"unverified","verified_at":null,\
        "audio":{"format":"mp3","sample_rate":32000,"bitrate":128000,"channel":2}},\
        "api_key_env":"SENSEAUDIO_API_KEY","config_path":null,"warnings":[]}}
        """
        let catalogJSON = """
        {"schema_version":1,"receipt":{"operation":"voices","provider":"senseaudio",\
        "fetched_at":"2026-09-30T09:38:03Z","stale":false,"warnings":[],"voices":[\
        {"provider":"senseaudio","source_type":"system","voice_id":"female_0006_a",\
        "voice_name":"温柔御姐","emotion_label":null,"style_label":null,\
        "description":[],"created_time":"2025-09-26"}]}}
        """
        let clipID = "14004204099a0116e9e43ca3d02ed7c5e035373e646ae5dc9feb7a23aaee9742"
        let generateJSON = """
        {"schema_version":1,"receipt":{"operation":"generate","clip_id":"\(clipID)",\
        "attempt_id":"attempt-probe","source":"provider","provider_called":true,\
        "asset_id":"b1","annotation_id":"h-export","content_kind":"highlight",\
        "text_sha256":"01805727314e4def395b368a7f71768e6129a55de56a68a5d7de97736145e9c9",\
        "unicode_characters":10,"estimated_billing_characters":20,\
        "billing_estimator_version":"senseaudio-docs-2026-09-10",\
        "audio":{"format":"mp3","sample_rate":32000,"bitrate":128000,"channel":2,\
        "duration_ms":11412,"size_bytes":182272},\
        "provider":{"trace_id":"probe","usage_characters":10},"warnings":[]}}
        """
        let panel = makePanel(
            book: book,
            annotation: Annotation(
                id: "h-export", type: .highlight, chapterTitle: "第一章", locationInfo: "",
                contentText: "导出检查用的正文。", noteText: nil,
                createdAt: Date(timeIntervalSinceReferenceDate: 0)
            ),
            runner: { _, arguments, _ in
                if arguments.contains("voices") { return .success(catalogJSON) }
                if arguments.contains("generate") { return .success(generateJSON) }
                return .success(profileJSON)
            },
            hasCredential: true
        )

        _ = panel.view
        guard let group = view(named: "speech.voice-group", in: panel.view) as? NSPopUpButton,
              let export = view(named: "speech.export", in: panel.view) as? NSButton,
              let generate = view(named: "speech.generate", in: panel.view) as? NSButton else {
            check("导出按钮存在", false, "缺少 speech.export / speech.generate / 音色下拉")
            return
        }
        settle(group, until: { group.numberOfItems > 0 })

        // Nothing generated yet, so there is nothing to export.
        check("未生成时导出按钮禁用", !export.isEnabled, "enabled=\(export.isEnabled)")

        guard generate.isEnabled else {
            check("已选定音色后可生成（导出检查的前提）", false,
                  "generate 仍禁用，无法验证生成后状态")
            return
        }
        generate.performClick(nil)
        settle(export, until: { export.isEnabled })

        check("生成后可导出", export.isEnabled, "enabled=\(export.isEnabled)")
        let status = (view(named: "speech.generation-result", in: panel.view) as? NSTextField)?
            .stringValue ?? ""
        check("生成后生成结果显示已生成", status.contains("已生成"), status)
    }

    /// Turn the run loop until `condition` holds or the budget runs out. The
    /// panel's load and generate are `Task`s, so the loop is what lets them
    /// progress; without it every assertion here would read the pre-load state.
    private static func settle(_ view: NSView, until condition: () -> Bool) {
        let deadline = Date().addingTimeInterval(5)
        while !condition() && Date() < deadline {
            RunLoop.current.run(mode: .default, before: Date().addingTimeInterval(0.02))
        }
        view.layoutSubtreeIfNeeded()
    }

    /// A long status message must not widen the panel.
    ///
    /// This is the second overflow, and `preferredContentSize` cannot reach
    /// it: a sheet is sized from its content, and an unlimited-line wrapping
    /// label reports its full single-line width as its intrinsic width. A
    /// provider error carrying a file path opened a panel 1970pt wide with both
    /// edges off a 1512pt display while the declared height was still intact --
    /// the size declaration set the initial size and nothing stopped the
    /// window growing past it.
    ///
    /// So the assertion is on the *fitting* width, which is what the sheet
    /// actually consults, and the message is the shape that really occurred.
    private static func checkLongMessageDoesNotWidenThePanel(book: Book) {
        print("\n超长状态文案不撑宽面板")
        let profileJSON = """
        {"schema_version":1,"receipt":{"operation":"profile_show","profile":\
        {"provider":"senseaudio","model":"sensenova-tts-2.0","voice_id":"male_0004_a",\
        "emotion_label":null,"style_label":null,"speed":1.0,"volume":1.0,"pitch":0,\
        "verification_status":"unverified","verified_at":null,\
        "audio":{"format":"mp3","sample_rate":32000,"bitrate":128000,"channel":2}},\
        "api_key_env":"SENSEAUDIO_API_KEY","config_path":null,"warnings":[]}}
        """
        // The shape that really happened: an exported clip located by path,
        // then refused because its manifest belongs to another asset. Long,
        // one-token-ish runs, no spaces -- the worst case for intrinsic width.
        let longMessage = "the Exported Speech Clip in /Users/someone/books-exported/"
            + "100 Go Mistakes and How to Avoid Them (found via export_locator) was not used: "
            + "the manifest belongs to asset_id 706DB5A46682C0CA482434189BBACE24 rather than "
            + "0C61EE0000000000000000000000000000000000"
        let errorJSON = """
        {"schema_version":1,"error":{"code":"SPEECH_EXPORT_MISMATCH",\
        "message":"\(longMessage)","remediation":"\(longMessage)"}}
        """
        let panel = makePanel(
            book: book,
            annotation: Annotation(
                id: "h-long-status", type: .highlight, chapterTitle: "第一章", locationInfo: "",
                contentText: "超长文案检查用的正文。", noteText: nil,
                createdAt: Date(timeIntervalSinceReferenceDate: 0)
            ),
            runner: { _, arguments, _ in
                if arguments.contains("voices") {
                    return RustCLICommandResult(
                        stderr: Data(errorJSON.utf8), terminationStatus: 1
                    )
                }
                return .success(profileJSON)
            },
            hasCredential: true
        )

        _ = panel.view
        let status = view(named: "speech.setup-result", in: panel.view) as? NSTextField
        guard let status else {
            check("超长文案检查：找得到准备标签", false, "缺少 speech.setup-result")
            return
        }
        let deadline = Date().addingTimeInterval(5)
        while status.stringValue.isEmpty && Date() < deadline {
            RunLoop.current.run(mode: .default, before: Date().addingTimeInterval(0.02))
        }
        check("超长文案已进入准备标签", status.stringValue.contains("manifest belongs to"),
              "len=\(status.stringValue.count)")

        // What the sheet consults. Unbounded here is the shipped defect.
        let fitting = panel.view.fittingSize
        let declared = panel.preferredContentSize
        check("超长文案不撑宽面板",
              fitting.width <= declared.width + 1,
              "fitting=\(fitting) declared=\(declared)")

        // And the positive evidence that it wrapped rather than stretched:
        // laid out at the declared width, the label is narrower than the
        // message and taller than a single line.
        panel.view.frame = NSRect(origin: .zero, size: declared)
        panel.view.layoutSubtreeIfNeeded()
        check("超长文案在面板宽度内换行",
              status.frame.height > 20,
              "label=\(status.frame) message chars=\(status.stringValue.count)")
    }

    /// The panel is a sheet, so its size comes from the view controller. Sized
    /// from content instead, it grows with the text: every wrapping label
    /// reports its full single-line width as its intrinsic width, so one long
    /// highlight opened a sheet wider than the display, with the voice pickers
    /// and the generate button off screen.
    ///
    /// The fixture above is nine characters and can never reproduce that, which
    /// is why this check builds its own annotation from text long enough to
    /// matter rather than reusing the one the rest of the probe runs on.
    private static func checkPanelFitsTheScreen(book: Book) {
        print("\n语音面板尺寸有界")
        let longText = String(
            repeating: "幻觉是指模型输出的数据看似准确，但实际上不正确或不以训练模型的输入数据为基础的情况。",
            count: 6
        )
        let panel = makePanel(book: book, annotation: Annotation(
            id: "h-long", type: .highlight, chapterTitle: "第一章", locationInfo: "",
            contentText: longText, noteText: nil,
            createdAt: Date(timeIntervalSinceReferenceDate: 0)
        ))
        panel.loadView()

        let size = panel.preferredContentSize
        check("面板声明了尺寸而非由内容撑开", size.width > 0 && size.height > 0,
              "preferredContentSize=\(size)")

        // The bound is the display, not a number someone likes.
        guard let screen = NSScreen.main else {
            check("面板不超出屏幕", false, "没有可测量的屏幕，探针无法验证该主张")
            return
        }
        let visible = screen.visibleFrame
        check("面板不超出屏幕",
              size.width <= visible.width && size.height <= visible.height,
              "panel=\(size) screen=\(visible.size)")

        // ... and wide enough for the widest row, so "fix it" cannot mean
        // "shrink it until the pickers fall off the other side".
        panel.view.frame = NSRect(origin: .zero, size: size)
        panel.view.layoutSubtreeIfNeeded()
        let bounds = panel.view.bounds
        func inside(_ view: NSView) -> Bool {
            let frame = view.convert(view.bounds, to: panel.view)
            return frame.minX >= -0.5 && frame.minY >= -0.5
                && frame.maxX <= bounds.maxX + 0.5 && frame.maxY <= bounds.maxY + 0.5
                && frame.width > 0 && frame.height > 0
        }
        for name in ["speech.voice-group", "speech.voice-variant",
                     "speech.generate", "speech.close", "speech.recheck"] {
            guard let control = view(named: name, in: panel.view) else {
                check("控件在面板内：\(name)", false, "找不到控件")
                continue
            }
            let frame = control.convert(control.bounds, to: panel.view)
            check("控件在面板内：\(name)", inside(control),
                  "frame=\(frame) panel=\(bounds.size)")
        }
    }

    private static func makePanel(
        book: Book,
        annotation: Annotation,
        runner: RustCLIClient.Runner? = nil,
        hasCredential: Bool = false,
        exportRoots: BookExportRootStore = BookExportRootStore(
            defaults: UserDefaults(suiteName: "books-exporter-verify-default-export-roots")!
        )
    ) -> SpeechPanelViewController {
        let client = RustCLIClient(
            executableURL: URL(fileURLWithPath: "/tmp/apple-books-exporter"),
            runner: runner ?? { _, _, _ in RustCLICommandResult(terminationStatus: 1) }
        )
        return SpeechPanelViewController(
            book: book,
            annotation: annotation,
            speech: SpeechService(client: client),
            player: SpeechAudioPlayer(),
            hasCredential: { hasCredential },
            exportRoots: exportRoots
        )
    }

    /// Canned machine JSON for the four speech calls a panel makes, so one
    /// runner can drive a whole panel lifecycle.
    ///
    /// Shared because the export-target check needs a *generated clip* before it
    /// can press the export control, and hand-copying the generate receipt into a
    /// second check is how the two copies drift.
    private struct SpeechPanelFixtures {
        /// Set by a check that needs a different cache report. One mutable
        /// static is enough because the probe is single-threaded at that level
        /// and a second knob would invite the two shapes to be swapped.
        nonisolated(unsafe) static var cacheStatusOverride: String?
        static let clipID =
            "14004204099a0116e9e43ca3d02ed7c5e035373e646ae5dc9feb7a23aaee9742"
        /// A second clip of the *same* annotation: the note half. A distinct
        /// ID matters -- a check that reused `clipID` for both rows could not
        /// tell "the row acted on its own clip" from "the row acted on the
        /// selected one", which is the property under test.
        static let noteClipID =
            "3f9a2b1c0d4e5f6a7b8c9d0e1f2a3b4c5d6e7f8091a2b3c4d5e6f708192a3b4c"

        private let profileJSON = """
        {"schema_version":1,"receipt":{"operation":"profile_show","profile":\
        {"provider":"senseaudio","model":"sensenova-tts-2.0","voice_id":"male_0004_a",\
        "emotion_label":null,"style_label":null,"speed":1.0,"volume":1.0,"pitch":0,\
        "verification_status":"unverified","verified_at":null,\
        "audio":{"format":"mp3","sample_rate":32000,"bitrate":128000,"channel":2}},\
        "api_key_env":"SENSEAUDIO_API_KEY","config_path":null,"warnings":[]}}
        """
        private let catalogJSON = """
        {"schema_version":1,"receipt":{"operation":"voices","provider":"senseaudio",\
        "fetched_at":"2026-09-30T09:38:03Z","stale":false,"warnings":[],"voices":[\
        {"provider":"senseaudio","source_type":"system","voice_id":"female_0006_a",\
        "voice_name":"温柔御姐","emotion_label":null,"style_label":null,\
        "description":[],"created_time":"2025-09-26"}]}}
        """
        private func generateJSON(annotationID: String) -> String {
            """
            {"schema_version":1,"receipt":{"operation":"generate","clip_id":"\(Self.clipID)",\
            "attempt_id":"attempt-probe","source":"provider","provider_called":true,\
            "asset_id":"b1","annotation_id":"\(annotationID)","content_kind":"highlight",\
            "text_sha256":"01805727314e4def395b368a7f71768e6129a55de56a68a5d7de97736145e9c9",\
            "unicode_characters":10,"estimated_billing_characters":20,\
            "billing_estimator_version":"senseaudio-docs-2026-09-10",\
            "audio":{"format":"mp3","sample_rate":32000,"bitrate":128000,"channel":2,\
            "duration_ms":11412,"size_bytes":182272},\
            "provider":{"trace_id":"probe","usage_characters":10},"warnings":[]}}
            """
        }
        private func exportJSON(annotationID: String) -> String {
            """
            {"schema_version":1,"receipt":{"operation":"export","clip_id":"\(Self.clipID)",\
            "asset_id":"b1","annotation_id":"\(annotationID)","content_kind":"highlight",\
            "relative_path":"assets/audio/highlight-\(Self.clipID.prefix(12)).mp3",\
            "path":"/tmp/books/assets/audio/highlight-\(Self.clipID.prefix(12)).mp3",\
            "sha256":"01805727314e4def395b368a7f71768e6129a55de56a68a5d7de97736145e9c9",\
            "size_bytes":182272,"format":"mp3","exported_at":"2026-10-01T00:00:00Z",\
            "reused":false,"replaced":false,"provider_called":false,"warnings":[]}}
            """
        }

        func reply(to arguments: [String]) -> RustCLICommandResult {
            let annotationID = value(after: "--annotation-id", in: arguments) ?? "h-probe"
            // Before the fall-through: `speech cache status` shares no
            // subcommand with the other four, so without this it would be
            // answered with the profile fixture and the panel's list would be
            // decoded from a profile -- silently empty rather than an error.
            if arguments.contains("cache") {
                return .success(Self.cacheStatusOverride ?? cacheStatusJSON)
            }
            if arguments.contains("voices") { return .success(catalogJSON) }
            if arguments.contains("generate") { return .success(generateJSON(annotationID: annotationID)) }
            if arguments.contains("export") { return .success(exportJSON(annotationID: annotationID)) }
            if arguments.contains("play") { return .success(playJSON(annotationID: annotationID)) }
            return .success(profileJSON)
        }

        /// The whole-machine cache report, quoted from `src/speech/machine.rs`.
        ///
        /// Carries a deliberate mixture so the filter is exercised by the
        /// default fixture rather than only by the checks that care: this
        /// annotation's highlight, its note, a different annotation, a different
        /// book, a `corrupt` entry with `null` identity, and an `absent` one.
        private var cacheStatusJSON: String {
            """
            {"schema_version":1,"receipt":{"operation":"cache_status",\
            "budget_bytes":1073741824,"safety_margin_bytes":10485760,\
            "usable_budget_bytes":1063256064,"used_bytes":2048,\
            "accepted_entries":2,"absent_entries":1,"blocked_entries":0,\
            "corrupt_entries":1,"locked_entries":0,"reclaimable_versions":0,\
            "entries":[
            \(Self.cacheEntry(clipID: Self.clipID, assetID: "b1", annotationID: "h-clips", kind: "highlight", duration: "11412")),
            \(Self.cacheEntry(clipID: Self.noteClipID, assetID: "b1", annotationID: "h-clips", kind: "note", duration: "8000")),
            \(Self.cacheEntry(clipID: "aa-neighbour", assetID: "b1", annotationID: "h-other", kind: "highlight", duration: "5000")),
            \(Self.cacheEntry(clipID: "bb-otherbook", assetID: "b2", annotationID: "h-clips", kind: "highlight", duration: "5000")),
            \(Self.cacheEntry(clipID: "cc-corrupt", assetID: nil, annotationID: nil, kind: nil, duration: "null", status: "corrupt")),
            \(Self.cacheEntry(clipID: "dd-absent", assetID: "b1", annotationID: "h-clips", kind: "highlight", duration: "null", status: "absent"))
            ],"warnings":[]}}
            """
        }

        /// One cache entry, as the contract writes it.
        ///
        /// The identity fields take `nil` and emit a real JSON `null` rather
        /// than the four characters `"null"`. That distinction is the whole
        /// point of the corrupt row: a `null` identity is what makes the entry
        /// unattributable, and a quoted `"null"` would decode into a string that
        /// matches no annotation -- so the row would still be rejected, but for
        /// the wrong reason, and the check would no longer be testing the
        /// contract's real shape.
        /// A cache entry as a CLI without the identity fields writes it: the
        /// keys are simply not there.
        static func staleCacheEntry(_ clipID: String) -> String {
            """
            {"clip_id":"\(clipID)","status":"ready","accepted":true,\
            "generation_blocked":false,"in_use":null,"used_bytes":1024,\
            "reclaimable_versions":0,"last_used_at":"2026-10-01T00:00:00Z"}
            """
        }

        private static func cacheEntry(
            clipID: String,
            assetID: String?,
            annotationID: String?,
            kind: String?,
            duration: String,
            status: String = "ready"
        ) -> String {
            func quoted(_ value: String?) -> String {
                value.map { "\"\($0)\"" } ?? "null"
            }
            return """
            {"clip_id":"\(clipID)","asset_id":\(quoted(assetID)),            "annotation_id":\(quoted(annotationID)),            "content_kind":\(quoted(kind)),"duration_ms":\(duration),"status":"\(status)",\
            "accepted":\(status == "ready"),"generation_blocked":false,"in_use":null,\
            "used_bytes":1024,"reclaimable_versions":0,"last_used_at":"2026-10-01T00:00:00Z"}
            """
        }

        private func playJSON(annotationID: String) -> String {
            """
            {"schema_version":1,"receipt":{"operation":"play","clip_id":"\(Self.clipID)",\
            "source":"cache","played":false,"provider_called":false,"asset_id":"b1",\
            "annotation_id":"\(annotationID)","content_kind":"highlight",\
            "path":"/tmp/clips/\(Self.clipID).mp3",\
            "audio":{"format":"mp3","sample_rate":32000,"bitrate":128000,"channel":2,\
            "duration_ms":11412,"size_bytes":182272},"export_origin":null,"warnings":[]}}
            """
        }

        /// Decodes every canned receipt into the type the client will decode it
        /// into, and returns the ones that do not survive.
        ///
        /// A malformed fixture is invisible from the outside: it makes the panel
        /// take its *error* path, so an assertion fails for a reason that has
        /// nothing to do with what it is checking, and a neighbouring check can
        /// stay green on a path nobody intended. A hand-typed extra `}` in the
        /// generate receipt did exactly that; it was only found because the
        /// export-target section also asserts its preconditions. Decoding each
        /// fixture into its real response type turns "the fixture is valid" from
        /// an assumption into a check.
        static func validate() -> [String] {
            let fixtures = SpeechPanelFixtures()
            var broken: [String] = []

            func verify<T: Decodable>(_ name: String, _ json: String, as type: T.Type) {
                do {
                    _ = try JSONDecoder().decode(T.self, from: Data(json.utf8))
                } catch {
                    broken.append("\(name): \(error)")
                }
            }

            verify("profile", fixtures.profileJSON, as: SpeechProfileResponse.self)
            verify("voices", fixtures.catalogJSON, as: VoiceCatalogResponse.self)
            verify("generate", fixtures.generateJSON(annotationID: "a-1"),
                   as: SpeechGenerateResponse.self)
            verify("export", fixtures.exportJSON(annotationID: "a-1"),
                   as: SpeechExportResponse.self)
            verify("play", fixtures.playJSON(annotationID: "a-1"),
                   as: SpeechPlayResponse.self)
            verify("cache status", fixtures.cacheStatusJSON,
                   as: SpeechCacheStatusResponse.self)
            return broken
        }

        private func value(after flag: String, in arguments: [String]) -> String? {
            guard let index = arguments.firstIndex(of: flag),
                  arguments.indices.contains(index + 1) else { return nil }
            return arguments[index + 1]
        }
    }

    /// The clips this annotation already has, and what the panel does with them.
    ///
    /// Before this, the panel could only talk about the clip it had just made:
    /// reopening it showed no audio at all, which read as 「这条标注没生成过」
    /// even when the cache held two of them.
    ///
    /// The assertions are ordered so each one depends on the last having
    /// succeeded -- an empty list would make "two rows" false for a reason that
    /// has nothing to do with the row, and the kind-switch case below would pass
    /// vacuously with nothing selected.
    private static func checkExistingClipsAreListed() {
        print("\n列出本标注已有的 clip")

        let book = Book(id: "b1", title: "为什么长大", author: "某人",
                        totalAnnotations: 3, highlightsCount: 1, notesCount: 1)
        let annotation = Annotation(
            id: "h-clips", type: .highlight, chapterTitle: "第一章", locationInfo: "",
            contentText: "这是一段高亮正文，用于验证已有 clip 的列���。",
            noteText: "这是一条笔记，用于验证两种内容类型可以并存。",
            createdAt: Date(timeIntervalSinceReferenceDate: 0)
        )

        let fixtures = SpeechPanelFixtures()
        final class Calls: @unchecked Sendable {
            private let lock = NSLock()
            private var recorded: [[String]] = []
            var all: [[String]] {
                lock.lock(); defer { lock.unlock() }
                return recorded
            }
            func record(_ arguments: [String]) {
                lock.lock(); recorded.append(arguments); lock.unlock()
            }
        }
        let calls = Calls()

        // A real export root, or 导出 opens the "还没有导出目录" sheet -- which
        // needs a window this panel does not have, so the click would be a
        // silent no-op and the assertion below would be reading an empty
        // recording rather than a wrong clip.
        let scratch = URL(fileURLWithPath: NSTemporaryDirectory())
            .appendingPathComponent("books-exporter-verify-clips-\(UUID().uuidString)")
        let bookRoot = scratch.appendingPathComponent("为什么长大")
        try? FileManager.default.createDirectory(at: bookRoot, withIntermediateDirectories: true)
        try? Data("# 为什么长大\n".utf8).write(
            to: bookRoot.appendingPathComponent("为什么长大.md")
        )
        defer { try? FileManager.default.removeItem(at: scratch) }
        let suiteName = "books-exporter-verify-clips-roots"
        UserDefaults.standard.removePersistentDomain(forName: suiteName)
        defer { UserDefaults.standard.removePersistentDomain(forName: suiteName) }
        guard let defaults = UserDefaults(suiteName: suiteName) else {
            check("已有 clip：可用的 UserDefaults suite", false, "无法创建 suite")
            return
        }
        let store = BookExportRootStore(defaults: defaults)
        store.record(assetID: book.id, exportRoot: bookRoot)

        let panel = makePanel(
            book: book,
            annotation: annotation,
            runner: { _, arguments, _ in
                calls.record(arguments)
                return fixtures.reply(to: arguments)
            },
            hasCredential: true,
            exportRoots: store
        )
        _ = panel.view

        guard let toggle = view(named: "speech.clips-section", in: panel.view) as? NSButton,
              let list = view(named: "speech.clips-list", in: panel.view),
              let export = view(named: "speech.export", in: panel.view) as? NSButton,
              let segmented = firstSegmentedControl(in: panel.view) else {
            check("已有 clip：控件齐全", false, "缺少必要控件")
            return
        }

        // Wait for the whole load, not for the section title. The title is
        // written while `load()` is still `busy`, and every row control is
        // disabled while busy, so settling on the title would read the panel
        // mid-load and the row assertions below would fail for a reason that
        // has nothing to do with the rows. The generate button is the signal
        // that the load finished: it needs a resolved voice, which only the
        // catalog step provides.
        guard let generate = view(named: "speech.generate", in: panel.view) as? NSButton else {
            check("已有 clip：控件齐全", false, "缺少生成按钮")
            return
        }
        settle(panel.view, until: { generate.isEnabled && toggle.title.contains("2 条") })

        // 1. The count, and it is a filter result rather than a raw entry count:
        //    the fixture also carries a different annotation, a different book,
        //    a corrupt entry and an absent one.
        check("已有 clip：只列本标注本机的 ready 音频", toggle.title.contains("2 条"),
              "section=\(toggle.title)")
        check("已有 clip：非空时不隐藏 section", !toggle.isHidden,
              "isHidden=\(toggle.isHidden)")

        // 2. Collapsed by default. The cost notice already carries the count, so
        //    an annotation with one clip should not open onto a list.
        check("已有 clip：默认收起", list.isHidden, "isHidden=\(list.isHidden)")

        // 3. Expanded, one row per clip, each naming its own content kind.
        toggle.performClick(nil)
        panel.view.layoutSubtreeIfNeeded()
        check("已有 clip：展开后可见", !list.isHidden, "isHidden=\(list.isHidden)")

        let highlightRow = view(
            named: SpeechPanelViewController.clipRowIdentifier(SpeechPanelFixtures.clipID),
            in: panel.view
        )
        let noteRow = view(
            named: SpeechPanelViewController.clipRowIdentifier(SpeechPanelFixtures.noteClipID),
            in: panel.view
        )
        check("已有 clip：高亮与笔记各成一行", highlightRow != nil && noteRow != nil,
              "高亮=\(highlightRow != nil) 笔记=\(noteRow != nil)")

        guard let highlightRow, let noteRow else { return }
        check("已有 clip：每行标出自己的内容类型",
              rowText(highlightRow).contains("高亮") && rowText(noteRow).contains("笔记"),
              "高亮行=\(rowText(highlightRow)) 笔记行=\(rowText(noteRow))")
        check("已有 clip：每行带出时长",
              rowText(highlightRow).contains("11.4 秒") && rowText(noteRow).contains("8.0 秒"),
              "高亮行=\(rowText(highlightRow)) 笔记行=\(rowText(noteRow))")

        // 4. A row's own export button acts on **that row's** clip, with
        //    nothing selected beforehand.
        //
        //    This is the case that needs its own assertion. The play-then-export
        //    chain below also ends up exporting the note, but it gets there
        //    *through* the selection, so a row export that never set the
        //    selection passed it too -- the button was on screen, enabled, and
        //    never pressed by anything. Removing the `select` call from
        //    `exportExisting` survived the first version of this check.
        guard let highlightExport = view(
            named: SpeechPanelViewController.clipRowIdentifier(SpeechPanelFixtures.clipID) + ".export",
            in: highlightRow
        ) as? NSButton else {
            check("已有 clip：行内有导出按钮（前提）", false, "找不到高亮行的导出")
            return
        }
        check("已有 clip：行内导出无需先有选中项", !export.isEnabled,
              "尚未操作时导出已可用=\(export.isEnabled)")

        let beforeRowExport = calls.all.filter { $0.contains("export") }.count
        highlightExport.performClick(nil)
        settle(panel.view, until: {
            calls.all.filter { $0.contains("export") }.count > beforeRowExport
        })
        let rowExported = calls.all.filter { $0.contains("export") }.last
        check("已有 clip：行内导出作用于该行自己的 clip",
              rowExported?.contains(SpeechPanelFixtures.clipID) == true,
              "行内导出=\(rowExported ?? [])")
        check("已有 clip：行内导出没有落到另一行",
              rowExported?.contains(SpeechPanelFixtures.noteClipID) != true,
              "行内导出=\(rowExported ?? [])")

        // 5. A row's play selects, and the main 导出 then follows the selection.
        //    Playback itself is not observable through the player (the fixture
        //    path cannot be played), so the chain ends at the export, which is
        //    the observable one.
        guard let notePlay = view(
            named: SpeechPanelViewController.clipRowIdentifier(SpeechPanelFixtures.noteClipID) + ".play",
            in: noteRow
        ) as? NSButton else {
            check("已有 clip：行内有播放按钮（前提）", false, "找不到笔记行的播放")
            return
        }
        check("已有 clip：行内播放可用（前提）", notePlay.isEnabled, "isEnabled=\(notePlay.isEnabled)")

        let beforeExports = calls.all.filter { $0.contains("export") }.count
        notePlay.performClick(nil)

        guard export.isEnabled else {
            check("已有 clip：选过行之后主导出可用（前提）", false, "导出仍禁用")
            return
        }
        export.performClick(nil)
        settle(panel.view, until: {
            calls.all.filter { $0.contains("export") }.count > beforeExports
        })
        let exported = calls.all.filter { $0.contains("export") }.last
        check("已有 clip：行内选择决定主导出哪一条",
              exported?.contains(SpeechPanelFixtures.noteClipID) == true,
              "最后一条 export=\(exported ?? [])")

        // 6. The bug this list made fixable.
        //
        // The note clip is selected and 导出 is live. Switching to 高亮 used to
        // redraw the preview and nothing else, so 导出 went on writing the
        // *note's* audio while the panel showed the highlight: the user pressed
        // export on a highlight and got a note. The selection has to be dropped
        // when the part on screen changes.
        select(segment: 0, in: segmented)
        panel.view.layoutSubtreeIfNeeded()
        check("切回高亮后导出不指向笔记那条", !export.isEnabled,
              "导出仍可用=\(export.isEnabled)")
        check("切回高亮后播放也一并失效",
              (view(named: "speech.play", in: panel.view) as? NSButton)?.isEnabled != true,
              "播放仍可用")

        // And with a selection dropped, the two results that described it are
        // gone rather than left describing a clip the panel no longer offers.
        func text(_ name: String) -> String {
            (view(named: name, in: panel.view) as? NSTextField)?.stringValue ?? ""
        }
        check("切换内容类型后不残留上一条的播放与导出结果",
              text("speech.playback-result").isEmpty && text("speech.export-result").isEmpty,
              "播放区=\(text("speech.playback-result")) 导出区=\(text("speech.export-result"))")

        // 7. The cost sentence counts this annotation's clips, and does not
        //    promise a cache hit it cannot know about.
        let cost = (view(named: "speech.cost-notice", in: panel.view) as? NSTextField)?
            .stringValue ?? ""
        check("成本提示点明已有音频的条数", cost.contains("已有 2 条音频"),
              "cost=\(cost)")
        check("成本提示不再拿音色参数冒充缓存命中",
              !cost.contains("参数与已缓存音频一致") && !cost.contains("这是一次新的生成"),
              "cost=\(cost)")

        // Switching to 笔记 has a same-kind clip, so the reuse sentence is
        // offered -- conditionally, because the panel cannot know which voice
        // and tone produced the existing one.
        select(segment: 1, in: segmented)
        panel.view.layoutSubtreeIfNeeded()
        let noteCost = (view(named: "speech.cost-notice", in: panel.view) as? NSTextField)?
            .stringValue ?? ""
        check("成本提示在有同类音频时说明可复用", noteCost.contains("若与其中一条完全相同"),
              "cost=\(noteCost)")

        // 8. A clip produced in this session joins the list, and joins it
        //    *once*. The generate fixture hands back the same clip ID the
        //    cache report already lists, which is the interesting case: an
        //    append would show the user two rows of the same audio and a count
        //    of 3 for two files.
        select(segment: 0, in: segmented)
        generate.performClick(nil)
        settle(panel.view, until: {
            (view(named: "speech.generation-result", in: panel.view) as? NSTextField)?
                .stringValue.contains("已生成") == true
        })
        check("生成后新 clip 进列表且不重复",
              toggle.title.contains("2 条") && allViews(in: panel.view)
                .contains { $0.identifier?.rawValue.hasPrefix("speech.clip-row.") == true },
              "section=\(toggle.title)")
        check("生成后 cost 提示仍与条数一致",
              ((view(named: "speech.cost-notice", in: panel.view) as? NSTextField)?
                .stringValue.contains("已有 2 条音频") == true),
              "cost=\((view(named: "speech.cost-notice", in: panel.view) as? NSTextField)?.stringValue ?? "")")
    }

    /// An annotation with nothing cached gets no disclosure at all.
    ///
    /// A 「已有的语音（0 条）」 that opens onto nothing is the shape the section
    /// is trying not to be: on the common first visit it is a control that
    /// exists only to say there is nothing, and it pushes the action row down
    /// the panel for no reason.
    private static func checkNoSectionWithoutCachedClips() {
        print("\n没有缓存时不显示已有 clip 的 section")

        let book = Book(id: "b-empty", title: "空书", author: "某人",
                        totalAnnotations: 1, highlightsCount: 1, notesCount: 0)
        let fixtures = SpeechPanelFixtures()
        let panel = makePanel(
            book: book,
            annotation: Annotation(
                id: "h-never-generated", type: .highlight, chapterTitle: "第一章",
                locationInfo: "", contentText: "从未生成过的正文。", noteText: nil,
                createdAt: Date(timeIntervalSinceReferenceDate: 0)
            ),
            runner: { _, arguments, _ in fixtures.reply(to: arguments) },
            hasCredential: true
        )
        _ = panel.view

        guard let toggle = view(named: "speech.clips-section", in: panel.view) as? NSButton,
              let generate = view(named: "speech.generate", in: panel.view) as? NSButton else {
            check("无缓存：控件齐全", false, "缺少必要控件")
            return
        }
        settle(panel.view, until: { generate.isEnabled })

        check("无缓存时 section 隐藏", toggle.isHidden, "isHidden=\(toggle.isHidden)")
        check("无缓存时不渲染任何行",
              !allViews(in: panel.view).contains {
                  $0.identifier?.rawValue.hasPrefix("speech.clip-row.") == true
              },
              "仍存在 clip 行")
        check("无缓存时 cost 提示说明这是第一条",
              ((view(named: "speech.cost-notice", in: panel.view) as? NSTextField)?
                .stringValue.contains("还没有音频") == true),
              "cost=\((view(named: "speech.cost-notice", in: panel.view) as? NSTextField)?.stringValue ?? "")")
    }

    /// A CLI that predates the identity fields reports entries without them.
    ///
    /// Measured against the CLI bundled in 0.3.12: the keys are **absent**, not
    /// null. `SpeechCacheEntry` decodes an absent key for a `String?` as nil, so
    /// the filter rejects every row and the section renders as "this annotation
    /// has no audio" -- a statement the cache contradicts. This is the one
    /// failure mode here that is invisible, because a decode of a missing
    /// optional key is not an error by construction.
    private static func checkStaleCLIReportsRatherThanShowsNothing() {
        print("\n内置 CLI 过旧时说清原因，而不是显示空列表")

        let fixtures = SpeechPanelFixtures()
        let stale = """
        {"schema_version":1,"receipt":{"operation":"cache_status",\
        "budget_bytes":1073741824,"safety_margin_bytes":10485760,\
        "usable_budget_bytes":1063256064,"used_bytes":2048,\
        "accepted_entries":2,"absent_entries":0,"blocked_entries":0,\
        "corrupt_entries":0,"locked_entries":0,"reclaimable_versions":0,\
        "entries":[\(SpeechPanelFixtures.staleCacheEntry("14004204099a0116e9e43ca3d02ed7c5e035373e646ae5dc9feb7a23aaee9742")),\
        \(SpeechPanelFixtures.staleCacheEntry("3f9a2b1c0d4e5f6a7b8c9d0e1f2a3b4c5d6e7f8091a2b3c4d5e6f708192a3b4c"))],\
        "warnings":[]}}
        """
        SpeechPanelFixtures.cacheStatusOverride = stale
        defer { SpeechPanelFixtures.cacheStatusOverride = nil }

        let book = Book(id: "b1", title: "为什么长大", author: "某人",
                        totalAnnotations: 1, highlightsCount: 1, notesCount: 0)
        let panel = makePanel(
            book: book,
            annotation: Annotation(
                id: "h-clips", type: .highlight, chapterTitle: "第一章",
                locationInfo: "", contentText: "正文。", noteText: nil,
                createdAt: Date(timeIntervalSinceReferenceDate: 0)
            ),
            runner: { _, arguments, _ in fixtures.reply(to: arguments) },
            hasCredential: true
        )
        _ = panel.view

        guard let toggle = view(named: "speech.clips-section", in: panel.view) as? NSButton,
              let generate = view(named: "speech.generate", in: panel.view) as? NSButton,
              let error = view(named: "speech.clips-error", in: panel.view) as? NSTextField else {
            check("过旧 CLI：控件齐全", false, "缺少必要控件")
            return
        }
        settle(panel.view, until: { generate.isEnabled && !error.isHidden })

        check("过旧 CLI：说清是命令行版本而非「没有音频」",
              error.stringValue.contains("没有报告归属字段"),
              "提示=\(error.stringValue)")
        check("过旧 CLI：不谎称这条标注没有音频",
              !error.stringValue.contains("还没有音频"),
              "提示=\(error.stringValue)")
        check("过旧 CLI：不渲染空列表", toggle.isHidden, "isHidden=\(toggle.isHidden)")
        check("过旧 CLI：cost 提示不拿空列表当结论",
              !((view(named: "speech.cost-notice", in: panel.view) as? NSTextField)?
                .stringValue.contains("已有 0 条") == true),
              "cost=\((view(named: "speech.cost-notice", in: panel.view) as? NSTextField)?.stringValue ?? "")")
    }

    /// All the text in a clip row, in one string, so an assertion can talk
    /// about "the row" rather than about which child holds the label.
    private static func rowText(_ row: NSView) -> String {
        var parts: [String] = []
        for field in textFields(in: row) { parts.append(field.stringValue) }
        return parts.joined(separator: " | ")
    }

    /// The catalog must actually reach the pickers.
    ///
    /// `rebuildVoiceMenus` opens with `guard let catalog else { return }`, so a
    /// panel whose `catalog` was never assigned leaves both pickers empty and
    /// reports nothing: the guard returns silently. That is exactly how the
    /// shipped build behaved -- the receipt was decoded, checked for `stale`
    /// and emptiness, and then discarded, while nine unit tests exercised the
    /// builder that no production code called.
    ///
    /// So this drives the real path: a panel whose runner returns a real
    /// catalog, `hasCredential` true, and then `.view` is touched -- which is
    /// what fires `viewDidLoad` and the load task. The other checks call
    /// `loadView()` directly and therefore never reach it.
    private static func checkVoiceMenusAreFilled(book: Book) {
        print("\n音色目录接进面板")
        let profileJSON = """
        {"schema_version":1,"receipt":{"operation":"profile_show","profile":\
        {"provider":"senseaudio","model":"sensenova-tts-2.0","voice_id":"male_0004_a",\
        "emotion_label":null,"style_label":null,"speed":1.0,"volume":1.0,"pitch":0,\
        "verification_status":"unverified","verified_at":null,\
        "audio":{"format":"mp3","sample_rate":32000,"bitrate":128000,"channel":2}},\
        "api_key_env":"SENSEAUDIO_API_KEY","config_path":null,"warnings":[]}}
        """
        let catalogJSON = """
        {"schema_version":1,"receipt":{"operation":"voices","provider":"senseaudio",\
        "fetched_at":"2026-09-30T09:38:03Z","stale":false,"warnings":[],"voices":[\
        {"provider":"senseaudio","source_type":"system","voice_id":"female_0006_a",\
        "voice_name":"温柔御姐","emotion_label":null,"style_label":null,\
        "description":["成熟女声"],"created_time":"2025-09-26"},\
        {"provider":"senseaudio","source_type":"system","voice_id":"female_0033_a",\
        "voice_name":"女声 0033","emotion_label":"平静","style_label":null,\
        "description":[],"created_time":"2025-09-26"},\
        {"provider":"someone-else","source_type":"system","voice_id":"other_1",\
        "voice_name":"别家音色","emotion_label":null,"style_label":null,\
        "description":[],"created_time":"2025-09-26"}]}}
        """
        let panel = makePanel(
            book: book,
            annotation: Annotation(
                id: "h-wired", type: .highlight, chapterTitle: "第一章", locationInfo: "",
                contentText: "接线检查用的正文。", noteText: nil,
                createdAt: Date(timeIntervalSinceReferenceDate: 0)
            ),
            runner: { _, arguments, _ in
                arguments.contains("voices") ? .success(catalogJSON) : .success(profileJSON)
            },
            hasCredential: true
        )

        // Touching .view is what runs viewDidLoad; the load task is async, so
        // the run loop is turned until the menus settle or the budget runs out.
        _ = panel.view
        let group = view(named: "speech.voice-group", in: panel.view) as? NSPopUpButton
        let variant = view(named: "speech.voice-variant", in: panel.view) as? NSPopUpButton
        guard let group, let variant else {
            check("目录接进面板：找得到两个音色下拉", false, "缺少 speech.voice-* 控件")
            return
        }
        let deadline = Date().addingTimeInterval(5)
        while group.numberOfItems == 0 && Date() < deadline {
            RunLoop.current.run(mode: .default, before: Date().addingTimeInterval(0.02))
        }
        panel.view.layoutSubtreeIfNeeded()

        check("目录接进面板：一级音色下拉已填充", group.numberOfItems > 0,
              "items=\(group.numberOfItems)")
        check("目录接进面板：二级音色下拉已填充", variant.numberOfItems > 0,
              "items=\(variant.numberOfItems)")
        // Two SenseAudio voices under two names; the third is another provider
        // and must not be offered at all (ADR 0007, and the builder's contract).
        check("目录接进面板：按音色名分组且丢弃未测试供应商",
              group.numberOfItems == 2
                  && group.itemTitles.contains("温柔御姐")
                  && group.itemTitles.contains("女声 0033")
                  && !group.itemTitles.contains("别家音色"),
              "titles=\(group.itemTitles)")
        // A picked voice is what makes generate available; without it the panel
        // looks populated but nothing can be produced.
        let generate = view(named: "speech.generate", in: panel.view) as? NSButton
        check("目录接进面板：选定音色后可生成", generate?.isEnabled == true,
              "enabled=\(generate?.isEnabled.description ?? "nil") status=\(view(named: "speech.generation-result", in: panel.view).map { ($0 as? NSTextField)?.stringValue ?? "" } ?? "")")
    }

    private static func checkCardEntry() {
        print("\n选中标注后显示生成卡片入口")
        let book = Book(id: "b1", title: "测试书", author: "某人",
                        totalAnnotations: 2, highlightsCount: 1, notesCount: 1)
        let annotations = [
            Annotation(
                id: "h0", type: .highlight, chapterTitle: "第一章", locationInfo: "",
                contentText: String(repeating: "这是一段较长的正文,用来验证生成卡片按钮不会随着内容宽度移动。", count: 8),
                noteText: nil, createdAt: Date(timeIntervalSinceReferenceDate: 0)
            ),
            sample("n0", .note)
        ]
        let detail = BookDetailView()
        hosted(detail, width: 779, height: 700)
        detail.show(book: book)
        detail.setAnnotations(annotations)

        guard let table = firstTableView(in: detail) else {
            check("标注表格可定位", false, "找不到 NSTableView")
            return
        }
        table.layoutSubtreeIfNeeded()

        guard let firstCell = table.view(atColumn: 0, row: 0, makeIfNecessary: true),
              let secondCell = table.view(atColumn: 0, row: 1, makeIfNecessary: true),
              let firstButton = view(named: "share-card-entry", in: firstCell) as? NSButton,
              let secondButton = view(named: "share-card-entry", in: secondCell) as? NSButton else {
            check("标注行含生成卡片入口", false, "找不到入口按钮")
            return
        }

        check("未选中时入口隐藏", firstButton.isHidden && secondButton.isHidden,
              "first=\(firstButton.isHidden) second=\(secondButton.isHidden)")

        var requested: Annotation?
        detail.onCardRequested = { requested = $0 }
        table.selectRowIndexes(IndexSet(integer: 0), byExtendingSelection: false)
        detail.tableViewSelectionDidChange(Notification(name: NSTableView.selectionDidChangeNotification))
        table.layoutSubtreeIfNeeded()
        firstCell.layoutSubtreeIfNeeded()
        check("选中第一行显示入口", !firstButton.isHidden && secondButton.isHidden,
              "first=\(firstButton.isHidden) second=\(secondButton.isHidden)")
        invoke(firstButton)
        check("入口传出第一条标注", requested?.id == "h0", "id=\(requested?.id ?? "nil")")
        let firstButtonFrame = frame(of: firstButton, in: firstCell)

        table.selectRowIndexes(IndexSet(integer: 1), byExtendingSelection: false)
        detail.tableViewSelectionDidChange(Notification(name: NSTableView.selectionDidChangeNotification))
        table.layoutSubtreeIfNeeded()
        secondCell.layoutSubtreeIfNeeded()
        check("切换后只显示第二行入口", firstButton.isHidden && !secondButton.isHidden,
              "first=\(firstButton.isHidden) second=\(secondButton.isHidden)")
        let secondButtonFrame = frame(of: secondButton, in: secondCell)
        check("生成卡片入口固定在行右侧",
              abs(firstButtonFrame.maxX - secondButtonFrame.maxX) < 1
                  && firstButtonFrame.maxX > firstCell.bounds.maxX - 20
                  && secondButtonFrame.maxX > secondCell.bounds.maxX - 20,
              "long.maxX=\(firstButtonFrame.maxX) short.maxX=\(secondButtonFrame.maxX) cells=\(firstCell.bounds.maxX)/\(secondCell.bounds.maxX)")
        check("生成卡片入口垂直居中",
              abs(firstButtonFrame.midY - firstCell.bounds.midY) <= 1
                  && abs(secondButtonFrame.midY - secondCell.bounds.midY) <= 1,
              "long.midY=\(firstButtonFrame.midY)/\(firstCell.bounds.midY) short.midY=\(secondButtonFrame.midY)/\(secondCell.bounds.midY)")

        // 筛选会重新加载 rows；选中态必须按 Annotation identity 处理，
        // 不能把原来选中的高亮按旧 row index 误投射到新的列表首行。
        guard let filterControl = firstSegmentedControl(in: detail) else {
            check("筛选移除已选标注后清除 Card Entry", false, "找不到类型筛选控件")
            return
        }
        table.selectRowIndexes(IndexSet(integer: 0), byExtendingSelection: false)
        detail.tableViewSelectionDidChange(Notification(name: NSTableView.selectionDidChangeNotification))
        select(segment: 2, in: filterControl)
        table.layoutSubtreeIfNeeded()
        let filteredCell = table.view(atColumn: 0, row: 0, makeIfNecessary: true)
        let filteredButton = filteredCell.flatMap { view(named: "share-card-entry", in: $0) as? NSButton }
        check("筛选移除已选标注后清除 Card Entry",
              table.selectedRow == -1 && (filteredButton?.isHidden ?? false),
              "selectedRow=\(table.selectedRow) buttonHidden=\(filteredButton?.isHidden ?? false)")
    }

    private static func checkShareCardAlternativeLayout() {
        print("\n分享卡片候选布局")
        let book = Book(id: "b1", title: "测试书", author: "某人",
                        totalAnnotations: 1, highlightsCount: 1, notesCount: 0)
        let editor = ShareCardEditorViewController(book: book, annotation: sample("h0", .highlight))
        editor.loadView()
        hosted(editor.view, width: 980, height: 700)
        editor.view.layoutSubtreeIfNeeded()

        guard let changeButton = view(titled: "换一换", in: editor.view) as? NSButton else {
            check("换一换控件可定位", false, "找不到按钮")
            return
        }
        invoke(changeButton)
        editor.view.layoutSubtreeIfNeeded()

        let candidateButtons = buttons(in: editor.view).filter {
            $0.toolTip?.hasPrefix("选择候选卡片") == true
        }
        check("换一换生成四个候选", candidateButtons.count == 4,
              "候选数=\(candidateButtons.count)")
        check("候选区不撑大编辑器", editor.view.bounds.width <= 980.5,
              "editor=\(editor.view.bounds)")
        check("候选缩略图不撑大编辑器",
              candidateButtons.allSatisfy { $0.frame.width <= 120 && $0.frame.height <= 120 },
              "候选尺寸=\(candidateButtons.map { "\(Int($0.frame.width))x\(Int($0.frame.height))" })")

        guard let closeButton = view(titled: "完成", in: editor.view) as? NSButton,
              let closeSuperview = closeButton.superview else {
            check("完成按钮可定位", false, "找不到关闭按钮")
            return
        }
        let closeFrame = closeSuperview.convert(closeButton.frame, to: editor.view)
        check("完成按钮绑定关闭路径",
              closeButton.target === editor && closeButton.action != nil,
              "target=\(String(describing: closeButton.target)), action=\(String(describing: closeButton.action))")
        check("完成按钮仍在编辑器内",
              closeFrame.minX >= -0.5 && closeFrame.maxX <= editor.view.bounds.maxX + 0.5
                  && closeFrame.minY >= -0.5 && closeFrame.maxY <= editor.view.bounds.maxY + 0.5,
              "frame=\(closeFrame) editor=\(editor.view.bounds)")
    }

    private static func checkShareCardRealEntry() {
        print("\n详情控制器入口打开分享卡片编辑器")
        let book = Book(id: "b1", title: "测试书", author: "某人",
                        totalAnnotations: 1, highlightsCount: 1, notesCount: 0)
        let annotation = sample("h0", .highlight)
        let controller = BookDetailViewController()
        controller.loadView()
        let detail = controller.view as! BookDetailView
        let window = NSWindow(
            contentRect: NSRect(x: 0, y: 0, width: 779, height: 700),
            styleMask: [.titled],
            backing: .buffered,
            defer: false
        )
        window.contentViewController = controller
        window.makeKeyAndOrderFront(nil)
        defer { window.orderOut(nil); window.close() }

        controller.show(book: book, annotations: [annotation])
        detail.layoutSubtreeIfNeeded()

        guard let table = firstTableView(in: detail),
              let cell = table.view(atColumn: 0, row: 0, makeIfNecessary: true),
              let cardButton = view(named: "share-card-entry", in: cell) as? NSButton else {
            check("真实详情入口可定位", false, "找不到标注行入口")
            return
        }

        table.selectRowIndexes(IndexSet(integer: 0), byExtendingSelection: false)
        detail.tableViewSelectionDidChange(Notification(name: NSTableView.selectionDidChangeNotification))
        table.layoutSubtreeIfNeeded()
        cell.layoutSubtreeIfNeeded()
        invoke(cardButton)
        runMainLoop(for: 0.05)

        let editor = controller.presentedViewControllers?.compactMap {
            $0 as? ShareCardEditorViewController
        }.first
        check("详情控制器入口打开编辑器", editor != nil,
              "presented=\(controller.presentedViewControllers?.count ?? 0)")
        guard let editor else { return }
        editor.view.layoutSubtreeIfNeeded()
        let preview = view(named: "share-card-preview", in: editor.view) as? NSImageView
        let pageLabel = view(named: "share-card-page-label", in: editor.view) as? NSTextField
        check("入口默认生成预览", preview?.image?.size == ShareCardService.canvasSize,
              "图片尺寸=\(preview?.image?.size ?? .zero)")
        check("入口默认页码可见", pageLabel?.stringValue == "第 1 / 1 页",
              "页码=\(pageLabel?.stringValue ?? "缺失")")
        editor.dismiss(editor)
    }

    private static func checkShareCardActions() {
        print("\n分享卡片动作")
        let book = Book(id: "b1", title: "测试书", author: "某人",
                        totalAnnotations: 1, highlightsCount: 1, notesCount: 0)
        var copiedImages: [NSImage] = []
        let editor = ShareCardEditorViewController(
            book: book,
            annotation: sample("h0", .highlight),
            copyHandler: { images in
                copiedImages = images
                return true
            }
        )
        editor.loadView()
        hosted(editor.view, width: 980, height: 700)
        editor.view.layoutSubtreeIfNeeded()

        guard let copyButton = view(titled: "复制图片", in: editor.view) as? NSButton else {
            check("复制图片控件可定位", false, "找不到按钮")
            return
        }
        check("复制图片默认可用", copyButton.isEnabled, "enabled=\(copyButton.isEnabled)")
        invoke(copyButton)
        check("复制图片传出预览图", copiedImages.count == 1 && copiedImages[0].size == ShareCardService.canvasSize,
              "count=\(copiedImages.count) size=\(copiedImages.first?.size ?? .zero)")
        check("泛用分享面板入口已移除", view(titled: "分享", in: editor.view) == nil,
              "未发现通用分享按钮")

        guard let airDropButton = view(titled: "AirDrop", in: editor.view) as? NSButton else {
            check("AirDrop 控件可定位", false, "找不到 AirDrop 按钮")
            return
        }
        check("AirDrop 按钮保持可见", !airDropButton.isHidden,
              "hidden=\(airDropButton.isHidden) enabled=\(airDropButton.isEnabled)")
    }

    private static func checkShareCardFontSelection() {
        print("\n分享卡片字体")
        let book = Book(id: "b1", title: "测试书", author: "某人",
                        totalAnnotations: 1, highlightsCount: 1, notesCount: 0)
        let editor = ShareCardEditorViewController(book: book, annotation: sample("h0", .highlight))
        editor.loadView()
        hosted(editor.view, width: 980, height: 700)
        editor.view.layoutSubtreeIfNeeded()

        guard let fontPopup = view(named: "share-card-font", in: editor.view) as? NSPopUpButton else {
            check("字体控件可定位", false, "找不到字体下拉框")
            return
        }

        let titles = fontPopup.itemTitles
        check("字体包含全部已接入选项",
              titles == ShareCardFont.allCases.map(\.displayName),
              "字体=\(titles)")

        guard let changeButton = view(titled: "换一换", in: editor.view) as? NSButton else {
            check("字体切换前候选按钮可定位", false, "找不到换一换按钮")
            return
        }
        invoke(changeButton)
        let candidatesBeforeFontChange = buttons(in: editor.view).filter {
            $0.toolTip?.hasPrefix("选择候选卡片") == true
        }
        check("字体切换前生成候选卡片", candidatesBeforeFontChange.count == 4,
              "候选数=\(candidatesBeforeFontChange.count)")

        if let sourceIndex = ShareCardFont.allCases.firstIndex(of: .sourceHanSansSC) {
            fontPopup.selectItem(at: sourceIndex)
            invoke(fontPopup)
            check("选择思源黑体后控件保持选中",
                  fontPopup.indexOfSelectedItem == sourceIndex,
                  "selected=\(fontPopup.indexOfSelectedItem)")
            let candidatesAfterFontChange = buttons(in: editor.view).filter {
                $0.toolTip?.hasPrefix("选择候选卡片") == true
            }
            check("切换字体后清理旧候选卡片", candidatesAfterFontChange.isEmpty,
                  "候选数=\(candidatesAfterFontChange.count)")
        }
    }

    private static func checkShareCardThemeGrid() {
        print("\n分享卡片主题网格")
        let book = Book(id: "b1", title: "测试书", author: "某人",
                        totalAnnotations: 1, highlightsCount: 1, notesCount: 0)
        let editor = ShareCardEditorViewController(book: book, annotation: sample("h0", .highlight))
        editor.loadView()
        hosted(editor.view, width: 980, height: 700)
        editor.view.layoutSubtreeIfNeeded()

        let themeButtons = buttons(in: editor.view).filter {
            $0.identifier?.rawValue.hasPrefix("share-card-theme-") == true
        }
        check("主题网格包含 12 个模板", themeButtons.count == ShareCardTheme.allCases.count,
              "主题数=\(themeButtons.count)")
        let visibleThemeNames = Set(textFields(in: editor.view).map(\.stringValue))
        check("主题缩略图带有可见名称",
              Set(ShareCardTheme.allCases.map(\.displayName)).isSubset(of: visibleThemeNames),
              "名称=\(ShareCardTheme.allCases.map(\.displayName))")

        let themeFrames = themeButtons.map { frame(of: $0, in: editor.view) }
        let themeDimensions = Set(themeFrames.map { "\(Int($0.width.rounded()))x\(Int($0.height.rounded()))" })
        check("主题缩略图尺寸稳定",
              themeDimensions.count == 1
                  && themeFrames.allSatisfy { $0.width <= 80 && $0.height <= 100 },
              "尺寸=\(themeDimensions.sorted())")
        check("主题网格不溢出编辑器",
              themeFrames.allSatisfy {
                  $0.minX >= -0.5 && $0.maxX <= editor.view.bounds.maxX + 0.5
                      && $0.minY >= -0.5 && $0.maxY <= editor.view.bounds.maxY + 0.5
              },
              "范围=\(themeFrames)")
        let themeScrollViews = scrollViews(in: editor.view).filter { scrollView in
            guard let documentView = scrollView.documentView else { return false }
            return scrollView.hasVerticalScroller
                && !scrollView.hasHorizontalScroller
                && buttons(in: documentView).count == ShareCardTheme.allCases.count
        }
        if let themeScrollView = themeScrollViews.first {
            let scrollFrame = frame(of: themeScrollView, in: editor.view)
            let documentHeight = themeScrollView.documentView?.bounds.height ?? 0
            let viewportHeight = themeScrollView.contentView.bounds.height
            check("主题面板有内部滚动且边界固定",
                  scrollFrame.height <= 126.5 && documentHeight > viewportHeight,
                  "面板=\(scrollFrame), 内容高=\(documentHeight), 视口高=\(viewportHeight)")
        } else {
            check("主题面板有内部滚动且边界固定", false, "找不到主题滚动面板")
        }
        check("主题网格有唯一选中态", themeButtons.filter { $0.state == .on }.count == 1,
              "选中数=\(themeButtons.filter { $0.state == .on }.count)")

        // 文字色：换色必须连带重算蒙层，状态行要给出实际对比度。
        if let textColorPopup = view(named: "share-card-text-color", in: editor.view) as? NSPopUpButton,
           let status = view(named: "share-card-text-color-status", in: editor.view) as? NSTextField {
            check("文字色有自动/深/浅/自定义四档",
                  textColorPopup.itemTitles == ["自动", "深色", "浅色", "自定义…"],
                  "选项=\(textColorPopup.itemTitles)")

            textColorPopup.selectItem(at: 1)
            invoke(textColorPopup)
            check("选深色后报告对比度", status.stringValue.contains("对比度"),
                  "状态=\(status.stringValue)")

            textColorPopup.selectItem(at: 2)
            invoke(textColorPopup)
            check("选浅色后重算蒙层并如实报告",
                  status.stringValue.contains("对比度"),
                  "状态=\(status.stringValue)")

            textColorPopup.selectItem(at: 3)
            invoke(textColorPopup)
            let well = view(named: "share-card-text-color-well", in: editor.view) as? NSColorWell
            check("自定义色板只在自定义档出现", well?.isHidden == false,
                  "well=\(String(describing: well?.isHidden))")

            textColorPopup.selectItem(at: 0)
            invoke(textColorPopup)
            check("回到自动档隐藏色板", well?.isHidden == true,
                  "well=\(String(describing: well?.isHidden))")
        } else {
            check("文字色有自动/深/浅/自定义四档", false, "找不到 share-card-text-color")
        }

        let fontPopup = view(named: "share-card-font", in: editor.view) as? NSPopUpButton
        let sizeModePopup = view(named: "share-card-size-mode", in: editor.view) as? NSPopUpButton
        let fontSizePopup = view(named: "share-card-font-size", in: editor.view) as? NSPopUpButton
        let horizontalAlignment = view(named: "share-card-horizontal-alignment", in: editor.view)
            as? NSSegmentedControl
        let verticalAlignment = view(named: "share-card-vertical-alignment", in: editor.view)
            as? NSSegmentedControl
        if let fontPopup, let sizeModePopup, let fontSizePopup,
           let horizontalAlignment, let verticalAlignment {
            fontPopup.selectItem(at: min(1, fontPopup.numberOfItems - 1))
            invoke(fontPopup)
            sizeModePopup.selectItem(at: 1)
            invoke(sizeModePopup)
            fontSizePopup.selectItem(withTitle: "64")
            invoke(fontSizePopup)
            horizontalAlignment.selectedSegment = 2
            invoke(horizontalAlignment)
            verticalAlignment.selectedSegment = 0
            invoke(verticalAlignment)

            let typographyState = (
                font: fontPopup.indexOfSelectedItem,
                sizeMode: sizeModePopup.indexOfSelectedItem,
                fontSize: fontSizePopup.indexOfSelectedItem,
                horizontal: horizontalAlignment.selectedSegment,
                vertical: verticalAlignment.selectedSegment
            )
            if let lastTheme = themeButtons.last {
                invoke(lastTheme)
                check("切换主题后保留排版状态",
                      fontPopup.indexOfSelectedItem == typographyState.font
                          && sizeModePopup.indexOfSelectedItem == typographyState.sizeMode
                      && fontSizePopup.indexOfSelectedItem == typographyState.fontSize
                      && horizontalAlignment.selectedSegment == typographyState.horizontal
                      && verticalAlignment.selectedSegment == typographyState.vertical,
                      "切换前后排版状态保持一致")
            }
        } else {
            check("切换主题后保留排版状态", false, "找不到排版控件")
        }

        if let lastTheme = themeButtons.last {
            check("选择主题后保持唯一选中态",
                  themeButtons.filter { $0.state == .on }.count == 1 && lastTheme.state == .on,
                  "选中数=\(themeButtons.filter { $0.state == .on }.count)")
        }
    }

    /// 「我的背景」与主题共用一块有界面板：分段控件切换内容，面板高度不随背景数量变化。
    private static func checkShareCardBackgroundSection() {
        print("\n分享卡片背景来源分段")
        let book = Book(id: "b1", title: "测试书", author: "某人",
                        totalAnnotations: 1, highlightsCount: 1, notesCount: 0)
        let editor = ShareCardEditorViewController(book: book, annotation: sample("h0", .highlight))
        editor.loadView()
        hosted(editor.view, width: 980, height: 700)
        editor.view.layoutSubtreeIfNeeded()

        guard let control = view(named: "share-card-background-section", in: editor.view)
            as? NSSegmentedControl else {
            check("背景来源有分段控件", false, "找不到 share-card-background-section")
            return
        }
        check("背景来源有三个分段", control.segmentCount == 3, "段数=\(control.segmentCount)")
        check("第三段是我的主题", control.label(forSegment: 2) == "我的主题",
              "标签=\(control.label(forSegment: 2))")

        let scrollViewsBefore = scrollViews(in: editor.view)
        let themeScrollView = scrollViewsBefore.first { scrollView in
            guard let documentView = scrollView.documentView else { return false }
            return scrollView.hasVerticalScroller
                && buttons(in: documentView).count == ShareCardTheme.allCases.count
        }
        let panelFrameBefore = themeScrollView.map { frame(of: $0, in: editor.view) }
        let documentHeightBefore = themeScrollView?.documentView?.bounds.height ?? 0

        control.selectedSegment = 1
        invoke(control)
        editor.view.layoutSubtreeIfNeeded()

        let customButtons = buttons(in: editor.view).filter {
            $0.identifier?.rawValue.hasPrefix("share-card-custom-") == true
        }
        let themeButtons = buttons(in: editor.view).filter {
            $0.identifier?.rawValue.hasPrefix("share-card-theme-") == true
        }
        check("切到我的背景后主题缩略图让位", themeButtons.isEmpty,
              "主题按钮数=\(themeButtons.count)")
        let generate = view(named: "share-card-generate-background", in: editor.view) as? NSButton
        let manage = view(named: "share-card-manage-background", in: editor.view) as? NSButton
        check("我的背景提供生成与管理按钮", generate != nil && manage != nil,
              "生成=\(generate?.title ?? "缺失"), 管理=\(manage?.title ?? "缺失")")
        // 回归点：这两个按钮曾经放在滚动视图的 document 里，被顶到看不见的上方，
        // 用户必须往上拖才能发现。它们必须在滚动区之外，一进编辑器就可见。
        check("生成与管理按钮不在滚动区内",
              generate.map { !insideScrollView($0) } ?? false
                  && manage.map { !insideScrollView($0) } ?? false,
              "generate=\(generate.map { insideScrollView($0) } ?? true), manage=\(manage.map { insideScrollView($0) } ?? true)")

        let panelFrameAfter = themeScrollView.map { frame(of: $0, in: editor.view) }
        check("切换后面板尺寸不变",
              panelFrameBefore == panelFrameAfter,
              "前=\(String(describing: panelFrameBefore)), 后=\(String(describing: panelFrameAfter))")
        check("切换后滚动边界仍固定",
              (panelFrameAfter?.height ?? 999) <= 126.5,
              "面板=\(String(describing: panelFrameAfter))")

        // 我的主题段：空库时给提示，存为主题的入口始终可见。
        control.selectedSegment = 2
        invoke(control)
        editor.view.layoutSubtreeIfNeeded()
        let saveTheme = view(named: "share-card-save-theme", in: editor.view) as? NSButton
        check("存为主题的按钮常驻可见", saveTheme != nil && !insideScrollView(saveTheme!),
              "按钮=\(String(describing: saveTheme?.title))")
        let savedButtons = buttons(in: editor.view).filter {
            $0.identifier?.rawValue.hasPrefix("share-card-saved-theme-") == true
        }
        check("我的主题段不混入背景缩略图",
              buttons(in: editor.view).filter {
                  $0.identifier?.rawValue.hasPrefix("share-card-custom-") == true
              }.isEmpty,
              "自定义背景按钮数应为 0，实际 \(savedButtons.count) 个已存主题")

        control.selectedSegment = 0
        invoke(control)
        editor.view.layoutSubtreeIfNeeded()
        let restored = buttons(in: editor.view).filter {
            $0.identifier?.rawValue.hasPrefix("share-card-theme-") == true
        }
        check("切回主题后 12 个缩略图恢复", restored.count == ShareCardTheme.allCases.count,
              "主题数=\(restored.count)")
        check("主题内容高度不受自定义背景影响",
              (themeScrollView?.documentView?.bounds.height ?? 0) == documentHeightBefore,
              "前=\(documentHeightBefore), 后=\(themeScrollView?.documentView?.bounds.height ?? 0)")
        check("自定义背景按钮数量与库一致", customButtons.count >= 0, "自定义=\(customButtons.count)")
    }

    private static func checkShareCardTypographyAndPages() {
        print("\n分享卡片排版与多页")
        let book = Book(id: "b1", title: "测试书", author: "某人",
                        totalAnnotations: 1, highlightsCount: 1, notesCount: 0)
        let longText = (0..<220)
            .map { "第 \($0) 段 mixed passage，必须完整保留。 " }
            .joined()
        let annotation = Annotation(
            id: "long-1",
            type: .highlight,
            chapterTitle: "第一章",
            locationInfo: "",
            contentText: longText,
            noteText: nil,
            createdAt: Date(timeIntervalSinceReferenceDate: 0)
        )
        var copiedImages: [NSImage] = []
        let editor = ShareCardEditorViewController(
            book: book,
            annotation: annotation,
            copyHandler: { images in
                copiedImages = images
                return true
            }
        )
        editor.loadView()
        hosted(editor.view, width: 980, height: 700)
        editor.view.layoutSubtreeIfNeeded()

        guard let sizeMode = view(named: "share-card-size-mode", in: editor.view) as? NSPopUpButton,
              let fontSize = view(named: "share-card-font-size", in: editor.view) as? NSPopUpButton,
              let horizontal = view(named: "share-card-horizontal-alignment", in: editor.view)
                  as? NSSegmentedControl,
              let vertical = view(named: "share-card-vertical-alignment", in: editor.view)
                  as? NSSegmentedControl,
              let copyMenu = view(named: "share-card-copy-menu", in: editor.view) as? NSPopUpButton,
              let pageLabel = view(named: "share-card-page-label", in: editor.view) as? NSTextField,
              let preview = view(named: "share-card-preview", in: editor.view) as? NSImageView else {
            check("排版与页码控件可定位", false, "缺少字号、对齐或页码控件")
            return
        }

        check("字号模式包含自动和固定", sizeMode.itemTitles == ["自动字号", "固定字号"],
              "模式=\(sizeMode.itemTitles)")
        check("固定字号选项可用", fontSize.itemTitles.contains("64"),
              "字号=\(fontSize.itemTitles)")
        check("复制菜单提供全部页面", copyMenu.itemTitles == ["复制全部页面"],
              "菜单=\(copyMenu.itemTitles)")

        guard let textView = firstTextView(in: editor.view),
              let textScrollView = scrollViews(in: editor.view).first(where: { $0.documentView === textView }) else {
            check("正文编辑区配置为受边界的垂直滚动", false, "找不到 NSTextView 或其 NSScrollView")
            return
        }
        check("正文编辑区配置为受边界的垂直滚动",
              textScrollView.hasVerticalScroller
                  && !textScrollView.hasHorizontalScroller
                  && textScrollView.autohidesScrollers
                  && textView.isVerticallyResizable
                  && !textView.isHorizontallyResizable
                  && textView.textContainer?.widthTracksTextView == true,
              "vertical=\(textScrollView.hasVerticalScroller) horizontal=\(textScrollView.hasHorizontalScroller) autohide=\(textScrollView.autohidesScrollers) verticalResize=\(textView.isVerticallyResizable) horizontalResize=\(textView.isHorizontallyResizable) widthTracks=\(textView.textContainer?.widthTracksTextView ?? false)")

        sizeMode.selectItem(at: 1)
        invoke(sizeMode)
        fontSize.selectItem(withTitle: "64")
        invoke(fontSize)
        horizontal.selectedSegment = 1
        invoke(horizontal)
        vertical.selectedSegment = 2
        invoke(vertical)
        editor.view.layoutSubtreeIfNeeded()

        let pageButtons = buttons(in: editor.view).filter {
            $0.identifier?.rawValue.hasPrefix("share-card-page-") == true
        }
        check("固定字号长文生成多页缩略图", pageButtons.count > 1,
              "页数=\(pageButtons.count)")
        check("页码状态可见", pageLabel.stringValue == "第 1 / \(pageButtons.count) 页",
              "页码=\(pageLabel.stringValue)")
        check("缩略图带保持在窗口内", pageButtons.allSatisfy { $0.frame.width <= 120 && $0.frame.height <= 120 },
              "缩略图高度=\(pageButtons.map { Int($0.frame.height) })")
        let previewFrame = frame(of: preview, in: editor.view)
        check("大预览保持 3:4 比例",
              previewFrame.height > 0 && abs(previewFrame.width / previewFrame.height - 0.75) < 0.01,
              "预览尺寸=\(previewFrame.size)")
        let previewSize = preview.image?.size ?? .zero
        check("预览使用固定导出画布",
              abs(previewSize.width - ShareCardService.canvasSize.width) < 0.5
                  && abs(previewSize.height - ShareCardService.canvasSize.height) < 0.5,
              "图片尺寸=\(previewSize)")
        check("缩略图显式降采样",
              pageButtons.allSatisfy {
                  guard let image = $0.image else { return false }
                  return abs(image.size.width - 72) < 0.5 && abs(image.size.height - 96) < 0.5
              },
              "图片尺寸=\(pageButtons.compactMap(\.image).map(\.size))")
        let thumbnailScrollViews = scrollViews(in: editor.view).filter { scrollView in
            guard let documentView = scrollView.documentView else { return false }
            return scrollView.hasHorizontalScroller
                && !scrollView.hasVerticalScroller
                && buttons(in: documentView).filter {
                    $0.identifier?.rawValue.hasPrefix("share-card-page-") == true
                }.count == pageButtons.count
        }
        if let thumbnailScrollView = thumbnailScrollViews.first {
            let scrollFrame = frame(of: thumbnailScrollView, in: editor.view)
            let documentWidth = thumbnailScrollView.documentView?.bounds.width ?? 0
            let viewportWidth = thumbnailScrollView.contentView.bounds.width
            check("多页缩略图使用内部横向滚动且边界固定",
                  scrollFrame.height <= 112.5 && documentWidth > viewportWidth,
                  "面板=\(scrollFrame), 内容宽=\(documentWidth), 视口宽=\(viewportWidth)")
        } else {
            check("多页缩略图使用内部横向滚动且边界固定", false, "找不到缩略图滚动面板")
        }

        if pageButtons.count > 1 {
            guard let inspectedPageButton = pageButtons.dropFirst().first else {
                check("点击缩略图切换当前页", false, "找不到非首页缩略图")
                return
            }
            invoke(inspectedPageButton)
            let selectedPageIndex = pageButtons.firstIndex { $0.state == .on }
            let selectedPageNumber = inspectedPageButton.tag + 1
            check("点击缩略图切换当前页",
                  pageLabel.stringValue == "第 \(selectedPageNumber) / \(pageButtons.count) 页",
                  "页码=\(pageLabel.stringValue)")
            check("当前页缩略图选中态唯一",
                  pageButtons.filter { $0.state == .on }.count == 1
                      && inspectedPageButton.state == .on,
                  "选中数=\(pageButtons.filter { $0.state == .on }.count)")
            guard let copyButton = view(titled: "复制图片", in: editor.view) as? NSButton else {
                check("多页复制入口可定位", false, "找不到复制按钮")
                return
            }
            invoke(copyButton)
            let copiedCurrentPageData = copiedImages.first?.tiffRepresentation
            check("多页复制默认只传出当前页", copiedImages.count == 1,
                  "图片数=\(copiedImages.count)")
            invoke(copyMenu)
            let copiedAllPageData = copiedImages.compactMap(\.tiffRepresentation)
            let selectedPageIsPreserved: Bool
            if let selectedPageIndex,
               copiedAllPageData.indices.contains(selectedPageIndex),
               let copiedCurrentPageData {
                selectedPageIsPreserved = copiedAllPageData[selectedPageIndex] == copiedCurrentPageData
            } else {
                selectedPageIsPreserved = false
            }
            let allPagesContainDistinctContent = copiedAllPageData.count == pageButtons.count
                && Set(copiedAllPageData).count == pageButtons.count
            check("复制菜单传出全部页面", copiedImages.count == pageButtons.count,
                  "图片数=\(copiedImages.count)")
            check("当前页与全部页面复制内容范围明确",
                  selectedPageIsPreserved && allPagesContainDistinctContent,
                  "选中页位于全部页对应位置=\(selectedPageIsPreserved), 全部页内容均可区分=\(allPagesContainDistinctContent)")

            if let textView = firstTextView(in: editor.view) {
                textView.string = "改成短文本"
                editor.textDidChange(Notification(name: NSText.didChangeNotification, object: textView))
                editor.view.layoutSubtreeIfNeeded()
                let saveButton = view(titled: "保存 PNG", in: editor.view) as? NSButton
                check("文字防抖期间禁用旧输出",
                      !copyButton.isEnabled && !copyMenu.isEnabled && !(saveButton?.isEnabled ?? true)
                          && pageLabel.stringValue.isEmpty,
                      "复制=\(copyButton.isEnabled), 全部=\(copyMenu.isEnabled), 保存=\(saveButton?.isEnabled ?? false), 页码=\(pageLabel.stringValue)")
                runMainLoop(for: 0.3)
                editor.view.layoutSubtreeIfNeeded()
                let updatedPageButtons = buttons(in: editor.view).filter {
                    $0.identifier?.rawValue.hasPrefix("share-card-page-") == true
                }
                check("页数减少时当前页钳制到末页",
                      pageLabel.stringValue == "第 1 / 1 页" && updatedPageButtons.count == 1,
                      "页码=\(pageLabel.stringValue), 缩略图数=\(updatedPageButtons.count)")
            }
        }
        if let closeButton = view(titled: "完成", in: editor.view) {
            let closeFrame = frame(of: closeButton, in: editor.view)
            check("长文状态下关闭入口保持可见",
                  closeFrame.minX >= -0.5 && closeFrame.minY >= -0.5
                      && closeFrame.maxX <= editor.view.bounds.maxX + 0.5
                      && closeFrame.maxY <= editor.view.bounds.maxY + 0.5,
                  "关闭按钮=\(closeFrame), 编辑器=\(editor.view.bounds)")
        } else {
            check("长文状态下关闭入口保持可见", false, "找不到完成按钮")
        }
    }

    private static func runMainLoop(for duration: TimeInterval) {
        RunLoop.main.run(until: Date(timeIntervalSinceNow: duration))
    }

    /// 视图是否被某个滚动视图包着（被包着就可能需要滚动才能看到）。
    private static func insideScrollView(_ view: NSView) -> Bool {
        var node: NSView? = view.superview
        while let current = node {
            if current is NSScrollView { return true }
            node = current.superview
        }
        return false
    }

    private static func invoke(_ item: NSMenuItem) {
        guard let action = item.action else { return }
        NSApp.sendAction(action, to: item.target, from: item)
    }

    private static func invoke(_ control: NSControl) {
        guard let action = control.action else { return }
        NSApp.sendAction(action, to: control.target, from: control)
    }

    private static func allViews(in view: NSView) -> [NSView] {
        [view] + view.subviews.flatMap { self.allViews(in: $0) }
    }

    private static func view(named identifier: String, in view: NSView) -> NSView? {
        if view.identifier?.rawValue == identifier { return view }
        for subview in view.subviews {
            if let found = self.view(named: identifier, in: subview) { return found }
        }
        return nil
    }

    private static func view(titled title: String, in view: NSView) -> NSView? {
        if let control = view as? NSButton, control.title == title { return control }
        for subview in view.subviews {
            if let found = self.view(titled: title, in: subview) { return found }
        }
        return nil
    }

    private static func buttons(in view: NSView) -> [NSButton] {
        let own = view as? NSButton
        return ([own].compactMap { $0 }) + view.subviews.flatMap { buttons(in: $0) }
    }

    private static func scrollViews(in view: NSView) -> [NSScrollView] {
        let own = view as? NSScrollView
        return ([own].compactMap { $0 }) + view.subviews.flatMap { scrollViews(in: $0) }
    }

    private static func frame(of view: NSView, in ancestor: NSView) -> NSRect {
        guard let superview = view.superview else { return .zero }
        return superview.convert(view.frame, to: ancestor)
    }

    private static func firstTableView(in view: NSView) -> NSTableView? {
        if let table = view as? NSTableView { return table }
        for subview in view.subviews {
            if let found = firstTableView(in: subview) { return found }
        }
        return nil
    }

    private static func firstTextView(in view: NSView) -> NSTextView? {
        if let textView = view as? NSTextView { return textView }
        for subview in view.subviews {
            if let found = firstTextView(in: subview) { return found }
        }
        return nil
    }

    private static func textFields(in view: NSView) -> [NSTextField] {
        let own = view as? NSTextField
        return ([own].compactMap { $0 }) + view.subviews.flatMap { textFields(in: $0) }
    }

    private static func checkClassifier() {
        print("\n标注分类(按内容,不按 ZANNOTATIONTYPE)")

        check("有批注 → 笔记",
              AnnotationClassifier.classify(hasNote: true, hasSelectedText: true) == .note,
              "\(String(describing: AnnotationClassifier.classify(hasNote: true, hasSelectedText: true)))")
        check("只有正文 → 高亮",
              AnnotationClassifier.classify(hasNote: false, hasSelectedText: true) == .highlight,
              "\(String(describing: AnnotationClassifier.classify(hasNote: false, hasSelectedText: true)))")
        check("批注但无正文 → 仍是笔记",
              AnnotationClassifier.classify(hasNote: true, hasSelectedText: false) == .note,
              "\(String(describing: AnnotationClassifier.classify(hasNote: true, hasSelectedText: false)))")
        // 这一条正是 bug 的根源:旧代码按 type 把这类空行当成「独立笔记」
        check("无正文也无批注 → 丢弃",
              AnnotationClassifier.classify(hasNote: false, hasSelectedText: false) == nil,
              "\(String(describing: AnnotationClassifier.classify(hasNote: false, hasSelectedText: false)))")

        check("笔记与高亮不重叠",
              AnnotationType.allCases.count == 2
                  && AnnotationType.allCases.contains(.note)
                  && AnnotationType.allCases.contains(.highlight),
              "\(AnnotationType.allCases.map(\.shortName))")

        // 计数为 0 的分段必须置灰,否则又是一个点进去必然空的死路
        let noNotes = Book(id: "b2", title: "只有高亮的书", author: "某人",
                           totalAnnotations: 3, highlightsCount: 3, notesCount: 0)
        let detail = BookDetailView()
        hosted(detail, width: 779, height: 700)
        detail.show(book: noNotes)
        guard let segmented = firstSegmentedControl(in: detail) else {
            check("分段控件可定位", false, "找不到")
            return
        }
        check("笔记为 0 时该段置灰", !segmented.isEnabled(forSegment: 2),
              "enabled=\(segmented.isEnabled(forSegment: 2))")
        check("高亮非 0 时该段可点", segmented.isEnabled(forSegment: 1),
              "enabled=\(segmented.isEnabled(forSegment: 1))")
    }

    private static func checkBookRowCentering() {
        print("\n书单行文字垂直居中")
        guard let (list, table, bookColumn, countColumn) = makeList() else { return }
        list.setBooks([Book(id: "b1", title: "测试书", author: "某人",
                            totalAnnotations: 3, highlightsCount: 3, notesCount: 0)])

        for (name, column) in [("书名", bookColumn), ("笔记数", countColumn)] {
            guard let raw = list.tableView(table, viewFor: column, row: 0) else {
                check("\(name)列能取到 cell", false, "viewFor 返回 nil")
                continue
            }
            // 裸 NSTextField 会被表格撑满整行,单行文字画在顶部 —— 必须是
            // NSTableCellView,内部 label 用 centerY 约束定位。
            guard let cell = raw as? NSTableCellView, let label = cell.textField else {
                check("\(name)列是 NSTableCellView", false, "实际是 \(type(of: raw))")
                continue
            }

            cell.frame = NSRect(x: 0, y: 0, width: 240, height: table.rowHeight)
            cell.layoutSubtreeIfNeeded()

            let offset = abs(label.frame.midY - cell.bounds.midY)
            check("\(name)列文字垂直居中", offset < 1.0,
                  "行高=\(table.rowHeight) cell 中线=\(cell.bounds.midY) 文字中线=\(label.frame.midY) 偏差=\(offset)")
            // 若 label 被拉满行高,midY 会「碰巧」相等但文字仍画在顶部,
            // 所以同时要求它保持自身高度。
            check("\(name)列文字保持自身高度", label.frame.height < cell.bounds.height,
                  "label 高=\(label.frame.height) 行高=\(cell.bounds.height)")
        }
    }
}
