import AppKit

final class SettingsViewController: NSViewController {
    private let settingsStore: AppSettingsStore
    private let refreshIntervalPopup = NSPopUpButton(frame: .zero, pullsDown: false)
    private let speechClient: RustCLIClient?
    private let credentialResolver: SpeechCredentialResolver?

    private let apiKeyField = NSSecureTextField(frame: .zero)
    private let apiKeyHintLabel = NSTextField(labelWithString: "")
    private let speechStatusLabel = NSTextField(labelWithString: "")
    private let verifyButton = NSButton(frame: .zero)
    private let providerPopup = NSPopUpButton(frame: .zero, pullsDown: false)
    private let credentialPopup = NSPopUpButton(frame: .zero, pullsDown: false)
    private let voicePopup = NSPopUpButton(frame: .zero, pullsDown: false)
    private let customVoiceField = NSTextField(frame: .zero)
    private let customNameField = NSTextField(frame: .zero)
    private let customAddButton = NSButton(frame: .zero)
    private let customRemoveButton = NSButton(frame: .zero)
    private let applyButton = NSButton(frame: .zero)

    /// 背景生成的密钥。两条通道各存一个 account，与语音互不覆盖。
    private let backgroundKeychain: KeychainStoring = KeychainStore()
    private let modelScopeKeyField = NSSecureTextField(frame: .zero)
    private let miniMaxKeyField = NSSecureTextField(frame: .zero)
    private let backgroundStatusLabel = NSTextField(labelWithString: "")

    /// What the pickers currently show. Kept apart from what is *committed*:
    /// browsing another channel must not silently reconfigure the app.
    private var selectedProvider: SpeechProviderOption = .senseAudio
    private var selectedCredential: SpeechProviderOption.Credential = .apiPoints
    private var catalogVoices: [VoiceCatalogVoice] = []
    /// Set while applying, so the popups' change handlers do not fight the
    /// restore that follows a successful commit.
    private var isApplying = false

    init(
        settingsStore: AppSettingsStore = .shared,
        speechClient: RustCLIClient? = nil,
        credentialResolver: SpeechCredentialResolver? = nil
    ) {
        self.settingsStore = settingsStore
        self.speechClient = speechClient
        self.credentialResolver = credentialResolver
        super.init(nibName: nil, bundle: nil)
    }

    required init?(coder: NSCoder) {
        fatalError("不支持从 Interface Builder 加载")
    }

    override func loadView() {
        let rootView = NSView()

        let sectionTitle = NSTextField(labelWithString: "Apple Books")
        sectionTitle.font = .systemFont(ofSize: 15, weight: .semibold)

        let refreshLabel = NSTextField(labelWithString: "自动刷新间隔")
        refreshLabel.setContentHuggingPriority(.defaultLow, for: .horizontal)

        configureRefreshIntervalPopup()
        refreshIntervalPopup.translatesAutoresizingMaskIntoConstraints = false
        refreshIntervalPopup.identifier = NSUserInterfaceItemIdentifier("settings.refresh-interval")
        refreshIntervalPopup.widthAnchor.constraint(equalToConstant: 160).isActive = true

        let refreshRow = NSStackView(views: [refreshLabel, refreshIntervalPopup])
        refreshRow.orientation = .horizontal
        refreshRow.alignment = .centerY
        refreshRow.spacing = 12

        let detailLabel = NSTextField(labelWithString: "从 Apple Books 本地数据库定期读取最新高亮和笔记。")
        detailLabel.textColor = .secondaryLabelColor
        detailLabel.maximumNumberOfLines = 0
        detailLabel.lineBreakMode = .byWordWrapping
        detailLabel.identifier = NSUserInterfaceItemIdentifier("settings.refresh-description")

        let contentStack = NSStackView(views: [sectionTitle, refreshRow, detailLabel])
        contentStack.translatesAutoresizingMaskIntoConstraints = false
        contentStack.orientation = .vertical
        contentStack.alignment = .leading
        contentStack.spacing = 16
        addSpeechSection(to: contentStack)
        addBackgroundSection(to: contentStack)

        rootView.addSubview(contentStack)
        NSLayoutConstraint.activate([
            contentStack.leadingAnchor.constraint(equalTo: rootView.leadingAnchor, constant: 24),
            contentStack.trailingAnchor.constraint(equalTo: rootView.trailingAnchor, constant: -24),
            contentStack.topAnchor.constraint(equalTo: rootView.topAnchor, constant: 24),
            contentStack.bottomAnchor.constraint(equalTo: rootView.bottomAnchor, constant: -24),
            refreshRow.widthAnchor.constraint(equalTo: contentStack.widthAnchor),
            detailLabel.widthAnchor.constraint(equalTo: contentStack.widthAnchor)
        ])

        view = rootView
    }

