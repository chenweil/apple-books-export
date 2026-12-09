import AppKit

/// 自定义背景管理：看、改名、删除、在 Finder 里定位。
///
/// 背景库的所有权在用户手里：改名只改展示名，删除同时删索引与 PNG。这里不提供「重新生成」，
/// 因为重新生成必然计费；提示词仍然保存着，需要时在生成面板里手改更安全。
final class BackgroundManagerViewController: NSViewController, NSTableViewDataSource, NSTableViewDelegate {
    private let service: BackgroundService
    private let cardService: ShareCardService
    private let onChange: () -> Void

    private let tableView = NSTableView()
    private let scrollView = NSScrollView()
    private let emptyLabel = NSTextField(labelWithString: "还没有自定义背景。")
    private let statusLabel = NSTextField(labelWithString: "")
    private let revealButton = NSButton(title: "在 Finder 中显示", target: nil, action: nil)
    private let renameButton = NSButton(title: "重命名", target: nil, action: nil)
    private let deleteButton = NSButton(title: "删除", target: nil, action: nil)
    private let closeButton = NSButton(title: "关闭", target: nil, action: nil)

    private var backgrounds: [GeneratedBackground] = []

    init(service: BackgroundService, cardService: ShareCardService, onChange: @escaping () -> Void) {
        self.service = service
        self.cardService = cardService
        self.onChange = onChange
        super.init(nibName: nil, bundle: nil)
        // 与生成面板同理：窗口尺寸要跟视图布局一致，否则底部按钮会被裁掉。
        preferredContentSize = NSSize(width: 620, height: 460)
    }

    @available(*, unavailable)
    required init?(coder: NSCoder) {
        fatalError("init(coder:) is not supported")
    }

