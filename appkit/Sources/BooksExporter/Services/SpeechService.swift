import Foundation

/// Resolves the environment the speech commands run with.
///
/// The split matters and is the whole reason this type exists. The Rust side
/// knows the *name* of the variable to read -- `speech profile show --json`
/// returns `api_key_env`, currently `SENSEAUDIO_API_KEY` -- and knows nothing
/// about where the value comes from. The value lives in the Keychain, because
/// ADR 0007 keeps secrets out of the config file entirely. Neither side holds
/// both halves, so the app is the only place they can be joined.
///
/// An actor rather than a lock: the cached name is filled by an `await`, and
/// taking an `NSLock` on either side of a suspension point is both a Swift 6
/// error and a way to interleave two profile lookups.
actor SpeechCredentialResolver {
    private let client: RustCLIClient
    private let keychain: KeychainStoring

    /// Used only when the CLI has not yet told us the variable name. A wrong
    /// guess produces a `SPEECH_AUTH_FAILED` naming the right variable, so the
    /// failure is legible rather than mysterious.
    static let defaultEnvironmentName = "SENSEAUDIO_API_KEY"

    init(client: RustCLIClient, keychain: KeychainStoring) {
        self.client = client
        self.keychain = keychain
    }

    /// The key for a channel and wallet other than the configured ones.
    ///
    /// Needed when previewing a channel the user is considering: the variable
    /// is derivable from the pair, so there is no reason to wait for the CLI to
    /// be pointed at it first. Returns nil when nothing is stored, which leaves
    /// the decision to the CLI and its `SPEECH_AUTH_FAILED` remediation.
    func environment(
        for provider: SpeechProviderOption,
        credential: SpeechProviderOption.Credential
    ) async throws -> [String: String]? {
        let name = credential.environmentName(for: provider)
        guard let value = try keychain.secret(forKey: name), !value.isEmpty else {
            return nil
        }
        return [name: value]
    }

    /// Whether a key exists for a channel and wallet that is not the configured
    /// one. Reports presence only, never a length.
    func hasStoredSecret(
        for provider: SpeechProviderOption,
        credential: SpeechProviderOption.Credential
    ) async -> Bool {
        let name = credential.environmentName(for: provider)
        guard let value = try? keychain.secret(forKey: name) else { return false }
        return !value.isEmpty
    }

    /// Stores a key under the exact variable name a channel and wallet use.
    func store(
        _ value: String,
        for provider: SpeechProviderOption,
        credential: SpeechProviderOption.Credential
    ) async throws {
        let name = credential.environmentName(for: provider)
        let trimmed = value.trimmingCharacters(in: .whitespacesAndNewlines)
        if trimmed.isEmpty {
            try keychain.removeSecret(forKey: name)
        } else {
            try keychain.setSecret(trimmed, forKey: name)
        }
    }

    /// The name of the environment variable the CLI will read.
    ///
    /// Read fresh on every call instead of cached. The profile changes while
    /// the app runs -- the settings window switches channel and wallet -- and a
    /// cached name would keep handing the previous channel's secret to the new
    /// one, producing a 401 that names the variable the user just filled in
    /// correctly. `profile show` is a local read, never a network call.
    func environmentName() async throws -> String {
        // `profile show` never needs a credential, so this works on a fresh
        // install and is the only way to learn the real name.
        let response = try await SpeechService(client: client).profile()
        return response.receipt.apiKeyEnv ?? Self.defaultEnvironmentName
    }

    /// The environment to launch speech commands with, or nil when no key is
    /// stored -- in which case the CLI still runs and reports
    /// `SPEECH_AUTH_FAILED` with a remediation naming the variable, instead of
    /// the app guessing or pre-empting that message.
    func environment() async throws -> [String: String]? {
        let name = try await environmentName()
        guard let value = try keychain.secret(forKey: name), !value.isEmpty else {
            return nil
        }
        return [name: value]
    }

    func store(_ value: String) async throws {
        let name = try await environmentName()
        let trimmed = value.trimmingCharacters(in: .whitespacesAndNewlines)
        if trimmed.isEmpty {
            try keychain.removeSecret(forKey: name)
        } else {
            try keychain.setSecret(trimmed, forKey: name)
        }
    }

    func clear() async throws {
        let name = try await environmentName()
        try keychain.removeSecret(forKey: name)
    }

    /// Whether a key is stored. Reports presence only -- never the value, and
    /// never a length, which would be a slow oracle.
    func hasStoredSecret() async -> Bool {
        guard let name = try? await environmentName() else { return false }
        guard let value = try? keychain.secret(forKey: name) else { return false }
        return !value.isEmpty
    }
}