    /// Speech credentials, the channel picker, and the voice it implies.
    ///
    /// Switching is deliberately two steps: picking a channel only *browses*
    /// that channel's catalog, and the change is committed by pressing a
    /// button. A picker that wrote the profile on every keystroke would leave
    /// the app pointing at a channel the user was merely considering, with a
    /// key they may not have stored.
    private func addSpeechSection(to stack: NSStackView) {
        let separator = NSBox()
        separator.boxType = .separator
        stack.addArrangedSubview(separator)

        let title = NSTextField(labelWithString: "语音")
        title.font = .systemFont(ofSize: 15, weight: .semibold)

        let providerTitle = NSTextField(labelWithString: "语音渠道")
        providerTitle.setContentHuggingPriority(.defaultLow, for: .horizontal)
        configureProviderPopup()
        style(popup: providerPopup, identifier: "settings.speech-provider")

        let providerRow = NSStackView(views: [providerTitle, providerPopup])
        providerRow.orientation = .horizontal
        providerRow.alignment = .centerY
        providerRow.spacing = 12

        let credentialTitle = NSTextField(labelWithString: "计费方式")
        credentialTitle.setContentHuggingPriority(.defaultLow, for: .horizontal)
        configureCredentialPopup()
        style(popup: credentialPopup, identifier: "settings.speech-credential")

        let credentialRow = NSStackView(views: [credentialTitle, credentialPopup])
        credentialRow.orientation = .horizontal
        credentialRow.alignment = .centerY
        credentialRow.spacing = 12

        let voiceTitle = NSTextField(labelWithString: "音色")
        voiceTitle.setContentHuggingPriority(.defaultLow, for: .horizontal)
        configureVoicePopup()
        style(popup: voicePopup, identifier: "settings.speech-voice")

        applyButton.title = "应用"
        applyButton.bezelStyle = .rounded
        applyButton.target = self
        applyButton.action = #selector(applySelection)
        applyButton.identifier = NSUserInterfaceItemIdentifier("settings.speech-apply")
        applyButton.isEnabled = false

        let voiceRow = NSStackView(views: [voiceTitle, voicePopup, applyButton])
        voiceRow.orientation = .horizontal
        voiceRow.alignment = .centerY
        voiceRow.spacing = 12

        let keyTitle = NSTextField(labelWithString: "API Key")
        keyTitle.setContentHuggingPriority(.defaultLow, for: .horizontal)
        apiKeyField.translatesAutoresizingMaskIntoConstraints = false
        apiKeyField.identifier = NSUserInterfaceItemIdentifier("settings.speech-api-key")
        apiKeyField.placeholderString = "存储在钥匙串，不写入配置文件"
        apiKeyField.widthAnchor.constraint(equalToConstant: 300).isActive = true

        verifyButton.title = "验证"
        verifyButton.bezelStyle = .rounded
        verifyButton.target = self
        verifyButton.action = #selector(verifyCredential)
        verifyButton.identifier = NSUserInterfaceItemIdentifier("settings.speech-verify")

        let keyRow = NSStackView(views: [keyTitle, apiKeyField, verifyButton])
        keyRow.orientation = .horizontal
        keyRow.alignment = .centerY
        keyRow.spacing = 12

        // 渠道与计费方式共同决定钥匙串条目的名字。把它写出来，是因为「给 MiniMax 填了
        // key，却存进 SENSEAUDIO_API_KEY」只会表现为一个指向正确变量名的 401。
        apiKeyHintLabel.textColor = .secondaryLabelColor
        apiKeyHintLabel.maximumNumberOfLines = 0
        apiKeyHintLabel.lineBreakMode = .byWordWrapping
        apiKeyHintLabel.identifier = NSUserInterfaceItemIdentifier("settings.speech-key-hint")

        speechStatusLabel.textColor = .secondaryLabelColor
        speechStatusLabel.maximumNumberOfLines = 0
        speechStatusLabel.lineBreakMode = .byWordWrapping
        speechStatusLabel.identifier = NSUserInterfaceItemIdentifier("settings.speech-status")

        let note = NSTextField(labelWithString: """
            切换渠道不会立刻生效，需要选择该渠道的音色后点「应用」。\
            密钥只保存在本机钥匙串，不会写入配置文件，也不会出现在命令行参数里。\
            「生成语音」是唯一联网且产生费用的操作。
            """)
        note.textColor = .secondaryLabelColor
        note.maximumNumberOfLines = 0
        note.lineBreakMode = .byWordWrapping
        note.identifier = NSUserInterfaceItemIdentifier("settings.speech-note")

        stack.addArrangedSubview(title)
        stack.addArrangedSubview(providerRow)
        stack.addArrangedSubview(credentialRow)
        stack.addArrangedSubview(voiceRow)
        stack.addArrangedSubview(self.customVoiceRow)
        stack.addArrangedSubview(keyRow)
        stack.addArrangedSubview(apiKeyHintLabel)
        stack.addArrangedSubview(speechStatusLabel)
        stack.addArrangedSubview(note)
    }