    override func loadView() {
        let root = NSView(frame: NSRect(x: 0, y: 0, width: 620, height: 460))

        let column = NSTableColumn(identifier: NSUserInterfaceItemIdentifier("background"))
        column.title = "背景"
        column.width = 560
        tableView.addTableColumn(column)
        tableView.headerView = nil
        tableView.rowHeight = 68
        tableView.dataSource = self
        tableView.delegate = self
        tableView.allowsMultipleSelection = false
        tableView.usesAlternatingRowBackgroundColors = true
        tableView.doubleAction = #selector(revealSelected)
        tableView.target = self
        tableView.setAccessibilityLabel("自定义背景列表")

        scrollView.documentView = tableView
        scrollView.hasVerticalScroller = true
        scrollView.borderType = .bezelBorder
        scrollView.translatesAutoresizingMaskIntoConstraints = false

        emptyLabel.textColor = .secondaryLabelColor
        emptyLabel.alignment = .center

        statusLabel.font = .systemFont(ofSize: 11)
        statusLabel.textColor = .secondaryLabelColor

        for (button, action) in [
            (revealButton, #selector(revealSelected)),
            (renameButton, #selector(renameSelected)),
            (deleteButton, #selector(deleteSelected)),
        ] {
            button.target = self
            button.action = action
            button.isEnabled = false
        }
        revealButton.setAccessibilityLabel("在 Finder 中显示")
        renameButton.setAccessibilityLabel("重命名")
        deleteButton.setAccessibilityLabel("删除")

        closeButton.target = self
        closeButton.action = #selector(close)
        closeButton.keyEquivalent = "\r"
        closeButton.setAccessibilityLabel("关闭")

        let buttons = NSStackView(views: [
            revealButton, renameButton, deleteButton, NSView(), closeButton,
        ])
        buttons.orientation = .horizontal
        buttons.alignment = .centerY
        buttons.spacing = 8

        let stack = NSStackView(views: [scrollView, emptyLabel, statusLabel, buttons])
        stack.orientation = .vertical
        stack.alignment = .leading
        stack.spacing = 10
        stack.translatesAutoresizingMaskIntoConstraints = false
        root.addSubview(stack)

        NSLayoutConstraint.activate([
            stack.leadingAnchor.constraint(equalTo: root.leadingAnchor, constant: 18),
            stack.trailingAnchor.constraint(equalTo: root.trailingAnchor, constant: -18),
            stack.topAnchor.constraint(equalTo: root.topAnchor, constant: 18),
            stack.bottomAnchor.constraint(equalTo: root.bottomAnchor, constant: -18),
            scrollView.widthAnchor.constraint(equalTo: stack.widthAnchor),
            emptyLabel.widthAnchor.constraint(equalTo: stack.widthAnchor),
            statusLabel.widthAnchor.constraint(equalTo: stack.widthAnchor),
            buttons.widthAnchor.constraint(equalTo: stack.widthAnchor),
        ])

        view = root
    }

    override func viewDidAppear() {
        super.viewDidAppear()
        view.window?.title = "我的背景"
        reload()
    }

    private func reload() {
        statusLabel.stringValue = "正在读取背景库…"
        Task { @MainActor in
            do {
                backgrounds = try await service.list()
                tableView.reloadData()
                emptyLabel.isHidden = !backgrounds.isEmpty
                statusLabel.stringValue = backgrounds.isEmpty
                    ? "在分享卡片编辑器里点「生成背景…」创建第一张。"
                    : "共 \(backgrounds.count) 条。目录：\(cardService.customBackgroundsDirectory().path)"
                updateButtons()
            } catch {
                backgrounds = []
                tableView.reloadData()
                emptyLabel.isHidden = false
                statusLabel.stringValue = error.localizedDescription
                updateButtons()
            }
        }
    }

    private var selectedBackground: GeneratedBackground? {
        let row = tableView.selectedRow
        guard backgrounds.indices.contains(row) else { return nil }
        return backgrounds[row]
    }

    private func updateButtons() {
        let hasSelection = selectedBackground != nil
        revealButton.isEnabled = hasSelection
        renameButton.isEnabled = hasSelection
        deleteButton.isEnabled = hasSelection
    }

    func numberOfRows(in tableView: NSTableView) -> Int {
        backgrounds.count
    }

    func tableView(_ tableView: NSTableView, viewFor tableColumn: NSTableColumn?, row: Int) -> NSView? {
        guard backgrounds.indices.contains(row) else { return nil }
        let background = backgrounds[row]

        let thumbnail = NSImageView()
        thumbnail.imageScaling = .scaleProportionallyUpOrDown
        thumbnail.image = cardService.customBackgroundImage(id: background.id)
        thumbnail.translatesAutoresizingMaskIntoConstraints = false
        NSLayoutConstraint.activate([
            thumbnail.widthAnchor.constraint(equalToConstant: 36),
            thumbnail.heightAnchor.constraint(equalToConstant: 48),
        ])

        let title = NSTextField(labelWithString: background.title)
        title.font = .systemFont(ofSize: 13, weight: .medium)
        title.lineBreakMode = .byTruncatingTail

        var detail = "\(background.subtitle) · 对比度 \(String(format: "%.1f", background.minContrast))"
        if background.isHeavyScrim {
            detail += String(format: " · 蒙层 %.2f 偏重", background.scrim)
        }
        let subtitle = NSTextField(labelWithString: detail)
        subtitle.font = .systemFont(ofSize: 11)
        subtitle.textColor = .secondaryLabelColor
        subtitle.lineBreakMode = .byTruncatingTail

        let text = NSStackView(views: [title, subtitle])
        text.orientation = .vertical
        text.alignment = .leading
        text.spacing = 2

        let rowStack = NSStackView(views: [thumbnail, text])
        rowStack.orientation = .horizontal
        rowStack.alignment = .centerY
        rowStack.spacing = 10
        return rowStack
    }

    func tableViewSelectionDidChange(_ notification: Notification) {
        updateButtons()
    }

    @objc private func revealSelected() {
        guard let background = selectedBackground else { return }
        NSWorkspace.shared.activateFileViewerSelecting([background.imageURL])
    }

    @objc private func renameSelected() {
        guard let background = selectedBackground, let window = view.window else { return }
        let field = NSTextField(string: background.title)
        field.frame = NSRect(x: 0, y: 0, width: 260, height: 24)

        let alert = NSAlert()
        alert.messageText = "重命名背景"
        alert.informativeText = "只改展示名，图片与提示词不变。"
        alert.accessoryView = field
        alert.addButton(withTitle: "保存")
        alert.addButton(withTitle: "取消")
        alert.beginSheetModal(for: window) { [weak self] response in
            guard let self, response == .alertFirstButtonReturn else { return }
            let title = field.stringValue.trimmingCharacters(in: .whitespacesAndNewlines)
            guard !title.isEmpty else { return }
            Task { @MainActor in
                do {
                    _ = try await self.service.rename(id: background.id, title: title)
                    self.reload()
                    self.onChange()
                } catch {
                    self.present(error: error)
                }
            }
        }
    }

    @objc private func deleteSelected() {
        guard let background = selectedBackground, let window = view.window else { return }
        let alert = NSAlert()
        alert.messageText = "删除「\(background.title)」？"
        alert.informativeText = "会同时删除索引与 PNG。已经用它导出过的卡片不受影响。"
        alert.alertStyle = .warning
        alert.addButton(withTitle: "删除")
        alert.addButton(withTitle: "取消")
        alert.beginSheetModal(for: window) { [weak self] response in
            guard let self, response == .alertFirstButtonReturn else { return }
            Task { @MainActor in
                do {
                    try await self.service.delete(id: background.id)
                    self.reload()
                    self.onChange()
                } catch {
                    self.present(error: error)
                }
            }
        }
    }

    @objc private func close() {
        closeSheet()
    }

    private func closeSheet() {
        if let presentingViewController {
            presentingViewController.dismiss(self)
        } else {
            view.window?.close()
        }
    }

    override func cancelOperation(_ sender: Any?) {
        close()
    }

    private func present(error: Error) {
        let alert = NSAlert()
        alert.messageText = error.localizedDescription
        alert.alertStyle = .warning
        if let window = view.window {
            alert.beginSheetModal(for: window)
        } else {
            alert.runModal()
        }
    }
}
