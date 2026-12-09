import AppKit

/// 生成一张自定义背景。
///
/// 这里只说三件事：提示词（可手改、可重新生成）、模式与通道、以及一个诚实的等待界面。
/// 「停止等待」只杀本机进程——供应商侧任务会继续跑并计费，文案必须写明，否则用户会
/// 以为取消等于没花钱。
final class BackgroundGenerationViewController: NSViewController {
    private static let styles: [(id: String, name: String)] = [
        ("paper", "纸纹"),
        ("watercolor", "水彩"),
        ("gradient", "渐变"),
        ("botanical", "植物"),
        ("night", "夜色"),
        ("stone", "石纹"),
        ("collage", "拼贴"),
    ]

    private static let modes: [(id: String, name: String)] = [
        ("texture", "纹理（无主体，推荐）"),
        ("illustration", "插画（需要蒙层）"),
    ]

    private static let providers: [(id: String, name: String)] = [
        ("modelscope", "魔搭 API-Inference"),
        ("minimax", "MiniMax 开放平台"),
    ]

    private let service: BackgroundService
    private let onGenerated: (GeneratedBackground) -> Void

    private let promptTextView = NSTextView()
    private let promptScrollView = NSScrollView()
    private let stylePopup = NSPopUpButton(frame: .zero, pullsDown: false)
    private let modePopup = NSPopUpButton(frame: .zero, pullsDown: false)
    private let providerPopup = NSPopUpButton(frame: .zero, pullsDown: false)
    private let titleField = NSTextField()
    private let statusLabel = NSTextField(labelWithString: "")
    private let spinner = NSProgressIndicator()
    private let generateButton = NSButton(title: "生成", target: nil, action: nil)
    private let suggestButton = NSButton(title: "重新生成提示词", target: nil, action: nil)
    private let cancelButton = NSButton(title: "停止等待", target: nil, action: nil)
    private var generationTask: Task<Void, Never>?
    private var isGenerating = false

    init(service: BackgroundService, onGenerated: @escaping (GeneratedBackground) -> Void) {
        self.service = service
        self.onGenerated = onGenerated
        super.init(nibName: nil, bundle: nil)
        // 必须显式声明尺寸：presentAsSheet 用 preferredContentSize（没有就退到 fittingSize）
        // 决定窗口大小，而视图是按 620×560 布局的。两者不一致时窗口会把底部裁掉，
        // 表现就是「看不到提示词框，也找不到关闭按钮」。
        preferredContentSize = NSSize(width: 620, height: 560)
    }

    @available(*, unavailable)
    required init?(coder: NSCoder) {
        fatalError("init(coder:) is not supported")
    }