    /// 手动加入目录里没有的音色（ID + 展示名）。
    ///
    /// 公共音色库有上千条，而目录只取一页；用户知道 ID 时应该能直接加进来。
    /// 只有能按 ID 核实音色的渠道才启用这一行。
    private lazy var customVoiceRow: NSStackView = {
        customVoiceField.translatesAutoresizingMaskIntoConstraints = false
        customVoiceField.placeholderString = "音色 ID"
        customVoiceField.identifier = NSUserInterfaceItemIdentifier("settings.speech-custom-id")
        customVoiceField.widthAnchor.constraint(equalToConstant: 220).isActive = true

        customNameField.translatesAutoresizingMaskIntoConstraints = false
        customNameField.placeholderString = "显示名（可选）"
        customNameField.identifier = NSUserInterfaceItemIdentifier("settings.speech-custom-name")
        customNameField.widthAnchor.constraint(equalToConstant: 150).isActive = true

        customAddButton.title = "添加"
        customAddButton.bezelStyle = .rounded
        customAddButton.target = self
        customAddButton.action = #selector(addCustomVoice)
        customAddButton.identifier = NSUserInterfaceItemIdentifier("settings.speech-custom-add")

        customRemoveButton.title = "移除选中"
        customRemoveButton.bezelStyle = .rounded
        customRemoveButton.target = self
        customRemoveButton.action = #selector(removeCustomVoice)
        customRemoveButton.identifier = NSUserInterfaceItemIdentifier("settings.speech-custom-remove")
        customRemoveButton.isEnabled = false

        let title = NSTextField(labelWithString: "自定义音色")
        title.setContentHuggingPriority(.defaultLow, for: .horizontal)

        let row = NSStackView(views: [
            title, customVoiceField, customNameField, customAddButton, customRemoveButton,
        ])
        row.orientation = .horizontal
        row.alignment = .centerY
        row.spacing = 12
        return row
    }()

    /// 背景图生成的密钥。
    ///
    /// 与语音一样只存钥匙串：CLI 从不接受密钥参数，Swift 侧把它注入子进程环境。
    /// 两个通道分开存，切换通道不会互相覆盖，也不会因为语音在用 MiniMax 就把生图
    /// 密钥悄悄换掉。
    private func addBackgroundSection(to stack: NSStackView) {
        let separator = NSBox()
        separator.boxType = .separator

        let title = NSTextField(labelWithString: "背景图生成")
        title.font = .systemFont(ofSize: 15, weight: .semibold)

        let detail = NSTextField(labelWithString:
            "用 MiniMax-H3-Image 生成分享卡片背景。密钥只保存在本机钥匙串，只注入 background 子进程；"
            + "魔搭令牌需要在 modelscope.cn 绑定已实名的阿里云账号。")
        detail.textColor = .secondaryLabelColor
        detail.maximumNumberOfLines = 0
        detail.lineBreakMode = .byWordWrapping

        let modelScopeRow = backgroundKeyRow(
            label: "魔搭令牌",
            field: modelScopeKeyField,
            identifier: "settings.background-modelscope-key",
            account: BackgroundService.modelScopeKeyName
        )
        let miniMaxRow = backgroundKeyRow(
            label: "MiniMax 图片密钥",
            field: miniMaxKeyField,
            identifier: "settings.background-minimax-key",
            account: BackgroundService.miniMaxKeyName
        )

        backgroundStatusLabel.textColor = .secondaryLabelColor
        backgroundStatusLabel.maximumNumberOfLines = 0
        backgroundStatusLabel.lineBreakMode = .byWordWrapping
        backgroundStatusLabel.identifier = NSUserInterfaceItemIdentifier("settings.background-status")

        for view in [separator, title, detail, modelScopeRow, miniMaxRow, backgroundStatusLabel] {
            stack.addArrangedSubview(view)
        }
        separator.widthAnchor.constraint(equalTo: stack.widthAnchor).isActive = true
        detail.widthAnchor.constraint(equalTo: stack.widthAnchor).isActive = true
        modelScopeRow.widthAnchor.constraint(equalTo: stack.widthAnchor).isActive = true
        miniMaxRow.widthAnchor.constraint(equalTo: stack.widthAnchor).isActive = true
        backgroundStatusLabel.widthAnchor.constraint(equalTo: stack.widthAnchor).isActive = true

        refreshBackgroundKeyStatus()
    }