/// AppKit's typed access to the speech command family.
///
/// This is a thin, faithful pass-through. It does not decide voices, does not
/// pick a fallback, and does not retry: those are product decisions that
/// ADR 0007 puts in the GUI layer, and the CLI already encodes the rules this
/// type only surfaces.
struct SpeechService {
    let client: RustCLIClient
    private let credentialResolver: SpeechCredentialResolver?

    init(client: RustCLIClient, credentialResolver: SpeechCredentialResolver? = nil) {
        self.client = client
        self.credentialResolver = credentialResolver
    }

    private static let supportedSchemaVersion = 1

    private func environment() async throws -> [String: String]? {
        guard let credentialResolver else { return nil }
        return try await credentialResolver.environment()
    }

    /// Run one speech command and return its receipt.
    ///
    /// Both streams are consulted, because the contract puts success JSON on
    /// stdout and failure JSON on stderr. An empty stdout is treated as a
    /// malformed response rather than as an empty result.
    /// Copies a verified clip into the book's export directory and refreshes the
    /// Speech Export Manifest.
    ///
    /// Not credentialed, and not because the key is optional: ADR 0007 makes
    /// every export path local -- `provider_called` is always false and the
    /// receipt says so, so a client can assert it rather than assume it. The
    /// directory is the book's export root, not the audio folder inside it;
    /// that is the CLI's parameter contract and the panel passes it through
    /// unchanged.
    func export(
        clipID: String,
        to exportRoot: String,
        overwrite: Bool = false
    ) async throws -> SpeechExportReceipt {
        var arguments = [
            "speech", "export", "--json",
            "--clip-id", clipID,
            "--output", exportRoot,
        ]
        if overwrite { arguments.append("--overwrite") }
        let result = try await receipt(
            SpeechExportResponse.self,
            arguments: arguments,
            credentialed: false
        )
        // The contract states this is always false. Asserting it costs nothing
        // and turns a contract change into a visible failure rather than a
        // surprise bill.
        guard !result.receipt.providerCalled else {
            throw SpeechServiceError.malformedResponse(
                "speech export 报告联系了语音供应商，导出路径不应联网"
            )
        }
        return result.receipt
    }

    private func receipt<Response: Decodable>(
        _ type: Response.Type,
        arguments: [String],
        credentialed: Bool
    ) async throws -> Response {
        let environment = credentialed ? try await environment() : nil
        return try await receipt(type, arguments: arguments, environment: environment)
    }

    /// `environment` is passed in rather than resolved here because one command
    /// has to run with the key of a channel other than the configured one;
    /// everything else goes through `credentialed`, which reads the configured
    /// variable and only that one.
    private func receipt<Response: Decodable>(
        _ type: Response.Type,
        arguments: [String],
        environment: [String: String]?
    ) async throws -> Response {
        let result = try await client.execute(arguments: arguments, environment: environment)

        guard result.terminationStatus == 0 else {
            throw SpeechServiceError.commandFailed(try parseSpeechError(from: result.stderr))
        }
        return try decode(type, from: result.stdout)
    }

    /// The one place speech failures are turned into a value. Kept separate
    /// from `RustCLIClient.parseCommandError` because speech errors carry
    /// `details`, and a non-JSON stderr must still produce a usable error
    /// rather than a decode message about a missing `code`.
    private func parseSpeechError(from stderr: Data) throws -> SpeechError {
        guard !stderr.isEmpty else {
            return SpeechError(
                code: "BACKEND_UNAVAILABLE",
                message: "语音命令以非零状态退出，但没有返回错误信息。",
                remediation: "检查 bundled Rust binary 与 Apple Books 权限后重试。",
                details: nil
            )
        }

        do {
            let response = try JSONDecoder().decode(SpeechErrorResponse.self, from: stderr)
            return SpeechError(
                code: response.error.code,
                message: response.error.message,
                remediation: response.error.remediation,
                details: response.error.details
            )
        } catch {
            let text = String(data: stderr, encoding: .utf8)?
                .trimmingCharacters(in: .whitespacesAndNewlines) ?? ""
            return SpeechError(
                code: "BACKEND_UNAVAILABLE",
                message: text.isEmpty ? "语音命令返回了无法解析的错误。" : text,
                remediation: "检查 bundled Rust binary 与 Apple Books 权限后重试。",
                details: nil
            )
        }
    }

