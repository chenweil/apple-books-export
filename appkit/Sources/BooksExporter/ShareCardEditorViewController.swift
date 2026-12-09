import AppKit

/// 内容从上往下排的 NSStackView。
///
/// 用于滚动视图的 document：默认的 NSStackView 在非翻转坐标系里从下往上长，滚动视图
/// 一打开显示的是最后一行，用户得往上拖才知道上面还有内容。
final class FlippedStackView: NSStackView {
    override var isFlipped: Bool { true }
}

final class ShareCardEditorViewController: NSViewController, NSTextViewDelegate {
    private static let alternativePreviewSize = NSSize(width: 72, height: 96)
    private static let previewSize = NSSize(width: 360, height: 480)
    private static let thumbnailSize = NSSize(width: 72, height: 96)
    private static let themeThumbnailSize = NSSize(width: 64, height: 86)
    private static let minimumContentSize = NSSize(width: 940, height: 720)
    private static let maximumContentSize = NSSize(width: 1280, height: 960)
    private static let textChangeDebounceInterval: TimeInterval = 0.2

    private let book: Book
    private let annotation: Annotation
    private let service = ShareCardService()
    private var card: ShareCard
    private var alternativeCards: [ShareCard] = []
    private var renderedPageResults: [ShareCardRenderedPage] = []
    private var selectedPageIndex = 0
    private var textChangeTimer: Timer?

    private let previewImageView = NSImageView()
    private let pageLabel = NSTextField(labelWithString: "")
    private let thumbnailScrollView = NSScrollView()
    private let thumbnailStack = NSStackView()
    private let textView = NSTextView()
    private let textScrollView = NSScrollView()
    private let noteCheckbox = NSButton(checkboxWithTitle: "添加笔记", target: nil, action: nil)
    private let themeScrollView = NSScrollView()
    // NSStackView 默认不是 flipped：document 从下往上长，滚动视图一打开看到的是最后一行。
    // 主题有 12 个、按固定顺序轮换，用户需要从第一行看起，所以这两块网格都翻转。
    private let themeGridStack = FlippedStackView()
    private let customGridStack = FlippedStackView()
    private let saveThemeButton = NSButton(title: "存为主题…", target: nil, action: nil)
    private var savedThemes: [SavedShareCardTheme] = []
    private var savedThemeButtons: [NSButton] = []
    private let backgroundSectionControl = NSSegmentedControl(
        labels: ["主题", "我的背景"],
        trackingMode: .selectOne,
        target: nil,
        action: nil
    )
    private var themeButtons: [NSButton] = []
    private var documentWidthConstraint: NSLayoutConstraint?
    private let fontPopup = NSPopUpButton(frame: .zero, pullsDown: false)
    private let sizeModePopup = NSPopUpButton(frame: .zero, pullsDown: false)
    private let fontSizePopup = NSPopUpButton(frame: .zero, pullsDown: false)
    private let horizontalAlignmentControl = NSSegmentedControl()
    private let textColorPopup = NSPopUpButton(frame: .zero, pullsDown: false)
    private let textColorWell = NSColorWell(frame: .zero)
    private let attributionColorPopup = NSPopUpButton(frame: .zero, pullsDown: false)
    private let attributionColorWell = NSColorWell(frame: .zero)
    private let textColorStatusLabel = NSTextField(labelWithString: "")
    /// 当前生效的文字色档位；换背景时回到 `automatic`。
    private var selectedTextColorMode: ShareCardTextColorMode = .automatic
    /// 归属行档位；nil 表示跟随正文（默认，与旧行为一致）。
    private var selectedAttributionColorMode: ShareCardTextColorMode?
    private let verticalAlignmentControl = NSSegmentedControl()
    private let changeButton = NSButton(title: "换一换", target: nil, action: nil)
    private let alternativeStack = NSStackView()
    private let folderCheckbox = NSButton(checkboxWithTitle: "保存后打开文件夹", target: nil, action: nil)
    private let copyButton = NSButton(title: "复制图片", target: nil, action: nil)
    private let copyMenuButton = NSPopUpButton(frame: .zero, pullsDown: false)
    private let saveButton = NSButton(title: "保存 PNG", target: nil, action: nil)
    private let airDropButton = NSButton(title: "AirDrop", target: nil, action: nil)
    private let closeButton = NSButton(title: "完成", target: nil, action: nil)
    private let statusLabel = NSTextField(labelWithString: "")
    private let copyHandler: ([NSImage]) -> Bool

    /// 自定义背景：生成与管理都走 CLI，密钥从钥匙串注入。
    ///
    /// 可注入：UI 回归探针用桩替代真实 CLI，否则每开一次编辑器就起一个子进程，
    /// 会把定时器驱动的断言拖成偶发失败。
    private let backgroundService: BackgroundService
    private var customBackgrounds: [GeneratedBackground] = []
    private var customBackgroundButtons: [NSButton] = []
    private let generateBackgroundButton = NSButton(title: "生成背景…", target: nil, action: nil)
    private let manageBackgroundButton = NSButton(title: "管理…", target: nil, action: nil)

    init(
        book: Book,
        annotation: Annotation,
        backgroundService: BackgroundService? = nil,
        copyHandler: @escaping ([NSImage]) -> Bool = { images in
            let pasteboard = NSPasteboard.general
            pasteboard.clearContents()
            return pasteboard.writeObjects(images)
        }
    ) {
        self.book = book
        self.annotation = annotation
        self.backgroundService = backgroundService
            ?? BackgroundService(client: RustCLIClient.makeForCurrentApp())
        self.card = ShareCardService().makeCard(for: book, annotation: annotation)
        self.copyHandler = copyHandler
        super.init(nibName: nil, bundle: nil)
        preferredContentSize = NSSize(width: 980, height: 720)
    }

    required init?(coder: NSCoder) {
        fatalError("不支持从 Interface Builder 加载")
    }

    deinit {
        textChangeTimer?.invalidate()
    }

    override func viewDidAppear() {
        super.viewDidAppear()
        guard let window = view.window else { return }
        window.contentMinSize = Self.minimumContentSize
        window.contentMaxSize = Self.maximumContentSize
    }

    override func loadView() {
        view = makeView()
        textView.string = card.primaryText
        noteCheckbox.isHidden = annotation.contentText?.isEmpty ?? true
        noteCheckbox.isEnabled = !(annotation.noteText?.isEmpty ?? true)
        noteCheckbox.state = .off
        folderCheckbox.state = ShareCardPreferences.openExportFolder ? .on : .off
        reloadThemeGrid()
        syncTypographyControls()
        updatePreview()
        refreshCustomBackgrounds()
    }