    private func backgroundKeyRow(
        label: String,
        field: NSSecureTextField,
        identifier: String,
        account: String
    ) -> NSStackView {
        let name = NSTextField(labelWithString: label)
        name.widthAnchor.constraint(equalToConstant: 130).isActive = true

        field.placeholderString = "粘贴密钥后点保存"
        field.identifier = NSUserInterfaceItemIdentifier(identifier)
        field.setAccessibilityLabel(label)
        field.translatesAutoresizingMaskIntoConstraints = false
        field.widthAnchor.constraint(greaterThanOrEqualToConstant: 280).isActive = true

        let save = NSButton(title: "保存", target: nil, action: nil)
        save.identifier = NSUserInterfaceItemIdentifier("\(identifier)-save")
        save.setAccessibilityLabel("保存\(label)")
        save.target = self
        save.action = #selector(saveBackgroundKey(_:))
        save.tag = account == BackgroundService.modelScopeKeyName ? 0 : 1

        let clear = NSButton(title: "清除", target: nil, action: nil)
        clear.identifier = NSUserInterfaceItemIdentifier("\(identifier)-clear")
        clear.setAccessibilityLabel("清除\(label)")
        clear.target = self
        clear.action = #selector(clearBackgroundKey(_:))
        clear.tag = save.tag

        let row = NSStackView(views: [name, field, save, clear])
        row.orientation = .horizontal
        row.alignment = .centerY
        row.spacing = 8
        return row
    }

    private var backgroundKeyAccounts: [String] {
        [BackgroundService.modelScopeKeyName, BackgroundService.miniMaxKeyName]
    }

    @objc private func saveBackgroundKey(_ sender: NSButton) {
        guard backgroundKeyAccounts.indices.contains(sender.tag) else { return }
        let account = backgroundKeyAccounts[sender.tag]
        let field = sender.tag == 0 ? modelScopeKeyField : miniMaxKeyField
        let value = field.stringValue.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !value.isEmpty else {
            backgroundStatusLabel.stringValue = "密钥不能为空。"
            return
        }
        do {
            try backgroundKeychain.setSecret(value, forKey: account)
            // 保存后立刻清空输入框：值留在界面上没有意义，只会被截图带出去。
            field.stringValue = ""
            refreshBackgroundKeyStatus()
        } catch {
            backgroundStatusLabel.stringValue = "保存失败：\(error.localizedDescription)"
        }
    }

    @objc private func clearBackgroundKey(_ sender: NSButton) {
        guard backgroundKeyAccounts.indices.contains(sender.tag) else { return }
        let account = backgroundKeyAccounts[sender.tag]
        do {
            try backgroundKeychain.removeSecret(forKey: account)
            refreshBackgroundKeyStatus()
        } catch {
            backgroundStatusLabel.stringValue = "清除失败：\(error.localizedDescription)"
        }
    }

    /// 只报告有没有存，不报告长度，也不回显值。
    private func refreshBackgroundKeyStatus() {
        let states = backgroundKeyAccounts.map { account -> String in
            let present = (try? backgroundKeychain.secret(forKey: account)).map { !$0.isEmpty } ?? false
            return "\(account)：\(present ? "已保存" : "未保存")"
        }
        backgroundStatusLabel.stringValue = states.joined(separator: " · ")
    }