    /// The voice catalog. This is the only speech command besides `generate`
    /// that touches the network, and it is free.
    ///
    /// `provider` looks up a channel the user has not switched to yet. That is
    /// not a convenience: `profile set` refuses a voice the target channel does
    /// not offer, so without this there is no way to see what the other
    /// channel has before committing to it.
    func voices(
        refresh: Bool = false,
        provider: SpeechProviderOption? = nil,
        credential: SpeechProviderOption.Credential? = nil,
        environment: [String: String]? = nil
    ) async throws -> VoiceCatalogResponse {
        var arguments = ["speech", "voices", "--json"]
        if refresh {
            arguments.append("--refresh")
        }
        if let provider {
            arguments.append(contentsOf: ["--provider", provider.identifier])
            // 订阅 Key 与按量 Key 存在不同的环境变量里，而 `--provider` 只覆盖渠道、
            // 默认按按量计费取密钥名。不带计费方式，订阅 Key 会被当成按量 Key 发出去，
            // 得到一个指向正确变量名的 401。SenseAudio 只有一个钱包，CLI 会显式拒绝
            // 任何 `--credential`，所以只在支持凭证选择的渠道上追加。
            if let credential, provider.supportsCredentialSelection {
                arguments.append(contentsOf: ["--credential", credential.rawValue])
            }
        }
        // Browsing another channel must use that channel's key, never the
        // configured one: sending SENSEAUDIO_API_KEY to a different provider
        // would fail with a 401 that names the wrong variable. Only a call
        // without an override falls back to the configured credential.
        let resolved: [String: String]?
        if provider == nil {
            resolved = try await self.environment()
        } else {
            resolved = environment
        }
        return try await receipt(
            VoiceCatalogResponse.self,
            arguments: arguments,
            environment: resolved
        )
    }

    /// 本机自定义音色列表。不联网，也不创建文件。
    func customVoices(provider: SpeechProviderOption) async throws -> CustomVoiceReceipt {
        try await receipt(
            CustomVoiceResponse.self,
            arguments: [
                "speech", "voice", "list", "--json",
                "--provider", provider.identifier,
            ],
            credentialed: false
        ).receipt
    }

    /// 按 ID 加入一个自定义音色。渠道会先核实这个 ID 真的存在且可以合成。
    func addCustomVoice(
        provider: SpeechProviderOption,
        voiceID: String,
        name: String?,
        environment: [String: String]?
    ) async throws -> CustomVoiceReceipt {
        var arguments = [
            "speech", "voice", "add", voiceID, "--json",
            "--provider", provider.identifier,
        ]
        if let name, !name.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty {
            arguments.append(contentsOf: ["--name", name])
        }
        // The key is the one for the *target* channel, not for whichever channel is
        // currently configured: adding a voice to a channel you are still setting up
        // must not read the other channel's secret.
        return try await receipt(
            CustomVoiceResponse.self,
            arguments: arguments,
            environment: environment
        ).receipt
    }

    /// 移除一个自定义音色。幂等，不联网。
    func removeCustomVoice(
        provider: SpeechProviderOption,
        voiceID: String
    ) async throws -> CustomVoiceReceipt {
        try await receipt(
            CustomVoiceResponse.self,
            arguments: [
                "speech", "voice", "remove", voiceID, "--json",
                "--provider", provider.identifier,
            ],
            credentialed: false
        ).receipt
    }

    /// Commits a channel, credential and voice selection.
    ///
    /// The voice is mandatory because the CLI will not accept a profile whose
    /// voice the chosen channel has never heard of. Passing the key variable
    /// explicitly keeps the config honest: the app looked that name up from
    /// its own provider table, and letting the CLI re-derive it would hide a
    /// disagreement between the two.
    func setProfile(
        provider: SpeechProviderOption,
        credential: SpeechProviderOption.Credential,
        voiceID: String,
        apiKeyEnv: String? = nil,
        pitch: Int? = nil
    ) async throws -> SpeechProfileResponse {
        var arguments = [
            "speech", "profile", "set", "--json",
            "--provider", provider.identifier,
            "--voice-id", voiceID,
        ]
        if provider.supportsCredentialSelection {
            arguments.append(contentsOf: ["--credential", credential.rawValue])
        }
        if let pitch {
            arguments.append(contentsOf: ["--pitch", String(pitch)])
        }
        if let apiKeyEnv {
            arguments.append(contentsOf: ["--api-key-env", apiKeyEnv])
        }
        return try await receipt(
            SpeechProfileResponse.self,
            arguments: arguments,
            credentialed: false
        )
    }

    /// The stored Voice Profile. Never needs a credential, so it is also the
    /// probe for whether the CLI is reachable at all.
    func profile() async throws -> SpeechProfileResponse {
        try await receipt(
            SpeechProfileResponse.self,
            arguments: ["speech", "profile", "show", "--json"],
            credentialed: false
        )
    }