    private func makeView() -> NSView {
        let root = NSView()
        root.translatesAutoresizingMaskIntoConstraints = false

        previewImageView.translatesAutoresizingMaskIntoConstraints = false
        previewImageView.imageScaling = .scaleProportionallyUpOrDown
        previewImageView.imageAlignment = .alignCenter
        previewImageView.wantsLayer = true
        previewImageView.layer?.backgroundColor = NSColor.controlBackgroundColor.cgColor
        previewImageView.setAccessibilityLabel("分享卡片预览")
        previewImageView.identifier = NSUserInterfaceItemIdentifier("share-card-preview")

        pageLabel.alignment = .center
        pageLabel.textColor = .secondaryLabelColor
        pageLabel.setAccessibilityLabel("当前卡片页码")
        pageLabel.identifier = NSUserInterfaceItemIdentifier("share-card-page-label")

        thumbnailScrollView.translatesAutoresizingMaskIntoConstraints = false
        thumbnailScrollView.documentView = thumbnailStack
        thumbnailScrollView.hasHorizontalScroller = true
        thumbnailScrollView.hasVerticalScroller = false
        thumbnailScrollView.borderType = .bezelBorder
        thumbnailScrollView.drawsBackground = true
        thumbnailStack.orientation = .horizontal
        thumbnailStack.alignment = .centerY
        thumbnailStack.spacing = 8
        thumbnailStack.translatesAutoresizingMaskIntoConstraints = false

        textView.isRichText = false
        textView.isEditable = true
        textView.isSelectable = true
        textView.font = .systemFont(ofSize: 15)
        textView.textContainerInset = NSSize(width: 8, height: 8)
        textView.delegate = self
        textView.minSize = NSSize(width: 0, height: 0)
        textView.maxSize = NSSize(width: CGFloat.greatestFiniteMagnitude, height: CGFloat.greatestFiniteMagnitude)
        textView.isVerticallyResizable = true
        textView.isHorizontallyResizable = false
        textView.autoresizingMask = [.width]
        textView.textContainer?.containerSize = NSSize(
            width: CGFloat.greatestFiniteMagnitude,
            height: CGFloat.greatestFiniteMagnitude
        )
        textView.textContainer?.widthTracksTextView = true

        textScrollView.translatesAutoresizingMaskIntoConstraints = false
        textScrollView.documentView = textView
        textScrollView.hasVerticalScroller = true
        textScrollView.hasHorizontalScroller = false
        textScrollView.autohidesScrollers = true
        textScrollView.borderType = .bezelBorder

        noteCheckbox.target = self
        noteCheckbox.action = #selector(noteChanged)

        themeScrollView.translatesAutoresizingMaskIntoConstraints = false
        themeScrollView.hasVerticalScroller = true
        themeScrollView.hasHorizontalScroller = false
        themeScrollView.autohidesScrollers = true
        themeScrollView.borderType = .bezelBorder
        themeScrollView.drawsBackground = true
        themeScrollView.documentView = themeGridStack
        themeScrollView.identifier = NSUserInterfaceItemIdentifier("share-card-background-scroll")
        themeGridStack.orientation = .vertical
        themeGridStack.alignment = .leading
        themeGridStack.spacing = 8
        themeGridStack.translatesAutoresizingMaskIntoConstraints = false

        fontPopup.addItems(withTitles: ShareCardFont.allCases.map { $0.displayName })
        fontPopup.selectItem(at: ShareCardFont.allCases.firstIndex(of: card.font) ?? 0)
        fontPopup.target = self
        fontPopup.action = #selector(fontChanged)
        fontPopup.identifier = NSUserInterfaceItemIdentifier("share-card-font")

        sizeModePopup.addItems(withTitles: ShareCardFontSizeMode.allCases.map { $0.displayName })
        sizeModePopup.target = self
        sizeModePopup.action = #selector(sizeModeChanged)
        sizeModePopup.identifier = NSUserInterfaceItemIdentifier("share-card-size-mode")

        fontSizePopup.addItems(withTitles: [42, 48, 56, 64, 72].map(String.init))
        fontSizePopup.target = self
        fontSizePopup.action = #selector(fontSizeChanged)
        fontSizePopup.identifier = NSUserInterfaceItemIdentifier("share-card-font-size")

        horizontalAlignmentControl.segmentCount = ShareCardHorizontalAlignment.allCases.count
        ShareCardHorizontalAlignment.allCases.enumerated().forEach { index, alignment in
            horizontalAlignmentControl.setLabel(alignment.displayName, forSegment: index)
        }
        horizontalAlignmentControl.trackingMode = .selectOne
        horizontalAlignmentControl.target = self
        horizontalAlignmentControl.action = #selector(horizontalAlignmentChanged)
        horizontalAlignmentControl.identifier = NSUserInterfaceItemIdentifier("share-card-horizontal-alignment")
        horizontalAlignmentControl.setAccessibilityLabel("正文水平对齐")

        verticalAlignmentControl.segmentCount = ShareCardVerticalAlignment.allCases.count
        ShareCardVerticalAlignment.allCases.enumerated().forEach { index, alignment in
            verticalAlignmentControl.setLabel(alignment.displayName, forSegment: index)
        }
        verticalAlignmentControl.trackingMode = .selectOne
        verticalAlignmentControl.target = self
        verticalAlignmentControl.action = #selector(verticalAlignmentChanged)
        verticalAlignmentControl.identifier = NSUserInterfaceItemIdentifier("share-card-vertical-alignment")
        verticalAlignmentControl.setAccessibilityLabel("正文垂直对齐")

        changeButton.image = NSImage(
            systemSymbolName: "arrow.triangle.2.circlepath",
            accessibilityDescription: "换一换"
        )
        changeButton.imagePosition = .imageLeading
        changeButton.target = self
        changeButton.action = #selector(changeItUp)

        alternativeStack.orientation = .horizontal
        alternativeStack.alignment = .centerY
        alternativeStack.distribution = .equalSpacing
        alternativeStack.spacing = 8
        alternativeStack.isHidden = true

        folderCheckbox.target = self
        folderCheckbox.action = #selector(folderPreferenceChanged)

        copyButton.image = NSImage(
            systemSymbolName: "doc.on.doc",
            accessibilityDescription: "复制图片"
        )
        copyButton.imagePosition = .imageLeading
        copyButton.target = self
        copyButton.action = #selector(copyRequested)
        copyButton.isEnabled = false

        copyMenuButton.addItem(withTitle: "复制全部页面")
        copyMenuButton.target = self
        copyMenuButton.action = #selector(copyAllRequested)
        copyMenuButton.identifier = NSUserInterfaceItemIdentifier("share-card-copy-menu")
        copyMenuButton.toolTip = "复制全部页面"
        copyMenuButton.isEnabled = false

        saveButton.image = NSImage(
            systemSymbolName: "square.and.arrow.down",
            accessibilityDescription: "保存 PNG"
        )
        saveButton.imagePosition = .imageLeading
        saveButton.keyEquivalent = "\r"
        saveButton.target = self
        saveButton.action = #selector(saveRequested)
        saveButton.isEnabled = false

        airDropButton.image = NSImage(
            systemSymbolName: "square.and.arrow.up",
            accessibilityDescription: "AirDrop"
        )
        airDropButton.imagePosition = .imageLeading
        airDropButton.target = self
        airDropButton.action = #selector(airDropRequested)
        airDropButton.isEnabled = false
        airDropButton.toolTip = "通过 AirDrop 发送当前页"

        closeButton.target = self
        closeButton.action = #selector(closeRequested)

        statusLabel.textColor = .secondaryLabelColor
        statusLabel.lineBreakMode = .byTruncatingTail

        let themeLabel = NSTextField(labelWithString: "背景")
        // 主题与「我的背景」共用同一块有界面板：分段控件切换 documentView，
        // 面板高度不变，窗口尺寸也就不随背景数量变化。
        backgroundSectionControl.selectedSegment = 0
        backgroundSectionControl.target = self
        backgroundSectionControl.action = #selector(backgroundSectionChanged)
        backgroundSectionControl.setAccessibilityLabel("背景来源")
        backgroundSectionControl.identifier = NSUserInterfaceItemIdentifier("share-card-background-section")
        customGridStack.orientation = .vertical
        customGridStack.alignment = .leading
        customGridStack.spacing = 8

        // 生成与管理按钮**放在滚动区外**。NSScrollView 的 document 不翻转，默认显示的是
        // 底部；把它们放进 document 会被顶到看不见的上方，用户必须往上拖才能发现。
        generateBackgroundButton.target = self
        generateBackgroundButton.action = #selector(openBackgroundGenerator)
        generateBackgroundButton.setAccessibilityLabel("生成背景")
        generateBackgroundButton.identifier = NSUserInterfaceItemIdentifier("share-card-generate-background")
        manageBackgroundButton.target = self
        manageBackgroundButton.action = #selector(openBackgroundManager)
        manageBackgroundButton.setAccessibilityLabel("管理背景")
        manageBackgroundButton.identifier = NSUserInterfaceItemIdentifier("share-card-manage-background")

        saveThemeButton.target = self
        saveThemeButton.action = #selector(saveCurrentTheme)
        saveThemeButton.setAccessibilityLabel("把当前配色存为主题")
        saveThemeButton.identifier = NSUserInterfaceItemIdentifier("share-card-save-theme")
        saveThemeButton.toolTip = "把当前的背景、文字色与蒙层存成一套可复用的主题"

        let headerRow = NSStackView(views: [
            backgroundSectionControl, NSView(),
            saveThemeButton, generateBackgroundButton, manageBackgroundButton,
        ])
        headerRow.orientation = .horizontal
        headerRow.alignment = .centerY
        headerRow.spacing = 8

        let themeColumn = NSStackView(views: [headerRow, themeScrollView])
        themeColumn.orientation = .vertical
        themeColumn.alignment = .leading
        themeColumn.spacing = 6
        let themeRow = NSStackView(views: [themeLabel, themeColumn])
        themeRow.orientation = .horizontal
        themeRow.alignment = .centerY
        themeRow.spacing = 8
        themeLabel.widthAnchor.constraint(equalToConstant: 40).isActive = true

        let fontLabel = NSTextField(labelWithString: "字体")
        let fontRow = NSStackView(views: [fontLabel, fontPopup])
        fontRow.orientation = .horizontal
        fontRow.alignment = .centerY
        fontRow.spacing = 8

        let sizeModeLabel = NSTextField(labelWithString: "字号")
        let sizeRow = NSStackView(views: [sizeModeLabel, sizeModePopup, fontSizePopup])
        sizeRow.orientation = .horizontal
        sizeRow.alignment = .centerY
        sizeRow.spacing = 8

        let horizontalLabel = NSTextField(labelWithString: "水平")
        let horizontalRow = NSStackView(views: [horizontalLabel, horizontalAlignmentControl])
        horizontalRow.orientation = .horizontal
        horizontalRow.alignment = .centerY
        horizontalRow.spacing = 8

        textColorPopup.addItems(withTitles: ["自动", "深色", "浅色", "自定义…"])
        textColorPopup.target = self
        textColorPopup.action = #selector(textColorModeChanged)
        textColorPopup.identifier = NSUserInterfaceItemIdentifier("share-card-text-color")
        textColorPopup.setAccessibilityLabel("文字色")
        textColorWell.target = self
        textColorWell.action = #selector(textColorWellChanged)
        textColorWell.identifier = NSUserInterfaceItemIdentifier("share-card-text-color-well")
        textColorWell.setAccessibilityLabel("自定义文字色")
        textColorWell.isHidden = true
        textColorWell.widthAnchor.constraint(equalToConstant: 44).isActive = true

        textColorStatusLabel.font = .systemFont(ofSize: 11)
        textColorStatusLabel.textColor = .secondaryLabelColor
        textColorStatusLabel.lineBreakMode = .byTruncatingTail
        textColorStatusLabel.identifier = NSUserInterfaceItemIdentifier("share-card-text-color-status")

        attributionColorPopup.addItems(withTitles: [
            "跟随正文", "自动", "深色", "浅色", "自定义…",
        ])
        attributionColorPopup.target = self
        attributionColorPopup.action = #selector(attributionColorModeChanged)
        attributionColorPopup.identifier = NSUserInterfaceItemIdentifier("share-card-attribution-color")
        attributionColorPopup.setAccessibilityLabel("归属行颜色")
        attributionColorWell.target = self
        attributionColorWell.action = #selector(attributionColorWellChanged)
        attributionColorWell.identifier = NSUserInterfaceItemIdentifier("share-card-attribution-color-well")
        attributionColorWell.setAccessibilityLabel("自定义归属行颜色")
        attributionColorWell.isHidden = true
        attributionColorWell.widthAnchor.constraint(equalToConstant: 44).isActive = true

        let textColorLabel = NSTextField(labelWithString: "文字色")
        let textColorRow = NSStackView(views: [
            textColorLabel, textColorPopup, textColorWell, textColorStatusLabel,
        ])
        textColorRow.orientation = .horizontal
        textColorRow.alignment = .centerY
        textColorRow.spacing = 8
        textColorLabel.widthAnchor.constraint(equalToConstant: 40).isActive = true

        let attributionLabel = NSTextField(labelWithString: "归属色")
        let attributionColorRow = NSStackView(views: [
            attributionLabel, attributionColorPopup, attributionColorWell,
        ])
        attributionColorRow.orientation = .horizontal
        attributionColorRow.alignment = .centerY
        attributionColorRow.spacing = 8
        attributionLabel.widthAnchor.constraint(equalToConstant: 40).isActive = true

        let verticalLabel = NSTextField(labelWithString: "垂直")
        let verticalRow = NSStackView(views: [verticalLabel, verticalAlignmentControl])
        verticalRow.orientation = .horizontal
        verticalRow.alignment = .centerY
        verticalRow.spacing = 8

        let controlsTitle = NSTextField(labelWithString: "卡片文字")
        controlsTitle.font = .systemFont(ofSize: 17, weight: .semibold)

        let actionRow = NSStackView(views: [copyButton, copyMenuButton, saveButton, airDropButton, closeButton])
        actionRow.orientation = .horizontal
        actionRow.alignment = .centerY
        actionRow.spacing = 8

        let controls = NSStackView(
            views: [controlsTitle, textScrollView, noteCheckbox, themeRow, fontRow, changeButton,
                    sizeRow, horizontalRow, verticalRow, textColorRow, attributionColorRow,
                    alternativeStack, folderCheckbox,
                    statusLabel, actionRow]
        )
        controls.orientation = .vertical
        controls.alignment = .leading
        controls.spacing = 8
        controls.translatesAutoresizingMaskIntoConstraints = false

        let previewColumn = NSStackView(views: [previewImageView, pageLabel, thumbnailScrollView])
        previewColumn.orientation = .vertical
        previewColumn.alignment = .centerX
        previewColumn.spacing = 8
        previewColumn.translatesAutoresizingMaskIntoConstraints = false

        let content = NSStackView(views: [previewColumn, controls])
        content.orientation = .horizontal
        content.alignment = .top
        content.spacing = 24
        content.translatesAutoresizingMaskIntoConstraints = false

        root.addSubview(content)
        NSLayoutConstraint.activate([
            content.leadingAnchor.constraint(equalTo: root.leadingAnchor, constant: 24),
            content.trailingAnchor.constraint(equalTo: root.trailingAnchor, constant: -24),
            content.topAnchor.constraint(equalTo: root.topAnchor, constant: 24),
            content.bottomAnchor.constraint(equalTo: root.bottomAnchor, constant: -24),

            previewColumn.widthAnchor.constraint(equalToConstant: Self.previewSize.width),
            previewImageView.widthAnchor.constraint(equalToConstant: Self.previewSize.width),
            previewImageView.heightAnchor.constraint(equalTo: previewImageView.widthAnchor, multiplier: 4.0 / 3.0),
            previewImageView.heightAnchor.constraint(equalToConstant: Self.previewSize.height),
            pageLabel.widthAnchor.constraint(equalToConstant: Self.previewSize.width),
            thumbnailScrollView.widthAnchor.constraint(equalToConstant: Self.previewSize.width),
            thumbnailScrollView.heightAnchor.constraint(equalToConstant: 112),
            thumbnailStack.heightAnchor.constraint(equalToConstant: 104),

            controls.widthAnchor.constraint(greaterThanOrEqualToConstant: 400),
            textScrollView.heightAnchor.constraint(equalToConstant: 112),
            textScrollView.widthAnchor.constraint(equalTo: controls.widthAnchor),
            themeRow.widthAnchor.constraint(equalTo: controls.widthAnchor),
            themeScrollView.widthAnchor.constraint(equalTo: controls.widthAnchor, constant: -48),
            themeScrollView.heightAnchor.constraint(equalToConstant: 126),
            themeColumn.widthAnchor.constraint(equalTo: themeRow.widthAnchor, constant: -48),
            headerRow.widthAnchor.constraint(equalTo: themeColumn.widthAnchor),
            fontRow.widthAnchor.constraint(equalTo: controls.widthAnchor),
            sizeRow.widthAnchor.constraint(equalTo: controls.widthAnchor),
            horizontalRow.widthAnchor.constraint(equalTo: controls.widthAnchor),
            verticalRow.widthAnchor.constraint(equalTo: controls.widthAnchor),
            textColorRow.widthAnchor.constraint(equalTo: controls.widthAnchor),
            attributionColorRow.widthAnchor.constraint(equalTo: controls.widthAnchor),
            alternativeStack.widthAnchor.constraint(equalTo: controls.widthAnchor),
            alternativeStack.heightAnchor.constraint(equalToConstant: 104),
            statusLabel.widthAnchor.constraint(equalTo: controls.widthAnchor),
            actionRow.widthAnchor.constraint(equalTo: controls.widthAnchor)
        ])

        return root
    }