    private func style(popup: NSPopUpButton, identifier: String) {
        popup.translatesAutoresizingMaskIntoConstraints = false
        popup.identifier = NSUserInterfaceItemIdentifier(identifier)
        popup.widthAnchor.constraint(equalToConstant: 260).isActive = true
    }

    private func configureProviderPopup() {
        providerPopup.removeAllItems()
        for provider in SpeechProviderOption.allCases {
            let item = NSMenuItem(title: provider.displayName, action: nil, keyEquivalent: "")
            item.representedObject = provider.rawValue
            providerPopup.menu?.addItem(item)
        }
        providerPopup.target = self
        providerPopup.action = #selector(providerChanged)
    }

    private func configureCredentialPopup() {
        credentialPopup.removeAllItems()
        for credential in selectedProvider.availableCredentials {
            // 只有 MiniMax 真有两种钱包。其余渠道的唯一凭证不该被叫作「API 积分」：
            // 那是 MiniMax 的计费名词，放在 SenseAudio/Fish Audio 上是一个不存在的选择。
            let title = selectedProvider.supportsCredentialSelection
                ? credential.displayName
                : "单一 API Key"
            let item = NSMenuItem(title: title, action: nil, keyEquivalent: "")
            item.representedObject = credential.rawValue
            credentialPopup.menu?.addItem(item)
        }
        credentialPopup.target = self
        credentialPopup.action = #selector(credentialChanged)
    }

    private func configureVoicePopup() {
        voicePopup.removeAllItems()
        voicePopup.target = self
        voicePopup.action = #selector(voiceChanged)
    }

    private func selectProvider(_ provider: SpeechProviderOption) {
        selectedProvider = provider
        if !provider.supportsCredentialSelection {
            selectedCredential = provider.defaultCredential
        } else if !provider.availableCredentials.contains(selectedCredential) {
            selectedCredential = provider.defaultCredential
        }
        providerPopup.selectItem(at: SpeechProviderOption.allCases.firstIndex(of: provider) ?? 0)
        configureCredentialPopup()
        credentialPopup.selectItem(
            at: provider.availableCredentials.firstIndex(of: selectedCredential) ?? 0
        )
        credentialPopup.isEnabled = provider.supportsCredentialSelection
        updateCustomVoiceControls()
    }

    @objc private func providerChanged() {
        guard let raw = providerPopup.selectedItem?.representedObject as? String,
              let provider = SpeechProviderOption.named(raw) else { return }
        selectProvider(provider)
        refreshCatalog()
    }

    @objc private func credentialChanged() {
        guard let raw = credentialPopup.selectedItem?.representedObject as? String,
              let credential = SpeechProviderOption.Credential(rawValue: raw) else { return }
        selectedCredential = credential
        refreshCatalog()
    }

    @objc private func voiceChanged() {
        updateApplyButtonState()
        updateCustomVoiceControls()
    }

    /// 当前选中的是不是本机自定义条目。
    private var selectedCustomVoiceID: String? {
        guard let voiceID = selectedVoiceID(),
              catalogVoices.first(where: { $0.voiceID == voiceID })?.sourceType == "custom"
        else { return nil }
        return voiceID
    }

    /// 自定义音色控件只在能核实 ID 的渠道上可用。
    private func updateCustomVoiceControls() {
        let supported = selectedProvider.supportsVoiceLookup
        for control in [customVoiceField, customNameField, customAddButton] as [NSControl] {
            control.isEnabled = supported
        }
        customRemoveButton.isEnabled = supported && selectedCustomVoiceID != nil
    }