    /// Generates and caches one Speech Clip.
    ///
    /// This is the one billed operation. `parameters` map onto the CLI's
    /// override flags; passing a different voice or tone yields a different
    /// `clip_id` and therefore a separate charge rather than a re-render, so
    /// callers show the resolved parameters before calling.
    func generate(
        assetID: String,
        annotationID: String,
        contentKind: String,
        voiceID: String? = nil,
        speed: Double? = nil,
        volume: Double? = nil,
        pitch: Int? = nil,
        regenerate: Bool = false,
        exportRoot: String? = nil
    ) async throws -> SpeechGenerateResponse {
        var arguments = [
            "speech", "generate", "--json",
            "--asset-id", assetID,
            "--annotation-id", annotationID,
            "--content", contentKind
        ]
        if let voiceID { arguments.append(contentsOf: ["--voice-id", voiceID]) }
        if let speed { arguments.append(contentsOf: ["--speed", Self.format(speed)]) }
        if let volume { arguments.append(contentsOf: ["--volume", Self.format(volume)]) }
        if let pitch { arguments.append(contentsOf: ["--pitch", String(pitch)]) }
        if regenerate { arguments.append("--regenerate") }
        if let exportRoot { arguments.append(contentsOf: ["--export-root", exportRoot]) }

        return try await receipt(
            SpeechGenerateResponse.self,
            arguments: arguments,
            credentialed: true
        )
    }

    /// The read-only cache view: every clip on this machine, with the identity
    /// the panel needs to answer "has this annotation been generated before".
    ///
    /// Not credentialed, and the `cache status` command is not a network path
    /// at all -- the contract states zero provider calls. That matters for the
    /// panel: listing what already exists must work before a key is configured
    /// and without spending anything.
    func cacheStatus() async throws -> [SpeechCacheEntry] {
        let result = try await receipt(
            SpeechCacheStatusResponse.self,
            arguments: ["speech", "cache", "status", "--json"],
            credentialed: false
        )
        return result.receipt.entries
    }

    /// Resolves a clip to a verified audio path. Does not play: the machine
    /// entry point is contractually silent and `played` is always false.
    func play(clipID: String, exportRoot: String? = nil) async throws -> SpeechPlayReceipt {
        var arguments = ["speech", "play", "--json", "--clip-id", clipID]
        if let exportRoot { arguments.append(contentsOf: ["--export-root", exportRoot]) }
        let result = try await receipt(
            SpeechPlayResponse.self,
            arguments: arguments,
            credentialed: false
        )
        guard !result.receipt.played else {
            // A machine-mode receipt that claims to have played audio would mean
            // the contract changed under us. Refusing is safer than silently
            // starting a second playback path.
            throw SpeechServiceError.malformedResponse(
                "speech play --json 报告了已播放，机器模式不应发声"
            )
        }
        return result.receipt
    }

    private func decode<Response: Decodable>(_ type: Response.Type, from data: Data) throws -> Response {
        guard !data.isEmpty else {
            throw SpeechServiceError.emptyResponse
        }

        do {
            let envelope = try JSONDecoder().decode(SpeechEnvelopeProbe.self, from: data)
            guard envelope.schemaVersion == Self.supportedSchemaVersion else {
                throw SpeechServiceError.unsupportedSchemaVersion(envelope.schemaVersion)
            }
            guard envelope.hasReceipt, !envelope.hasError else {
                throw SpeechServiceError.malformedResponse(
                    envelope.hasError
                        ? "speech 命令返回了错误信封但退出码为 0"
                        : "speech 命令返回了成功信封但退出码非 0"
                )
            }
            return try JSONDecoder().decode(Response.self, from: data)
        } catch let error as SpeechServiceError {
            throw error
        } catch {
            throw SpeechServiceError.malformedResponse(error.localizedDescription)
        }
    }

    /// Numbers go out in the CLI's own accepted form: at most two decimals, no
    /// exponent, no locale separator. `1,5` is rejected by the CLI as a profile
    /// error, which is a far worse report than never sending it.
    private static func format(_ value: Double) -> String {
        var text = String(format: "%.2f", value)
        while text.hasSuffix("0") { text.removeLast() }
        if text.hasSuffix(".") { text.removeLast() }
        return text
    }
}

enum SpeechServiceError: LocalizedError, Equatable {
    case emptyResponse
    case malformedResponse(String)
    case unsupportedSchemaVersion(Int)
    case commandFailed(SpeechError)

    var errorDescription: String? {
        switch self {
        case .emptyResponse:
            return "语音命令没有返回内容"
        case .malformedResponse(let details):
            return "语音命令返回了无法解析的机器响应：\(details)"
        case .unsupportedSchemaVersion(let version):
            return "语音机器协议版本 \(version) 不受支持"
        case .commandFailed(let error):
            return error.userFacingDescription
        }
    }
}
