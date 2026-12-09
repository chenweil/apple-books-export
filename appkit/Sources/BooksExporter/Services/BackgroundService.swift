import Foundation

/// 背景生成的稳定失败。
///
/// `unknownResult` 单独拎出来，是因为两个图片接口都不幂等：超时之后供应商可能已经出图
/// 并计费。UI 必须把这种情况说成「结果未知」，不能诱导用户立刻再点一次。
struct BackgroundProviderError: Equatable, Sendable {
    let code: String
    let message: String
    let remediation: String?
    let unknownResult: Bool
}

enum BackgroundServiceError: LocalizedError, Equatable {
    case cli(message: String)
    case invalidResponse(String)
    case provider(BackgroundProviderError)

    var errorDescription: String? {
        switch self {
        case .cli(let message):
            return message
        case .invalidResponse(let message):
            return "背景命令返回了无效的机器响应：\(message)"
        case .provider(let error):
            return "\(error.code) \(error.message)"
        }
    }

    var recoverySuggestion: String? {
        switch self {
        case .cli:
            return nil
        case .invalidResponse:
            return "确认随包的 apple-books-exporter 二进制与本应用版本一致。"
        case .provider(let error):
            return error.remediation
        }
    }

    /// 结果未知（可能已经计费）——调用方不能把它当成「可以安全重试」。
    var isUnknownResult: Bool {
        if case .provider(let error) = self {
            return error.unknownResult
        }
        return false
    }
}

/// 背景生成与背景库的 Swift 侧入口。
///
/// 与语音同一套分工：这里只负责「把 Keychain 里的密钥放进子进程环境、解析 Machine
/// JSON」，图片生成、缓存、可读性测量全在 Rust 侧。
actor BackgroundService {
    /// 魔搭访问令牌的变量名。
    static let modelScopeKeyName = "MODELSCOPE_API_KEY"
    /// MiniMax 图片生成的专用变量名。
    static let miniMaxKeyName = "MINIMAX_IMAGE_API_KEY"
    /// 图片专用密钥缺失时退回的语音密钥名（与 Rust 侧一致）。
    static let miniMaxFallbackKeyName = "MINIMAX_API_KEY"

    private let client: RustCLIClient
    private let keychain: KeychainStoring

    init(client: RustCLIClient, keychain: KeychainStoring = KeychainStore()) {
        self.client = client
        self.keychain = keychain
    }

    /// 本地背景库。
    func list() async throws -> [GeneratedBackground] {
        let result = try await run(["background", "list", "--json"], environment: nil)
        return try decode(BackgroundListEnvelope.self, from: result).backgrounds
    }

    /// 只拼提示词，不联网、不计费。
    func suggestPrompt(style: String, mode: String, subject: String?) async throws -> String {
        var arguments = ["background", "prompt", "--style", style, "--mode", mode, "--json"]
        if let subject, !subject.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty {
            arguments += ["--subject", subject]
        }
        let result = try await run(arguments, environment: nil)
        return try decode(BackgroundPromptEnvelope.self, from: result).prompt
    }

    /// 生成一条背景。
    ///
    /// 同一句提示词再次生成会命中 Rust 侧缓存：不发请求、不计费，`cached` 为 true。
    func generate(
        prompt: String?,
        style: String,
        mode: String,
        provider: String,
        title: String?
    ) async throws -> (background: GeneratedBackground, cached: Bool) {
        var arguments = [
            "background", "generate",
            "--style", style,
            "--mode", mode,
            "--provider", provider,
            "--json",
        ]
        if let prompt, !prompt.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty {
            arguments += ["--prompt", prompt]
        }
        if let title, !title.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty {
            arguments += ["--title", title]
        }
        let environment = try credentialEnvironment(for: provider)
        let result = try await run(arguments, environment: environment)
        let envelope = try decode(BackgroundGenerateEnvelope.self, from: result)
        return (envelope.receipt.background, envelope.receipt.cached)
    }

    /// 改名。
    func rename(id: String, title: String) async throws -> GeneratedBackground {
        let result = try await run(
            ["background", "rename", id, title, "--json"],
            environment: nil
        )
        return try decodeEntry(from: result)
    }

    /// 删除（索引与 PNG）。
    func delete(id: String) async throws {
        _ = try await run(["background", "delete", id, "--json"], environment: nil)
    }

    /// 按当前算法重算可读性。只读本地 PNG，不联网、不计费。
    func reanalyze(id: String) async throws -> GeneratedBackground {
        let result = try await run(
            ["background", "reanalyze", id, "--json"],
            environment: nil
        )
        return try decodeEntry(from: result)
    }

    /// 某个通道是否已存密钥。只报告有无，不返回长度。
    func hasCredential(for provider: String) -> Bool {
        credentialNames(for: provider).contains { name in
            guard let value = try? keychain.secret(forKey: name) else { return false }
            return !value.isEmpty
        }
    }

    /// 把密钥放进子进程环境；没有密钥时返回 nil，让 CLI 报 `IMAGE_AUTH_FAILED`
    /// 并带上变量名与 remediation。
    private func credentialEnvironment(for provider: String) throws -> [String: String]? {
        for name in credentialNames(for: provider) {
            if let value = try keychain.secret(forKey: name), !value.isEmpty {
                return [name: value]
            }
        }
        return nil
    }

    private func credentialNames(for provider: String) -> [String] {
        switch provider {
        case "minimax":
            return [Self.miniMaxKeyName, Self.miniMaxFallbackKeyName]
        default:
            return [Self.modelScopeKeyName]
        }
    }

    private func run(_ arguments: [String], environment: [String: String]?) async throws -> RustCLICommandResult {
        let result: RustCLICommandResult
        do {
            result = try await client.execute(arguments: arguments, environment: environment)
        } catch let error as RustCLIError {
            throw BackgroundServiceError.cli(message: error.userFacingDescription)
        }
        guard result.terminationStatus == 0 else {
            throw Self.parseFailure(result)
        }
        return result
    }

    private func decode<T: Decodable>(_ type: T.Type, from result: RustCLICommandResult) throws -> T {
        do {
            return try JSONDecoder().decode(type, from: result.stdout)
        } catch {
            throw BackgroundServiceError.invalidResponse(error.localizedDescription)
        }
    }

    /// `rename`/`delete`/`reanalyze` 共用同一个信封。
    private func decodeEntry(from result: RustCLICommandResult) throws -> GeneratedBackground {
        struct Envelope: Decodable {
            struct Receipt: Decodable {
                let background: GeneratedBackground
            }
            let schemaVersion: Int
            let receipt: Receipt

            enum CodingKeys: String, CodingKey {
                case schemaVersion = "schema_version"
                case receipt
            }
        }
        return try decode(Envelope.self, from: result).receipt.background
    }

    /// 失败信封 → 稳定错误。解析不出来时退回原始 stderr，而不是吞掉。
    static func parseFailure(_ result: RustCLICommandResult) -> BackgroundServiceError {
        if let envelope = try? JSONDecoder().decode(BackgroundErrorEnvelope.self, from: result.stderr) {
            return .provider(
                BackgroundProviderError(
                    code: envelope.error.code,
                    message: envelope.error.message,
                    remediation: envelope.error.remediation,
                    unknownResult: envelope.error.details?.unknownResult ?? false
                )
            )
        }
        let text = String(data: result.stderr, encoding: .utf8)?
            .trimmingCharacters(in: .whitespacesAndNewlines) ?? ""
        return .cli(message: text.isEmpty ? "背景命令失败（退出码 \(result.terminationStatus)）" : text)
    }
}