    @objc private func addCustomVoice() {
        guard let client = speechClient else { return }
        let provider = selectedProvider
        let credential = selectedCredential
        let voiceID = customVoiceField.stringValue.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !voiceID.isEmpty else {
            speechStatusLabel.stringValue = "请先填写音色 ID。"
            return
        }
        let name = customNameField.stringValue.trimmingCharacters(in: .whitespacesAndNewlines)

        customAddButton.isEnabled = false
        speechStatusLabel.stringValue = "正在核实音色 ID…"
        Task {
            defer { customAddButton.isEnabled = selectedProvider.supportsVoiceLookup }
            do {
                let environment = try await credentialResolver?.environment(
                    for: provider,
                    credential: credential
                )
                let receipt = try await SpeechService(client: client).addCustomVoice(
                    provider: provider,
                    voiceID: voiceID,
                    name: name.isEmpty ? nil : name,
                    environment: environment ?? nil
                )
                // CLI 已经把条目并进目录；这里再读一次（命中缓存，不联网）让下拉框跟上。
                await loadCatalog(for: provider, credential: credential, client: client)
                populateVoices(selecting: receipt.voiceID ?? voiceID)
                customVoiceField.stringValue = ""
                customNameField.stringValue = ""
                speechStatusLabel.stringValue =
                    "已加入 \(provider.displayName) 的音色 \(voiceID)。选好后点「应用」。"
                updateApplyButtonState()
                updateCustomVoiceControls()
            } catch let SpeechServiceError.commandFailed(error) {
                speechStatusLabel.stringValue = error.userFacingDescription
            } catch {
                speechStatusLabel.stringValue = error.localizedDescription
            }
        }
    }

    @objc private func removeCustomVoice() {
        guard let client = speechClient, let voiceID = selectedCustomVoiceID else { return }
        let provider = selectedProvider
        let credential = selectedCredential
        customRemoveButton.isEnabled = false
        Task {
            do {
                _ = try await SpeechService(client: client).removeCustomVoice(
                    provider: provider,
                    voiceID: voiceID
                )
                await loadCatalog(for: provider, credential: credential, client: client)
                speechStatusLabel.stringValue = "已移除自定义音色 \(voiceID)。"
                updateApplyButtonState()
                updateCustomVoiceControls()
            } catch let SpeechServiceError.commandFailed(error) {
                speechStatusLabel.stringValue = error.userFacingDescription
            } catch {
                speechStatusLabel.stringValue = error.localizedDescription
            }
        }
    }

    private func selectedVoiceID() -> String? {
        let index = voicePopup.indexOfSelectedItem
        guard index >= 0, index < catalogVoices.count else { return nil }
        return catalogVoices[index].voiceID
    }

    private func updateApplyButtonState() {
        // Nothing to commit when the pickers already match what is configured.
        applyButton.isEnabled = selectionDiffersFromConfiguredProfile
            && selectedVoiceID() != nil
    }

    private var selectionDiffersFromConfiguredProfile: Bool {
        guard let configured = configuredProfile else { return true }
        return configured.provider != selectedProvider
            || (selectedProvider.supportsCredentialSelection
                && configured.credential != selectedCredential)
            || configured.voiceID != selectedVoiceID()
    }

    private var configuredProfile: (
        provider: SpeechProviderOption,
        credential: SpeechProviderOption.Credential,
        voiceID: String?
    )? {
        guard let receipt = configuredProfileReceipt else { return nil }
        let provider = SpeechProviderOption.named(receipt.profile.provider) ?? .senseAudio
        let credential = receipt.credential
            .flatMap { SpeechProviderOption.Credential(rawValue: $0) }
            ?? provider.defaultCredential
        return (provider, credential, receipt.profile.voiceID)
    }

    private var configuredProfileReceipt: SpeechProfileReceipt? {
        get { cachedProfileReceipt }
        set { cachedProfileReceipt = newValue }
    }
    private var cachedProfileReceipt: SpeechProfileReceipt?

    /// Browse the selected channel without changing anything.
    private func refreshCatalog() {
        guard let client = speechClient else {
            speechStatusLabel.stringValue = "未找到 Rust 导出器，无法浏览音色。"
            return
        }
        // 捕获本次查询的渠道与计费方式：目录要联网，期间用户可能又换了一次选择。
        // 拿旧渠道的结果填新渠道的下拉框，会让「应用」把一个对目标渠道不存在的
        // 音色发过去，只能换回一句 voice_unavailable。
        let provider = selectedProvider
        let credential = selectedCredential
        speechStatusLabel.stringValue = "正在读取音色目录…"
        applyButton.isEnabled = false

        Task {
            await loadCatalog(for: provider, credential: credential, client: client)
            await refreshCredentialState()
        }
    }

