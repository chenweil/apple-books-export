import AppKit

final class SettingsViewController: NSViewController {
    private let settingsStore: AppSettingsStore
    private let refreshIntervalPopup = NSPopUpButton(frame: .zero, pullsDown: false)
    private let speechClient: RustCLIClient?
    private let credentialResolver: SpeechCredentialResolver?

    private let apiKeyField = NSSecureTextField(frame: .zero)
    private let speechStatusLabel = NSTextField(labelWithString: "")
    private let verifyButton = NSButton(frame: .zero)
    private let providerPopup = NSPopUpButton(frame: .zero, pullsDown: false)
    private let credentialPopup = NSPopUpButton(frame: .zero, pullsDown: false)
    private let voicePopup = NSPopUpButton(frame: .zero, pullsDown: false)
    private let applyButton = NSButton(frame: .zero)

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
        stack.addArrangedSubview(keyRow)
        stack.addArrangedSubview(speechStatusLabel)
        stack.addArrangedSubview(note)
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
            let item = NSMenuItem(title: credential.displayName, action: nil, keyEquivalent: "")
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
        speechStatusLabel.stringValue = "正在读取音色目录…"
        applyButton.isEnabled = false

        Task {
            do {
                let environment = try await credentialResolver?.environment(
                    for: selectedProvider,
                    credential: selectedCredential
                )
                let catalog = try await SpeechService(client: client)
                    .voices(provider: selectedProvider, environment: environment ?? nil)
                catalogVoices = catalog.receipt.voices
                // Keep the committed voice selected when it exists in the new
                // catalog; otherwise fall back to the first entry.
                populateVoices(selecting: configuredProfileReceipt?.profile.voiceID)
                speechStatusLabel.stringValue = catalogVoices.isEmpty
                    ? "\(selectedProvider.displayName) 未返回可用音色，请确认密钥与计费方式。"
                    : "\(selectedProvider.displayName) 可用音色 \(catalogVoices.count) 个。"
                updateApplyButtonState()
            } catch let SpeechServiceError.commandFailed(error) {
                catalogVoices = []
                populateVoices(selecting: nil)
                speechStatusLabel.stringValue = error.userFacingDescription
            } catch {
                catalogVoices = []
                populateVoices(selecting: nil)
                speechStatusLabel.stringValue = error.localizedDescription
            }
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
                let response = try await SpeechService(client: client).setProfile(
                    provider: provider,
                    credential: credential,
                    voiceID: voiceID,
                    apiKeyEnv: credential.environmentName(for: provider)
                )
                configuredProfileReceipt = response.receipt
                speechStatusLabel.stringValue = "已切换到 \(provider.displayName)（\(credential.displayName)），音色 \(voiceID)。"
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
        Task {
            await loadConfiguredProfile()
            await refreshCredentialState()
        }
    }

    private func refreshCredentialState() async {
        guard let credentialResolver else {
            speechStatusLabel.stringValue = ""
            return
        }
        let stored: Bool
        if speechClient != nil, let configured = configuredProfile {
            stored = await credentialResolver.hasStoredSecret(
                for: configured.provider,
                credential: configured.credential
            )
        } else {
            stored = await credentialResolver.hasStoredSecret()
        }
        speechStatusLabel.stringValue = stored ? "已保存密钥。" : "尚未保存密钥。"
    }

    @objc private func verifyCredential() {
        guard let client = speechClient, let credentialResolver else {
            speechStatusLabel.stringValue = "未找到 Rust 导出器，无法验证。"
            return
        }

        verifyButton.isEnabled = false
        speechStatusLabel.stringValue = "正在验证…"

        Task {
            defer { verifyButton.isEnabled = true }
            do {
                let key = apiKeyField.stringValue
                if !key.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty {
                    try await credentialResolver.store(key)
                    apiKeyField.stringValue = ""
                }
                // `speech voices` is the only free command that still
                // authenticates, so it is the only reliable probe: the CLI
                // reports the variable's name but never whether it is set.
                let catalog = try await SpeechService(
                    client: client,
                    credentialResolver: credentialResolver
                ).voices()
                speechStatusLabel.stringValue = catalog.receipt.stale
                    ? "凭据有效。音色目录已过期（取自 \(catalog.receipt.fetchedAt ?? "未知时间")），生成前会自动刷新。"
                    : "凭据有效，可用音色 \(catalog.receipt.voices.count) 个。"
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