    override func loadView() {
        let root = NSView(frame: NSRect(x: 0, y: 0, width: 620, height: 560))

        let title = NSTextField(labelWithString: "生成背景图")
        title.font = .systemFont(ofSize: 15, weight: .semibold)

        let hint = NSTextField(labelWithString:
            "提示词建议英文。实测整句中文会让模型画出假汉字与卡片边框；模板已经强制排除文字与卡片。")
        hint.font = .systemFont(ofSize: 11)
        hint.textColor = .secondaryLabelColor
        hint.lineBreakMode = .byWordWrapping
        hint.maximumNumberOfLines = 2
        hint.preferredMaxLayoutWidth = 580

        // NSTextView 放进 NSScrollView 必须自己配尺寸与换行：不配就是零尺寸，
        // 表现是「框在那儿，但文字永远看不见」。
        promptTextView.minSize = NSSize(width: 0, height: 0)
        promptTextView.maxSize = NSSize(
            width: CGFloat.greatestFiniteMagnitude,
            height: CGFloat.greatestFiniteMagnitude
        )
        promptTextView.isVerticallyResizable = true
        promptTextView.isHorizontallyResizable = false
        promptTextView.autoresizingMask = [.width]
        promptTextView.textContainer?.containerSize = NSSize(
            width: CGFloat.greatestFiniteMagnitude,
            height: CGFloat.greatestFiniteMagnitude
        )
        promptTextView.textContainer?.widthTracksTextView = true
        promptTextView.isRichText = false
        promptTextView.font = .monospacedSystemFont(ofSize: 12, weight: .regular)
        promptTextView.textColor = .labelColor
        promptTextView.drawsBackground = true
        promptTextView.backgroundColor = .textBackgroundColor
        promptTextView.isAutomaticQuoteSubstitutionEnabled = false
        promptTextView.setAccessibilityLabel("提示词")
        promptTextView.textContainerInset = NSSize(width: 6, height: 6)

        promptScrollView.documentView = promptTextView
        promptScrollView.hasVerticalScroller = true
        promptScrollView.borderType = .bezelBorder
        promptScrollView.translatesAutoresizingMaskIntoConstraints = false

        for (index, style) in Self.styles.enumerated() {
            stylePopup.addItem(withTitle: style.name)
            stylePopup.item(at: index)?.tag = index
        }
        stylePopup.target = self
        stylePopup.action = #selector(styleChanged)
        stylePopup.setAccessibilityLabel("风格")

        for (index, mode) in Self.modes.enumerated() {
            modePopup.addItem(withTitle: mode.name)
            modePopup.item(at: index)?.tag = index
        }
        modePopup.setAccessibilityLabel("模式")

        for (index, provider) in Self.providers.enumerated() {
            providerPopup.addItem(withTitle: provider.name)
            providerPopup.item(at: index)?.tag = index
        }
        providerPopup.setAccessibilityLabel("通道")
        providerPopup.target = self
        providerPopup.action = #selector(providerChanged)

        titleField.placeholderString = "背景名（可留空，自动生成）"
        titleField.setAccessibilityLabel("背景名")

        statusLabel.font = .systemFont(ofSize: 11)
        statusLabel.textColor = .secondaryLabelColor
        statusLabel.lineBreakMode = .byWordWrapping
        statusLabel.maximumNumberOfLines = 3
        statusLabel.preferredMaxLayoutWidth = 580

        spinner.style = .spinning
        spinner.controlSize = .small
        spinner.isDisplayedWhenStopped = false

        suggestButton.target = self
        suggestButton.action = #selector(regeneratePrompt)
        suggestButton.setAccessibilityLabel("重新生成提示词")

        generateButton.target = self
        generateButton.action = #selector(generate)
        generateButton.keyEquivalent = "\r"
        generateButton.setAccessibilityLabel("生成")

        cancelButton.target = self
        cancelButton.action = #selector(cancelOrClose)
        cancelButton.setAccessibilityLabel("停止等待")

        let styleRow = labelledRow("风格", control: stylePopup)
        let modeRow = labelledRow("模式", control: modePopup)
        let providerRow = labelledRow("通道", control: providerPopup)
        let titleRow = labelledRow("名字", control: titleField)

        let statusRow = NSStackView(views: [spinner, statusLabel])
        statusRow.orientation = .horizontal
        statusRow.alignment = .centerY
        statusRow.spacing = 6

        let buttons = NSStackView(views: [suggestButton, NSView(), cancelButton, generateButton])
        buttons.orientation = .horizontal
        buttons.alignment = .centerY
        buttons.spacing = 8

        let stack = NSStackView(views: [
            title, hint, promptScrollView, styleRow, modeRow, providerRow, titleRow, statusRow, buttons,
        ])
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
            promptScrollView.widthAnchor.constraint(equalTo: stack.widthAnchor),
            promptScrollView.heightAnchor.constraint(equalToConstant: 180),
            statusRow.widthAnchor.constraint(equalTo: stack.widthAnchor),
            buttons.widthAnchor.constraint(equalTo: stack.widthAnchor),
            styleRow.widthAnchor.constraint(equalTo: stack.widthAnchor),
            modeRow.widthAnchor.constraint(equalTo: stack.widthAnchor),
            providerRow.widthAnchor.constraint(equalTo: stack.widthAnchor),
            titleRow.widthAnchor.constraint(equalTo: stack.widthAnchor),
        ])

        view = root
        // 初始态就走一次：取消按钮在未生成时叫「关闭」，不该显示成「停止等待」。
        setGenerating(false)
    }

    override func viewDidAppear() {
        super.viewDidAppear()
        view.window?.title = "生成背景图"
        if promptTextView.string.isEmpty {
            regeneratePrompt()
        }
        updateStatusForCredential()
    }

    private func labelledRow(_ label: String, control: NSView) -> NSStackView {
        let name = NSTextField(labelWithString: label)
        name.alignment = .right
        name.widthAnchor.constraint(equalToConstant: 48).isActive = true
        let row = NSStackView(views: [name, control])
        row.orientation = .horizontal
        row.alignment = .centerY
        row.spacing = 8
        return row
    }

    private var selectedStyle: String {
        Self.styles[max(0, stylePopup.indexOfSelectedItem)].id
    }

    private var selectedMode: String {
        Self.modes[max(0, modePopup.indexOfSelectedItem)].id
    }

    private var selectedProvider: String {
        Self.providers[max(0, providerPopup.indexOfSelectedItem)].id
    }

    @objc private func styleChanged() {
        regeneratePrompt()
    }

    /// 换通道时状态行要跟着换：缺的是另一个变量名。
    @objc private func providerChanged() {
        updateStatusForCredential()
    }

    /// 只拼提示词，不联网。
    @objc private func regeneratePrompt() {
        guard !isGenerating else { return }
        let style = selectedStyle
        let mode = selectedMode
        let subject = titleField.stringValue
        Task { @MainActor in
            do {
                let prompt = try await service.suggestPrompt(
                    style: style,
                    mode: mode,
                    subject: subject.isEmpty ? nil : subject
                )
                promptTextView.string = prompt
            } catch {
                statusLabel.stringValue = error.localizedDescription
            }
        }
    }

    private func updateStatusForCredential() {
        let provider = selectedProvider
        Task { @MainActor in
            let hasCredential = await service.hasCredential(for: provider)
            if !hasCredential {
                let variable = provider == "minimax"
                    ? BackgroundService.miniMaxKeyName
                    : BackgroundService.modelScopeKeyName
                statusLabel.stringValue = "还没有保存 \(variable)：请先在「设置 › 背景图生成」里填入密钥。"
            } else if !isGenerating {
                statusLabel.stringValue = "同一句提示词再次生成会命中缓存，不重复计费。"
            }
        }
    }

    @objc private func generate() {
        guard !isGenerating else { return }
        let prompt = promptTextView.string.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !prompt.isEmpty else {
            statusLabel.stringValue = "提示词不能为空。"
            return
        }
        let title = titleField.stringValue.trimmingCharacters(in: .whitespacesAndNewlines)
        let style = selectedStyle
        let mode = selectedMode
        let provider = selectedProvider

        setGenerating(true)
        statusLabel.stringValue = "正在生成：实测 11–20 秒，失败不会自动重试。"

        generationTask = Task { @MainActor in
            do {
                let outcome = try await service.generate(
                    prompt: prompt,
                    style: style,
                    mode: mode,
                    provider: provider,
                    title: title.isEmpty ? nil : title
                )
                guard !Task.isCancelled else { return }
                setGenerating(false)
                onGenerated(outcome.background)
                if outcome.cached {
                    // 命中缓存时没有必要再看一遍生成过程，直接回到编辑器。
                    dismiss(self)
                } else {
                    statusLabel.stringValue = "已生成：\(outcome.background.title)"
                    dismiss(self)
                }
            } catch is CancellationError {
                setGenerating(false)
            } catch {
                guard !Task.isCancelled else { return }
                setGenerating(false)
                present(error: error)
            }
        }
    }

    @objc private func cancelOrClose() {
        if isGenerating {
            generationTask?.cancel()
            generationTask = nil
            setGenerating(false)
            statusLabel.stringValue = "已停止等待。供应商侧任务可能仍在进行并计费，重新生成会再次计费。"
        } else {
            closeSheet()
        }
    }

    /// 真正的出口。
    ///
    /// `dismiss(self)` 在 `presentAsSheet` 场景下不可靠；仓库里语音面板用的就是
    /// `presentingViewController?.dismiss(self)`，拿不到再退回关窗。
    private func closeSheet() {
        if let presentingViewController {
            presentingViewController.dismiss(self)
        } else {
            view.window?.close()
        }
    }

    /// Escape 关闭，与其它 sheet 一致。
    override func cancelOperation(_ sender: Any?) {
        cancelOrClose()
    }

    private func setGenerating(_ generating: Bool) {
        isGenerating = generating
        generateButton.isEnabled = !generating
        suggestButton.isEnabled = !generating
        stylePopup.isEnabled = !generating
        modePopup.isEnabled = !generating
        providerPopup.isEnabled = !generating
        titleField.isEnabled = !generating
        promptTextView.isEditable = !generating
        cancelButton.title = generating ? "停止等待" : "关闭"
        if generating {
            spinner.startAnimation(nil)
        } else {
            spinner.stopAnimation(nil)
        }
    }

    private func present(error: Error) {
        let serviceError = error as? BackgroundServiceError
        let alert = NSAlert()
        alert.messageText = serviceError?.errorDescription ?? error.localizedDescription
        var details: [String] = []
        if let suggestion = serviceError?.recoverySuggestion, !suggestion.isEmpty {
            details.append(suggestion)
        }
        if serviceError?.isUnknownResult == true {
            details.append("这次请求可能已经出图并计费，不要立即重试。")
        }
        alert.informativeText = details.joined(separator: "\n\n")
        alert.alertStyle = .warning
        if let window = view.window {
            alert.beginSheetModal(for: window)
        } else {
            alert.runModal()
        }
        statusLabel.stringValue = "生成失败。"
    }
}