    /// 拉一次目标渠道的目录并填进选择器；选择已变时丢弃这次结果。
    private func loadCatalog(
        for provider: SpeechProviderOption,
        credential: SpeechProviderOption.Credential,
        client: RustCLIClient
    ) async {
        do {
            let environment = try await credentialResolver?.environment(
                for: provider,
                credential: credential
            )
            let catalog = try await SpeechService(client: client)
                .voices(
                    provider: provider,
                    credential: credential,
                    environment: environment ?? nil
                )
            guard provider == selectedProvider, credential == selectedCredential else { return }
            catalogVoices = catalog.receipt.voices
            // Keep the committed voice selected when it exists in the new
            // catalog; otherwise fall back to the first entry.
            populateVoices(selecting: configuredProfileReceipt?.profile.voiceID)
            speechStatusLabel.stringValue = catalogVoices.isEmpty
                ? "\(provider.displayName) 未返回可用音色，请确认密钥与计费方式。"
                : "\(provider.displayName) 可用音色 \(catalogVoices.count) 个。"
            updateApplyButtonState()
        } catch let SpeechServiceError.commandFailed(error) {
            guard provider == selectedProvider, credential == selectedCredential else { return }
            catalogVoices = []
            populateVoices(selecting: nil)
            speechStatusLabel.stringValue = error.userFacingDescription
        } catch {
            guard provider == selectedProvider, credential == selectedCredential else { return }
            catalogVoices = []
            populateVoices(selecting: nil)
            speechStatusLabel.stringValue = error.localizedDescription
        }
    }

    private func populateVoices(selecting voiceID: String?) {
        voicePopup.removeAllItems()
        for voice in catalogVoices {
            let name = voice.voiceName ?? voice.voiceID
            let detail = voice.description.first
            let title = detail.map { "\(name)（\($0)）" } ?? name
            let item = NSMenuItem(title: title, action: nil, keyEquivalent: "")
            item.representedObject = voice.voiceID
            voicePopup.menu?.addItem(item)
        }
        if let voiceID,
           let index = catalogVoices.firstIndex(where: { $0.voiceID == voiceID }) {
            voicePopup.selectItem(at: index)
        } else if !catalogVoices.isEmpty {
            voicePopup.selectItem(at: 0)
        }
    }

    @objc private func applySelection() {
        guard let client = speechClient,
              let credentialResolver,
              let voiceID = selectedVoiceID() else { return }

        let provider = selectedProvider
        let credential = selectedCredential
        isApplying = true
        applyButton.isEnabled = false
        speechStatusLabel.stringValue = "正在应用…"

        Task {
            defer { isApplying = false }
            do {
                // Store the key under the *target* variable before committing,
                // otherwise the profile points at a channel whose key the app
                // has not saved yet.
                let typed = apiKeyField.stringValue
                if !typed.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty {
                    try await credentialResolver.store(typed, for: provider, credential: credential)
                    apiKeyField.stringValue = ""
                }
                // 目标渠道没有声调控制时，必须显式把它归零：CLI 会拒绝一个它做不到的
                // 参数，而错误信息对“我只是换了个渠道”的人来说很难理解。
                let pitchReset = !provider.supportsPitch
                    && (configuredProfileReceipt?.profile.pitch ?? 0) != 0
                let response = try await SpeechService(client: client).setProfile(
                    provider: provider,
                    credential: credential,
                    voiceID: voiceID,
                    apiKeyEnv: credential.environmentName(for: provider),
                    pitch: provider.supportsPitch ? nil : 0
                )
                configuredProfileReceipt = response.receipt
                let walletLabel = provider.supportsCredentialSelection
                    ? credential.displayName
                    : "单一 API Key"
                var status = "已切换到 \(provider.displayName)（\(walletLabel)），音色 \(voiceID)。"
                if pitchReset {
                    status += "\(provider.displayName) 没有声调控制，声调已归零。"
                }
                speechStatusLabel.stringValue = status
                await refreshCredentialState()
                updateApplyButtonState()
            } catch let SpeechServiceError.commandFailed(error) {
                speechStatusLabel.stringValue = error.userFacingDescription
            } catch {
                speechStatusLabel.stringValue = error.localizedDescription
            }
        }
    }

    /// Restores the pickers from the committed profile, then browses it.
    private func loadConfiguredProfile() async {
        guard let client = speechClient else { return }
        do {
            let response = try await SpeechService(client: client).profile()
            configuredProfileReceipt = response.receipt
            guard let provider = SpeechProviderOption.named(response.receipt.profile.provider) else {
                return
            }
            let credential = response.receipt.credential
                .flatMap { SpeechProviderOption.Credential(rawValue: $0) }
                ?? provider.defaultCredential
            selectProvider(provider)
            selectedCredential = credential
            credentialPopup.selectItem(
                at: provider.availableCredentials.firstIndex(of: credential) ?? 0
            )
            refreshCatalog()
        } catch {
            speechStatusLabel.stringValue = "读取当前语音配置失败：\(error.localizedDescription)"
        }
    }