    @objc private func noteChanged() {
        updateCardFromEditor(debouncePreview: false)
    }

    @objc private func themeSelected(_ sender: NSButton) {
        guard ShareCardTheme.allCases.indices.contains(sender.tag) else { return }
        cancelPendingPreviewUpdate()
        let theme = ShareCardTheme.allCases[sender.tag]
        clearAlternatives()
        card = service.makeCard(
            for: book,
            annotation: annotation,
            includeNote: noteCheckbox.state == .on,
            textOverride: textView.string,
            theme: theme,
            typography: card.typography
        )
        resetTextColorToAutomatic()
        applySelectedTextColor()
        syncThemeSelection()
        invalidateExport()
        updatePreview()
    }

    @objc private func changeItUp() {
        clearAlternatives()
        alternativeCards = service.alternativeCards(for: card)

        for (index, alternative) in alternativeCards.enumerated() {
            do {
                let previewContainer = NSView()
                previewContainer.translatesAutoresizingMaskIntoConstraints = false
                previewContainer.setContentHuggingPriority(.required, for: .horizontal)
                previewContainer.setContentHuggingPriority(.required, for: .vertical)
                previewContainer.setContentCompressionResistancePriority(.required, for: .horizontal)
                previewContainer.setContentCompressionResistancePriority(.required, for: .vertical)

                let button = NSButton(image: try service.previewImage(for: alternative), target: self, action: #selector(alternativeSelected(_:)))
                button.tag = index
                button.imageScaling = .scaleProportionallyUpOrDown
                button.bezelStyle = .regularSquare
                button.toolTip = "选择候选卡片 \(index + 1)"
                button.setAccessibilityLabel("候选卡片 \(index + 1)")
                button.translatesAutoresizingMaskIntoConstraints = false
                previewContainer.addSubview(button)
                NSLayoutConstraint.activate([
                    previewContainer.widthAnchor.constraint(equalToConstant: Self.alternativePreviewSize.width),
                    previewContainer.heightAnchor.constraint(equalToConstant: Self.alternativePreviewSize.height),
                    button.leadingAnchor.constraint(equalTo: previewContainer.leadingAnchor),
                    button.trailingAnchor.constraint(equalTo: previewContainer.trailingAnchor),
                    button.topAnchor.constraint(equalTo: previewContainer.topAnchor),
                    button.bottomAnchor.constraint(equalTo: previewContainer.bottomAnchor)
                ])
                alternativeStack.addArrangedSubview(previewContainer)
            } catch {
                statusLabel.stringValue = "无法生成候选卡片"
                return
            }
        }
        alternativeStack.isHidden = alternativeCards.isEmpty
    }

    @objc private func fontChanged() {
        guard ShareCardFont.allCases.indices.contains(fontPopup.indexOfSelectedItem) else { return }
        let font = ShareCardFont.allCases[fontPopup.indexOfSelectedItem]
        clearAlternatives()
        updateTypography(updatedTypography(font: font))
    }

    @objc private func sizeModeChanged() {
        guard ShareCardFontSizeMode.allCases.indices.contains(sizeModePopup.indexOfSelectedItem) else { return }
        clearAlternatives()
        updateTypography(updatedTypography(
            sizeMode: ShareCardFontSizeMode.allCases[sizeModePopup.indexOfSelectedItem]
        ))
    }

    @objc private func fontSizeChanged() {
        guard let fontSize = Double(fontSizePopup.titleOfSelectedItem ?? "") else { return }
        clearAlternatives()
        updateTypography(updatedTypography(fontSize: CGFloat(fontSize)))
    }

    @objc private func horizontalAlignmentChanged() {
        guard ShareCardHorizontalAlignment.allCases.indices.contains(horizontalAlignmentControl.selectedSegment) else {
            return
        }
        clearAlternatives()
        updateTypography(updatedTypography(
            horizontalAlignment: ShareCardHorizontalAlignment.allCases[horizontalAlignmentControl.selectedSegment]
        ))
    }

    @objc private func verticalAlignmentChanged() {
        guard ShareCardVerticalAlignment.allCases.indices.contains(verticalAlignmentControl.selectedSegment) else {
            return
        }
        clearAlternatives()
        updateTypography(updatedTypography(
            verticalAlignment: ShareCardVerticalAlignment.allCases[verticalAlignmentControl.selectedSegment]
        ))
    }

    @objc private func alternativeSelected(_ sender: NSButton) {
        guard alternativeCards.indices.contains(sender.tag) else { return }
        cancelPendingPreviewUpdate()
        card = alternativeCards[sender.tag]
        textView.string = card.primaryText
        resetTextColorToAutomatic()
        syncThemeSelection()
        fontPopup.selectItem(at: ShareCardFont.allCases.firstIndex(of: card.font) ?? 0)
        syncTypographyControls()
        invalidateExport()
        updatePreview()
    }

    @objc private func folderPreferenceChanged() {
        UserDefaults.standard.set(
            folderCheckbox.state == .on,
            forKey: ShareCardPreferences.openExportFolderKey
        )
    }

    @objc private func saveRequested() {
        guard !card.primaryText.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty else {
            statusLabel.stringValue = "请输入卡片文字"
            return
        }
        guard !renderedPageResults.isEmpty else {
            statusLabel.stringValue = "预览正在更新"
            return
        }
        guard let window = view.window else { return }

        let panel = NSOpenPanel()
        panel.title = "选择保存目录"
        panel.prompt = "保存"
        panel.canChooseFiles = false
        panel.canChooseDirectories = true
        panel.canCreateDirectories = true
        panel.allowsMultipleSelection = false
        panel.beginSheetModal(for: window) { [weak self] response in
            guard response == .OK, let directoryURL = panel.url else { return }
            self?.saveCard(to: directoryURL)
        }
    }

    private func saveCard(to directoryURL: URL) {
        saveButton.isEnabled = false
        defer { saveButton.isEnabled = true }

        do {
            let result = try service.export(card, renderedPages: renderedPageResults, to: directoryURL)
            let count = result.files.count
            statusLabel.stringValue = count == 1 ? "已保存" : "已保存 \(count) 张卡片"
        } catch {
            statusLabel.stringValue = "保存失败：\(error.localizedDescription)"
        }
    }

    @objc private func copyRequested() {
        guard renderedPageResults.indices.contains(selectedPageIndex) else {
            statusLabel.stringValue = "复制失败"
            return
        }
        let image = renderedPageResults[selectedPageIndex].image
        guard copyHandler([image]) else {
            statusLabel.stringValue = "复制失败"
            return
        }
        statusLabel.stringValue = renderedPageResults.count == 1
            ? "已复制图片"
            : "已复制第 \(selectedPageIndex + 1) 页"
    }

    @objc private func copyAllRequested() {
        guard !renderedPageResults.isEmpty else {
            statusLabel.stringValue = "复制失败"
            return
        }
        let images = renderedPageResults.map(\.image)
        guard copyHandler(images) else {
            statusLabel.stringValue = "复制失败"
            return
        }
        statusLabel.stringValue = "已复制 \(images.count) 张图片"
    }

    @objc private func airDropRequested() {
        guard renderedPageResults.indices.contains(selectedPageIndex),
              let airDrop = NSSharingService(named: .sendViaAirDrop) else {
            statusLabel.stringValue = "AirDrop 当前不可用"
            return
        }
        do {
            let file = try service.temporaryPNGURL(
                for: card,
                renderedPage: renderedPageResults[selectedPageIndex],
                pageCount: renderedPageResults.count
            )
            guard airDrop.canPerform(withItems: [file]) else {
                statusLabel.stringValue = "AirDrop 当前不可用"
                return
            }
            airDrop.perform(withItems: [file])
        } catch {
            statusLabel.stringValue = "AirDrop 失败：\(error.localizedDescription)"
        }
    }

    @objc private func closeRequested() {
        dismiss(self)
    }

    func textDidChange(_ notification: Notification) {
        updateCardFromEditor(debouncePreview: true)
    }

    private func updateCardFromEditor(debouncePreview: Bool) {
        let template = card.template
        clearAlternatives()
        let refreshed = service.makeCard(
            for: book,
            annotation: annotation,
            includeNote: noteCheckbox.state == .on,
            textOverride: textView.string,
            theme: template.theme,
            typography: card.typography
        )
        card = ShareCard(
            bookTitle: refreshed.bookTitle,
            author: refreshed.author,
            primaryText: refreshed.primaryText,
            supplementaryNote: refreshed.supplementaryNote,
            template: template,
            typography: card.typography
        )
        invalidateExport()
        if debouncePreview {
            schedulePreviewUpdate()
        } else {
            cancelPendingPreviewUpdate()
            updatePreview()
        }
    }

    private func updatedTypography(
        font: ShareCardFont? = nil,
        sizeMode: ShareCardFontSizeMode? = nil,
        fontSize: CGFloat? = nil,
        horizontalAlignment: ShareCardHorizontalAlignment? = nil,
        verticalAlignment: ShareCardVerticalAlignment? = nil
    ) -> ShareCardTypography {
        let current = card.typography
        return ShareCardTypography(
            font: font ?? current.font,
            sizeMode: sizeMode ?? current.sizeMode,
            fontSize: fontSize ?? current.fontSize,
            horizontalAlignment: horizontalAlignment ?? current.horizontalAlignment,
            verticalAlignment: verticalAlignment ?? current.verticalAlignment
        )
    }

    private func updateTypography(_ typography: ShareCardTypography) {
        cancelPendingPreviewUpdate()
        card = ShareCard(
            bookTitle: card.bookTitle,
            author: card.author,
            primaryText: card.primaryText,
            supplementaryNote: card.supplementaryNote,
            template: card.template,
            typography: typography
        )
        syncTypographyControls()
        invalidateExport()
        updatePreview()
    }

    private func syncTypographyControls() {
        sizeModePopup.selectItem(at: ShareCardFontSizeMode.allCases.firstIndex(of: card.typography.sizeMode) ?? 0)
        let fontSizeIndex = [42, 48, 56, 64, 72].firstIndex { CGFloat($0) == card.typography.fontSize } ?? 2
        fontSizePopup.selectItem(at: fontSizeIndex)
        fontSizePopup.isEnabled = card.typography.sizeMode == .fixed
        horizontalAlignmentControl.selectedSegment =
            ShareCardHorizontalAlignment.allCases.firstIndex(of: card.typography.horizontalAlignment) ?? 0
        verticalAlignmentControl.selectedSegment =
            ShareCardVerticalAlignment.allCases.firstIndex(of: card.typography.verticalAlignment) ?? 1
    }

    private func reloadThemeGrid() {
        themeButtons = []
        themeGridStack.arrangedSubviews.forEach {
            themeGridStack.removeArrangedSubview($0)
            $0.removeFromSuperview()
        }

        let themes = ShareCardTheme.allCases
        let columns = 4
        for start in stride(from: 0, to: themes.count, by: columns) {
            let row = NSStackView()
            row.orientation = .horizontal
            row.alignment = .centerY
            row.spacing = 8
            row.translatesAutoresizingMaskIntoConstraints = false

            for index in start..<min(start + columns, themes.count) {
                let theme = themes[index]
                let button: NSButton
                if let background = service.backgroundImage(for: theme) {
                    button = NSButton(
                        image: background,
                        target: self,
                        action: #selector(themeSelected(_:))
                    )
                } else {
                    button = NSButton(title: theme.displayName, target: self, action: #selector(themeSelected(_:)))
                }
                button.tag = index
                button.setButtonType(.toggle)
                button.state = theme == card.theme ? .on : .off
                button.imageScaling = .scaleProportionallyUpOrDown
                button.bezelStyle = .regularSquare
                button.toolTip = theme.displayName
                button.setAccessibilityLabel("主题 \(theme.displayName)")
                button.identifier = NSUserInterfaceItemIdentifier("share-card-theme-\(theme.rawValue)")
                button.translatesAutoresizingMaskIntoConstraints = false
                NSLayoutConstraint.activate([
                    button.widthAnchor.constraint(equalToConstant: Self.themeThumbnailSize.width),
                    button.heightAnchor.constraint(equalToConstant: Self.themeThumbnailSize.height)
                ])

                let nameLabel = NSTextField(labelWithString: theme.displayName)
                nameLabel.alignment = .center
                nameLabel.font = .systemFont(ofSize: 11)
                nameLabel.lineBreakMode = .byTruncatingTail
                nameLabel.setAccessibilityLabel("主题名称 \(theme.displayName)")
                nameLabel.toolTip = theme.displayName

                let item = NSStackView(views: [button, nameLabel])
                item.orientation = .vertical
                item.alignment = .centerX
                item.spacing = 4
                item.translatesAutoresizingMaskIntoConstraints = false
                item.widthAnchor.constraint(equalToConstant: Self.themeThumbnailSize.width).isActive = true
                row.addArrangedSubview(item)
                themeButtons.append(button)
            }
            themeGridStack.addArrangedSubview(row)
            row.widthAnchor.constraint(equalTo: themeGridStack.widthAnchor).isActive = true
        }

        appendSavedThemeSection()
        showBackgroundSection(backgroundSectionControl.selectedSegment)
        reloadCustomBackgroundGrid()
    }

    /// 面板内容。两块网格互斥，同一时间只有一块在滚动视图里。
    private func showBackgroundSection(_ index: Int) {
        let isBackgrounds = index == 1
        // 主题段只做选择，不放操作按钮；三颗操作按钮都归「我的背景」段——
        // 那里才是挑素材、调色、存下来的地方。
        saveThemeButton.isHidden = !isBackgrounds
        generateBackgroundButton.isHidden = !isBackgrounds
        manageBackgroundButton.isHidden = !isBackgrounds
        let stack: NSStackView = isBackgrounds ? customGridStack : themeGridStack
        if themeScrollView.documentView !== stack {
            documentWidthConstraint?.isActive = false
            documentWidthConstraint = nil
        }
        stack.translatesAutoresizingMaskIntoConstraints = false
        themeScrollView.documentView = stack
        if documentWidthConstraint == nil {
            documentWidthConstraint = stack.widthAnchor.constraint(
                equalTo: themeScrollView.contentView.widthAnchor
            )
            documentWidthConstraint?.isActive = true
        }
    }

    @objc private func backgroundSectionChanged() {
        showBackgroundSection(backgroundSectionControl.selectedSegment)
        syncThemeSelection()
    }

    /// 「我的背景」网格：动作按钮 + 已生成背景的缩略图。
    private func reloadCustomBackgroundGrid() {
        customBackgroundButtons = []
        customGridStack.arrangedSubviews.forEach {
            customGridStack.removeArrangedSubview($0)
            $0.removeFromSuperview()
        }

        guard !customBackgrounds.isEmpty else {
            let hint = NSTextField(labelWithString: "还没有自定义背景。生成一张后会自动出现在这里。")
            hint.font = .systemFont(ofSize: 11)
            hint.textColor = .secondaryLabelColor
            hint.lineBreakMode = .byWordWrapping
            customGridStack.addArrangedSubview(hint)
            return
        }

        let columns = 4
        for start in stride(from: 0, to: customBackgrounds.count, by: columns) {
            let row = NSStackView()
            row.orientation = .horizontal
            row.alignment = .centerY
            row.spacing = 8

            for index in start..<min(start + columns, customBackgrounds.count) {
                let background = customBackgrounds[index]
                let button: NSButton
                if let image = service.customBackgroundImage(id: background.id) {
                    button = NSButton(
                        image: image,
                        target: self,
                        action: #selector(customBackgroundSelected(_:))
                    )
                } else {
                    button = NSButton(
                        title: background.title,
                        target: self,
                        action: #selector(customBackgroundSelected(_:))
                    )
                }
                button.tag = index
                button.setButtonType(.toggle)
                button.state = card.template.customBackgroundID == background.id ? .on : .off
                button.imageScaling = .scaleProportionallyUpOrDown
                button.bezelStyle = .regularSquare
                button.toolTip = "\(background.title) · \(background.subtitle)"
                button.setAccessibilityLabel("自定义背景 \(background.title)")
                button.identifier = NSUserInterfaceItemIdentifier("share-card-custom-\(background.id)")
                NSLayoutConstraint.activate([
                    button.widthAnchor.constraint(equalToConstant: Self.themeThumbnailSize.width),
                    button.heightAnchor.constraint(equalToConstant: Self.themeThumbnailSize.height),
                ])
                customBackgroundButtons.append(button)

                var name = background.title
                if background.isHeavyScrim {
                    name += "（蒙层偏重）"
                }
                let nameLabel = NSTextField(labelWithString: name)
                nameLabel.alignment = .center
                nameLabel.font = .systemFont(ofSize: 11)
                nameLabel.lineBreakMode = .byTruncatingTail
                nameLabel.toolTip = background.prompt

                let item = NSStackView(views: [button, nameLabel])
                item.orientation = .vertical
                item.alignment = .centerX
                item.spacing = 4
                item.widthAnchor.constraint(equalToConstant: Self.themeThumbnailSize.width).isActive = true
                row.addArrangedSubview(item)
            }
            customGridStack.addArrangedSubview(row)
        }
    }

    /// 「我的主题」区块，接在十二套内置主题下面。
    ///
    /// 它跟内置主题是同一件事（背景 + 配色），所以放在同一段里；「我的背景」那一侧只放
    /// 素材本身。
    private func appendSavedThemeSection() {
        savedThemeButtons = []

        let header = NSTextField(labelWithString: "我的主题")
        header.font = .systemFont(ofSize: 11, weight: .semibold)
        themeGridStack.addArrangedSubview(header)

        guard !savedThemes.isEmpty else {
            let hint = NSTextField(labelWithString:
                "还没有保存的主题。调好文字色后点「存为主题…」，以后一次点回这套配色。")
            hint.font = .systemFont(ofSize: 11)
            hint.textColor = .secondaryLabelColor
            hint.lineBreakMode = .byWordWrapping
            themeGridStack.addArrangedSubview(hint)
            return
        }

        let columns = 4
        for start in stride(from: 0, to: savedThemes.count, by: columns) {
            let row = NSStackView()
            row.orientation = .horizontal
            row.alignment = .centerY
            row.spacing = 8

            for index in start..<min(start + columns, savedThemes.count) {
                let saved = savedThemes[index]
                let preview = previewImage(for: saved)
                let button: NSButton
                if let preview {
                    button = NSButton(image: preview, target: self, action: #selector(savedThemeSelected(_:)))
                } else {
                    button = NSButton(title: saved.name, target: self, action: #selector(savedThemeSelected(_:)))
                }
                button.tag = index
                button.setButtonType(.toggle)
                button.state = card.template.id == "saved:\(saved.id)" ? .on : .off
                button.imageScaling = .scaleProportionallyUpOrDown
                button.bezelStyle = .regularSquare
                button.toolTip = saved.name
                button.setAccessibilityLabel("我的主题 \(saved.name)")
                button.identifier = NSUserInterfaceItemIdentifier("share-card-saved-theme-\(saved.id)")
                button.menu = savedThemeMenu(for: index)
                NSLayoutConstraint.activate([
                    button.widthAnchor.constraint(equalToConstant: Self.themeThumbnailSize.width),
                    button.heightAnchor.constraint(equalToConstant: Self.themeThumbnailSize.height),
                ])
                savedThemeButtons.append(button)

                let nameLabel = NSTextField(labelWithString: saved.name)
                nameLabel.alignment = .center
                nameLabel.font = .systemFont(ofSize: 11)
                nameLabel.lineBreakMode = .byTruncatingTail

                let item = NSStackView(views: [button, nameLabel])
                item.orientation = .vertical
                item.alignment = .centerX
                item.spacing = 4
                item.widthAnchor.constraint(equalToConstant: Self.themeThumbnailSize.width).isActive = true
                row.addArrangedSubview(item)
            }
            themeGridStack.addArrangedSubview(row)
            row.widthAnchor.constraint(equalTo: themeGridStack.widthAnchor).isActive = true
        }
    }

    /// 主题缩略图：背景图 + 一道该主题的正文色，够识别即可。
    private func previewImage(for saved: SavedShareCardTheme) -> NSImage? {
        let template = service.template(for: saved)
        let background: NSImage?
        if let customID = template.customBackgroundID {
            background = service.customBackgroundImage(id: customID)
        } else {
            background = service.backgroundImage(for: template.theme)
        }
        return background
    }

    private func savedThemeMenu(for index: Int) -> NSMenu {
        let menu = NSMenu()
        let rename = NSMenuItem(title: "重命名…", action: #selector(renameSavedTheme(_:)), keyEquivalent: "")
        rename.target = self
        rename.tag = index
        let delete = NSMenuItem(title: "删除", action: #selector(deleteSavedTheme(_:)), keyEquivalent: "")
        delete.target = self
        delete.tag = index
        menu.addItem(rename)
        menu.addItem(delete)
        return menu
    }

    @objc private func savedThemeSelected(_ sender: NSButton) {
        guard savedThemes.indices.contains(sender.tag) else { return }
        let saved = savedThemes[sender.tag]
        cancelPendingPreviewUpdate()
        clearAlternatives()
        card = ShareCard(
            bookTitle: card.bookTitle,
            author: card.author,
            primaryText: card.primaryText,
            supplementaryNote: card.supplementaryNote,
            template: service.template(for: saved),
            // 我的主题是整套版式快照：字体、字号、对齐都跟着回来。旧文件没有排版就用当前的。
            typography: saved.typography ?? card.typography
        )
        fontPopup.selectItem(at: ShareCardFont.allCases.firstIndex(of: card.font) ?? 0)
        syncTypographyControls()
        // 已保存的主题把颜色钉死了；界面照实显示为「自定义」，不用假装是自动测出来的。
        selectedTextColorMode = .custom(saved.primaryColor)
        selectedAttributionColorMode = .custom(saved.attributionColor)
        textColorPopup.selectItem(at: 3)
        textColorWell.isHidden = false
        textColorWell.color = nsColor(saved.primaryColor)
        attributionColorPopup.selectItem(at: 4)
        attributionColorWell.isHidden = false
        attributionColorWell.color = nsColor(saved.attributionColor)
        let measured = service.recolor(card.template, textMode: .automatic, attributionMode: .automatic)
        updateTextColorStatus(measured)
        syncThemeSelection()
        invalidateExport()
        updatePreview()
    }

    @objc private func saveCurrentTheme() {
        guard let window = view.window else { return }
        let field = NSTextField(string: defaultThemeName())
        field.frame = NSRect(x: 0, y: 0, width: 260, height: 24)

        let alert = NSAlert()
        alert.messageText = "存为主题"
        alert.informativeText = "会保存当前的背景、正文色、归属行色与蒙层。"
        alert.accessoryView = field
        alert.addButton(withTitle: "保存")
        alert.addButton(withTitle: "取消")
        alert.beginSheetModal(for: window) { [weak self] response in
            guard let self, response == .alertFirstButtonReturn else { return }
            let name = field.stringValue.trimmingCharacters(in: .whitespacesAndNewlines)
            guard !name.isEmpty else { return }
            let saved = SavedShareCardTheme.from(
                template: self.card.template,
                typography: self.card.typography,
                name: name
            )
            self.savedThemes.append(saved)
            do {
                try self.service.saveSavedThemes(self.savedThemes)
            } catch {
                self.statusLabel.stringValue = "保存主题失败：\(error.localizedDescription)"
                return
            }
            self.backgroundSectionControl.selectedSegment = 0
            self.showBackgroundSection(0)
            self.reloadThemeGrid()
            self.syncThemeSelection()
        }
    }

    private func defaultThemeName() -> String {
        if let customID = card.template.customBackgroundID,
           let background = customBackgrounds.first(where: { $0.id == customID }) {
            return background.title
        }
        return "我的\(card.theme.displayName)主题"
    }

    @objc private func renameSavedTheme(_ sender: NSMenuItem) {
        guard savedThemes.indices.contains(sender.tag), let window = view.window else { return }
        let field = NSTextField(string: savedThemes[sender.tag].name)
        field.frame = NSRect(x: 0, y: 0, width: 260, height: 24)
        let alert = NSAlert()
        alert.messageText = "重命名主题"
        alert.accessoryView = field
        alert.addButton(withTitle: "保存")
        alert.addButton(withTitle: "取消")
        alert.beginSheetModal(for: window) { [weak self] response in
            guard let self, response == .alertFirstButtonReturn else { return }
            let name = field.stringValue.trimmingCharacters(in: .whitespacesAndNewlines)
            guard !name.isEmpty else { return }
            let index = sender.tag
            let old = self.savedThemes[index]
            self.savedThemes[index] = SavedShareCardTheme(
                id: old.id,
                name: name,
                bundledTheme: old.bundledTheme,
                customBackgroundID: old.customBackgroundID,
                primaryColor: old.primaryColor,
                attributionColor: old.attributionColor,
                scrim: old.scrim,
                typography: old.typography,
                createdAt: old.createdAt
            )
            try? self.service.saveSavedThemes(self.savedThemes)
            self.reloadThemeGrid()
        }
    }

    @objc private func deleteSavedTheme(_ sender: NSMenuItem) {
        guard savedThemes.indices.contains(sender.tag) else { return }
        savedThemes.remove(at: sender.tag)
        try? service.saveSavedThemes(savedThemes)
        reloadThemeGrid()
        syncThemeSelection()
    }

    /// 读一次背景库并刷新网格。
    private func refreshCustomBackgrounds(selecting id: String? = nil) {
        savedThemes = service.loadSavedThemes()
        Task { @MainActor in
            let previousIDs = customBackgrounds.map(\.id)
            do {
                customBackgrounds = try await backgroundService.list()
            } catch {
                customBackgrounds = []
                statusLabel.stringValue = "读取背景库失败：\(error.localizedDescription)"
            }
            // 内容没变就不重建网格：重建会打乱正在进行的排版与选中态。
            if customBackgrounds.map(\.id) != previousIDs {
                reloadThemeGrid()
            }
            if let id, let background = customBackgrounds.first(where: { $0.id == id }) {
                applyCustomBackground(background)
            } else {
                syncThemeSelection()
            }
        }
    }

    @objc private func customBackgroundSelected(_ sender: NSButton) {
        guard customBackgrounds.indices.contains(sender.tag) else { return }
        applyCustomBackground(customBackgrounds[sender.tag])
    }

    @objc private func textColorModeChanged() {
        let index = textColorPopup.indexOfSelectedItem
        textColorWell.isHidden = index != 3
        switch index {
        case 1:
            selectedTextColorMode = .dark
        case 2:
            selectedTextColorMode = .light
        case 3:
            textColorWell.color = nsColor(card.template.primaryTextColor)
            selectedTextColorMode = .custom(card.template.primaryTextColor)
        default:
            selectedTextColorMode = .automatic
        }
        applySelectedTextColor()
    }

    @objc private func attributionColorModeChanged() {
        let index = attributionColorPopup.indexOfSelectedItem
        attributionColorWell.isHidden = index != 4
        switch index {
        case 0:
            selectedAttributionColorMode = nil
        case 1:
            selectedAttributionColorMode = .automatic
        case 2:
            selectedAttributionColorMode = .dark
        case 3:
            selectedAttributionColorMode = .light
        default:
            attributionColorWell.color = nsColor(card.template.attributionColor)
            selectedAttributionColorMode = .custom(card.template.attributionColor)
        }
        applySelectedTextColor()
    }

    @objc private func attributionColorWellChanged() {
        guard attributionColorPopup.indexOfSelectedItem == 4 else { return }
        selectedAttributionColorMode = .custom(shareCardColor(attributionColorWell.color))
        applySelectedTextColor()
    }

    @objc private func textColorWellChanged() {
        guard textColorPopup.indexOfSelectedItem == 3 else { return }
        selectedTextColorMode = .custom(shareCardColor(textColorWell.color))
        applySelectedTextColor()
    }

    /// 应用当前档位。换色一定要连带重算蒙层：只在浅底上换深色文字，原有 0.20 蒙层
    /// 会让对比度掉到 2:1 以下。
    private func applySelectedTextColor() {
        let result = service.recolor(
            card.template,
            textMode: selectedTextColorMode,
            attributionMode: selectedAttributionColorMode
        )
        card = ShareCard(
            bookTitle: card.bookTitle,
            author: card.author,
            primaryText: card.primaryText,
            supplementaryNote: card.supplementaryNote,
            template: result.template,
            typography: card.typography
        )
        updateTextColorStatus(result)
        invalidateExport()
        updatePreview()
    }

    private func updateTextColorStatus(_ result: ShareCardRecolorResult) {
        guard result.measured else {
            textColorStatusLabel.stringValue = "对比度无法测量（背景图缺失）"
            textColorStatusLabel.textColor = .secondaryLabelColor
            return
        }
        let contrast = String(format: "对比度 %.1f", result.minContrast)
        if !result.meetsContract || !result.attributionMeetsContract {
            let attribution = result.attributionMeetsContract
                ? ""
                : "，归属行 \(String(format: "%.1f", result.attributionContrast))"
            textColorStatusLabel.stringValue = "\(contrast)\(attribution) · 不足 4.5，建议换色或换背景"
            textColorStatusLabel.textColor = .systemOrange
        } else if selectedAttributionColorMode != nil {
            let attribution = String(format: " · 归属行 %.1f", result.attributionContrast)
            textColorStatusLabel.stringValue = contrast + attribution
            textColorStatusLabel.textColor = .secondaryLabelColor
        } else if result.isHeavyScrim {
            textColorStatusLabel.stringValue = "\(contrast) · 蒙层 \(String(format: "%.2f", result.template.scrim)) 偏重"
            textColorStatusLabel.textColor = .systemYellow
        } else {
            textColorStatusLabel.stringValue = contrast
            textColorStatusLabel.textColor = .secondaryLabelColor
        }
    }

    /// 换背景后回到「自动」：新背景有自己的设计色，延续上一张的覆盖值没有意义。
    private func resetTextColorToAutomatic() {
        selectedTextColorMode = .automatic
        selectedAttributionColorMode = nil
        textColorPopup.selectItem(at: 0)
        attributionColorPopup.selectItem(at: 0)
        textColorWell.isHidden = true
        attributionColorWell.isHidden = true
        textColorStatusLabel.stringValue = ""
        textColorStatusLabel.textColor = .secondaryLabelColor
    }

    private func shareCardColor(_ color: NSColor) -> ShareCardColor {
        let rgb = color.usingColorSpace(.deviceRGB) ?? color
        return ShareCardColor(
            red: rgb.redComponent,
            green: rgb.greenComponent,
            blue: rgb.blueComponent
        )
    }

    private func nsColor(_ color: ShareCardColor) -> NSColor {
        NSColor(calibratedRed: color.red, green: color.green, blue: color.blue, alpha: 1)
    }

    /// 换成一张自定义背景：只换模板，不动用户的文字与排版。
    private func applyCustomBackground(_ background: GeneratedBackground) {
        // 选中自定义背景时把面板切到「我的背景」，否则用户看不到自己刚选的那张。
        backgroundSectionControl.selectedSegment = 1
        showBackgroundSection(1)
        cancelPendingPreviewUpdate()
        clearAlternatives()
        card = ShareCard(
            bookTitle: card.bookTitle,
            author: card.author,
            primaryText: card.primaryText,
            supplementaryNote: card.supplementaryNote,
            template: service.customBackgroundTemplate(for: background),
            typography: card.typography
        )
        resetTextColorToAutomatic()
        applySelectedTextColor()
        syncThemeSelection()
        invalidateExport()
        updatePreview()
    }

    @objc private func openBackgroundGenerator() {
        let sheet = BackgroundGenerationViewController(service: backgroundService) { [weak self] background in
            self?.refreshCustomBackgrounds(selecting: background.id)
        }
        presentAsSheet(sheet)
    }

    @objc private func openBackgroundManager() {
        let sheet = BackgroundManagerViewController(
            service: backgroundService,
            cardService: service
        ) { [weak self] in
            guard let self else { return }
            // 正在用的背景被删掉了就退回内置主题，避免预览里出现一块空白。
            let currentID = self.card.template.customBackgroundID
            Task { @MainActor in
                let backgrounds = (try? await self.backgroundService.list()) ?? []
                if let currentID, !backgrounds.contains(where: { $0.id == currentID }) {
                    self.card = self.service.makeCard(
                        for: self.book,
                        annotation: self.annotation,
                        includeNote: self.noteCheckbox.state == .on,
                        textOverride: self.textView.string,
                        typography: self.card.typography
                    )
                }
                self.customBackgrounds = backgrounds
                self.reloadThemeGrid()
                self.syncThemeSelection()
                self.invalidateExport()
                self.updatePreview()
            }
        }
        presentAsSheet(sheet)
    }

    private func syncThemeSelection() {
        // 三种来源互斥：内置主题、直接选的自定义背景、存下来的主题。
        let isSavedTheme = card.template.id.hasPrefix("saved:")
        let isPlainCustom = card.template.usesCustomBackground && !isSavedTheme
        for button in themeButtons {
            button.state = !card.template.usesCustomBackground
                && button.tag == ShareCardTheme.allCases.firstIndex(of: card.theme)
                ? .on
                : .off
        }
        for (index, button) in customBackgroundButtons.enumerated() {
            guard customBackgrounds.indices.contains(index) else { continue }
            button.state = isPlainCustom
                && card.template.customBackgroundID == customBackgrounds[index].id ? .on : .off
        }
        for (index, button) in savedThemeButtons.enumerated() {
            guard savedThemes.indices.contains(index) else { continue }
            button.state = isSavedTheme && card.template.id == "saved:\(savedThemes[index].id)"
                ? .on
                : .off
        }
    }

    private func clearAlternatives() {
        alternativeCards = []
        alternativeStack.arrangedSubviews.forEach {
            alternativeStack.removeArrangedSubview($0)
            $0.removeFromSuperview()
        }
        alternativeStack.isHidden = true
    }

    private func invalidateExport() {
        renderedPageResults = []
        thumbnailStack.arrangedSubviews.forEach {
            thumbnailStack.removeArrangedSubview($0)
            $0.removeFromSuperview()
        }
        pageLabel.stringValue = ""
        previewImageView.image = nil
        copyButton.isEnabled = false
        copyMenuButton.isEnabled = false
        saveButton.isEnabled = false
        airDropButton.isEnabled = false
        statusLabel.stringValue = ""
    }

    @objc private func pageSelected(_ sender: NSButton) {
        guard renderedPageResults.indices.contains(sender.tag) else { return }
        selectedPageIndex = sender.tag
        updateSelectedPagePreview()
    }

    private func updateAirDropAvailability() {
        guard renderedPageResults.indices.contains(selectedPageIndex),
              let airDrop = NSSharingService(named: .sendViaAirDrop) else {
            airDropButton.isEnabled = false
            return
        }
        airDropButton.isEnabled = airDrop.canPerform(withItems: [renderedPageResults[selectedPageIndex].image])
    }

    private func updatePreview() {
        do {
            renderedPageResults = try service.render(for: card)
        } catch {
            renderedPageResults = []
            statusLabel.stringValue = "无法生成页面预览"
        }
        if renderedPageResults.isEmpty {
            selectedPageIndex = 0
            thumbnailStack.arrangedSubviews.forEach {
                thumbnailStack.removeArrangedSubview($0)
                $0.removeFromSuperview()
            }
            pageLabel.stringValue = ""
            previewImageView.image = nil
            copyButton.isEnabled = false
            copyMenuButton.isEnabled = false
            saveButton.isEnabled = false
            airDropButton.isEnabled = false
            if card.primaryText.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty {
                statusLabel.stringValue = "请输入卡片文字"
            }
            return
        }

        selectedPageIndex = min(selectedPageIndex, renderedPageResults.count - 1)
        pageLabel.stringValue = "第 \(selectedPageIndex + 1) / \(renderedPageResults.count) 页"
        reloadThumbnails()
        updateSelectedPagePreview()
    }

    private func reloadThumbnails() {
        thumbnailStack.arrangedSubviews.forEach {
            thumbnailStack.removeArrangedSubview($0)
            $0.removeFromSuperview()
        }

        guard !renderedPageResults.isEmpty else {
            statusLabel.stringValue = "无法生成页面预览"
            return
        }
        for (index, renderedPage) in renderedPageResults.enumerated() {
            let button = NSButton(
                image: thumbnailImage(from: renderedPage.image),
                target: self,
                action: #selector(pageSelected(_:))
            )
            button.tag = index
            button.setButtonType(.toggle)
            button.state = index == selectedPageIndex ? .on : .off
            button.imageScaling = .scaleProportionallyUpOrDown
            button.bezelStyle = .regularSquare
            button.toolTip = "查看第 \(index + 1) 页"
            button.setAccessibilityLabel("第 \(index + 1) 页")
            button.identifier = NSUserInterfaceItemIdentifier("share-card-page-\(index)")
            button.translatesAutoresizingMaskIntoConstraints = false
            thumbnailStack.addArrangedSubview(button)
            NSLayoutConstraint.activate([
                button.widthAnchor.constraint(equalToConstant: Self.thumbnailSize.width),
                button.heightAnchor.constraint(equalToConstant: Self.thumbnailSize.height)
            ])
        }
    }

    private func thumbnailImage(from image: NSImage) -> NSImage {
        guard let bitmap = NSBitmapImageRep(
            bitmapDataPlanes: nil,
            pixelsWide: Int(Self.thumbnailSize.width),
            pixelsHigh: Int(Self.thumbnailSize.height),
            bitsPerSample: 8,
            samplesPerPixel: 4,
            hasAlpha: true,
            isPlanar: false,
            colorSpaceName: .deviceRGB,
            bitmapFormat: [],
            bytesPerRow: 0,
            bitsPerPixel: 0
        ), let graphicsContext = NSGraphicsContext(bitmapImageRep: bitmap) else {
            return NSImage(size: Self.thumbnailSize)
        }

        NSGraphicsContext.saveGraphicsState()
        NSGraphicsContext.current = graphicsContext
        graphicsContext.imageInterpolation = .high
        NSColor.clear.setFill()
        NSRect(origin: .zero, size: Self.thumbnailSize).fill()
        image.draw(
            in: NSRect(origin: .zero, size: Self.thumbnailSize),
            from: NSRect(origin: .zero, size: image.size),
            operation: .copy,
            fraction: 1
        )
        NSGraphicsContext.restoreGraphicsState()

        let thumbnail = NSImage(size: Self.thumbnailSize)
        thumbnail.addRepresentation(bitmap)
        return thumbnail
    }

    private func updateSelectedPagePreview() {
        do {
            guard renderedPageResults.indices.contains(selectedPageIndex) else {
                throw ShareCardExportError.emptyCardText
            }
            previewImageView.image = renderedPageResults[selectedPageIndex].image
            copyButton.isEnabled = true
            copyMenuButton.isEnabled = renderedPageResults.count > 1
            saveButton.isEnabled = true
            updateAirDropAvailability()
            pageLabel.stringValue = "第 \(selectedPageIndex + 1) / \(renderedPageResults.count) 页"
            for (index, view) in thumbnailStack.arrangedSubviews.enumerated() {
                (view as? NSButton)?.state = index == selectedPageIndex ? .on : .off
            }
            if statusLabel.stringValue.hasPrefix("无法") || statusLabel.stringValue.hasPrefix("保存失败") {
                statusLabel.stringValue = ""
            }
        } catch {
            previewImageView.image = nil
            copyButton.isEnabled = false
            copyMenuButton.isEnabled = false
            saveButton.isEnabled = false
            airDropButton.isEnabled = false
            statusLabel.stringValue = card.primaryText.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty
                ? "请输入卡片文字"
                : "无法生成页面预览"
        }
    }

    private func schedulePreviewUpdate() {
        textChangeTimer?.invalidate()
        let timer = Timer(
            timeInterval: Self.textChangeDebounceInterval,
            repeats: false
        ) { [weak self] _ in
            guard let self else { return }
            self.textChangeTimer = nil
            self.updatePreview()
        }
        textChangeTimer = timer
        RunLoop.main.add(timer, forMode: .common)
    }

    private func cancelPendingPreviewUpdate() {
        textChangeTimer?.invalidate()
        textChangeTimer = nil
    }
}