    private static let verifiedChannelDescription = "SenseAudio（sensenova-tts-2.0）— 已测试"

    override func viewDidLoad() {
        super.viewDidLoad()
        updateCustomVoiceControls()
        Task {
            await loadConfiguredProfile()
            await refreshCredentialState()
            updateCustomVoiceControls()
        }
    }

    /// 当前选择对应的钥匙串条目是否已有密钥。
    ///
    /// 跟着选择器走而不是跟着已生效的配置走：用户正是在切换还没生效时，才需要知道
    /// 目标渠道的 key 到底存没存进去。
    private func refreshCredentialState() async {
        let name = selectedCredential.environmentName(for: selectedProvider)
        guard let credentialResolver else {
            apiKeyHintLabel.stringValue = "钥匙串条目：\(name)"
            return
        }
        let stored = await credentialResolver.hasStoredSecret(
            for: selectedProvider,
            credential: selectedCredential
        )
        apiKeyHintLabel.stringValue = stored
            ? "钥匙串条目 \(name) 已保存密钥。"
            : "钥匙串条目 \(name) 尚未保存密钥。"
    }

    @objc private func verifyCredential() {
        guard let client = speechClient, let credentialResolver else {
            speechStatusLabel.stringValue = "未找到 Rust 导出器，无法验证。"
            return
        }

        // 验证的是「当前选中的渠道与计费方式」，不是已经生效的那一个：用户正是在它
        // 还没生效时才需要把 key 存进来，存到已生效渠道的条目上永远配不成新渠道。
        let provider = selectedProvider
        let credential = selectedCredential
        verifyButton.isEnabled = false
        speechStatusLabel.stringValue =
            "正在验证 \(provider.displayName)（\(provider.supportsCredentialSelection ? credential.displayName : "单一 API Key")）…"

        Task {
            defer { verifyButton.isEnabled = true }
            do {
                let key = apiKeyField.stringValue
                if !key.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty {
                    try await credentialResolver.store(key, for: provider, credential: credential)
                    apiKeyField.stringValue = ""
                }
                let environment = try await credentialResolver.environment(
                    for: provider,
                    credential: credential
                )
                // 必须 `--refresh`：命中 24 小时缓存时 `voices` 根本不联网，「验证通过」
                // 就成了缓存有效，而不是密钥有效。
                let catalog = try await SpeechService(client: client).voices(
                    refresh: true,
                    provider: provider,
                    credential: credential,
                    environment: environment
                )
                guard provider == selectedProvider, credential == selectedCredential else { return }
                catalogVoices = catalog.receipt.voices
                populateVoices(selecting: configuredProfileReceipt?.profile.voiceID)
                speechStatusLabel.stringValue = catalogVoices.isEmpty
                    ? "凭据有效，但 \(provider.displayName) 未返回可用音色。"
                    : "凭据有效：\(provider.displayName) 可用音色 \(catalogVoices.count) 个。选择音色后点「应用」。"
                await refreshCredentialState()
                updateApplyButtonState()
            } catch let SpeechServiceError.commandFailed(error) {
                speechStatusLabel.stringValue = error.userFacingDescription
            } catch {
                speechStatusLabel.stringValue = error.localizedDescription
            }
        }
    }

    private func configureRefreshIntervalPopup() {
        refreshIntervalPopup.removeAllItems()
        for interval in RefreshInterval.allCases {
            refreshIntervalPopup.addItem(withTitle: interval.displayName)
            refreshIntervalPopup.lastItem?.tag = interval.rawValue
        }
        refreshIntervalPopup.selectItem(withTag: settingsStore.refreshInterval.rawValue)
        refreshIntervalPopup.target = self
        refreshIntervalPopup.action = #selector(refreshIntervalChanged)
    }

    @objc private func refreshIntervalChanged() {
        guard let item = refreshIntervalPopup.selectedItem,
              let interval = RefreshInterval(rawValue: item.tag) else {
            return
        }
        settingsStore.refreshInterval = interval
    }
}
