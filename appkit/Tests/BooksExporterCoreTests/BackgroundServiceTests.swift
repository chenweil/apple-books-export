import Foundation
import XCTest
@testable import BooksExporterCore

/// 记录一次调用的假 CLI。
private final class RecordingRunner: @unchecked Sendable {
    struct Call: Equatable {
        let arguments: [String]
        let environment: [String: String]?
    }

    private let lock = NSLock()
    private var stored: [Call] = []
    private var responses: [(stdout: String, stderr: String, status: Int32)] = []

    var calls: [Call] {
        lock.lock()
        defer { lock.unlock() }
        return stored
    }

    func enqueue(stdout: String, stderr: String = "", status: Int32 = 0) {
        lock.lock()
        defer { lock.unlock() }
        responses.append((stdout, stderr, status))
    }

    func runner() -> RustCLIClient.Runner {
        { [self] _, arguments, environment in
            lock.lock()
            stored.append(Call(arguments: arguments, environment: environment))
            let response = responses.isEmpty
                ? (stdout: "", stderr: "no response queued", status: 1)
                : responses.removeFirst()
            lock.unlock()
            return RustCLICommandResult(
                stdout: Data(response.stdout.utf8),
                stderr: Data(response.stderr.utf8),
                terminationStatus: response.status
            )
        }
    }
}

private final class MemoryKeychain: KeychainStoring {
    var secrets: [String: String] = [:]
    func secret(forKey name: String) throws -> String? { secrets[name] }
    func setSecret(_ value: String, forKey name: String) throws { secrets[name] = value }
    func removeSecret(forKey name: String) throws { secrets.removeValue(forKey: name) }
}

final class BackgroundServiceTests: XCTestCase {
    private func makeService(
        runner: RecordingRunner,
        keychain: MemoryKeychain = MemoryKeychain()
    ) -> BackgroundService {
        let client = RustCLIClient(
            executableURL: URL(fileURLWithPath: "/bin/true"),
            runner: runner.runner()
        )
        return BackgroundService(client: client, keychain: keychain)
    }

    private let listJSON = """
    {"schema_version":1,"store_root":"/tmp/backgrounds","backgrounds":[
      {"id":"12254c4031fa3222","title":"纸纹","provider":"modelscope","model":"MiniMax/MiniMax-H3-Image",
       "mode":"texture","prompt":"paper","size":"1536x2048","path":"/tmp/bg-12254c4031fa3222.png",
       "created_at":"2026-12-09T15:35:22Z","text_color":"#141414","scrim":0.0,"min_contrast":14.0,
       "meets_contract":true}
    ]}
    """

    func testListDecodesSnakeCaseFields() async throws {
        let runner = RecordingRunner()
        runner.enqueue(stdout: listJSON)
        let backgrounds = try await makeService(runner: runner).list()

        XCTAssertEqual(backgrounds.count, 1)
        let background = try XCTUnwrap(backgrounds.first)
        XCTAssertEqual(background.id, "12254c4031fa3222")
        XCTAssertEqual(background.textColor, "#141414")
        XCTAssertEqual(background.minContrast, 14.0)
        XCTAssertTrue(background.meetsContract)
        XCTAssertNil(background.revisedPrompt)
        XCTAssertEqual(runner.calls.first?.arguments, ["background", "list", "--json"])
        XCTAssertNil(runner.calls.first?.environment)
    }

    func testGenerateInjectsTheKeychainSecretIntoTheChildEnvironment() async throws {
        let runner = RecordingRunner()
        runner.enqueue(stdout: """
        {"schema_version":1,"receipt":{"operation":"background_generate",
         "background":{"id":"abcd1234abcd1234","title":"纸纹","provider":"modelscope",
           "model":"MiniMax/MiniMax-H3-Image","mode":"texture","prompt":"paper","size":"1536x2048",
           "path":"/tmp/bg-abcd1234abcd1234.png","created_at":"2026-12-09T15:35:22Z",
           "text_color":"#141414","scrim":0.0,"min_contrast":14.0,"meets_contract":true},
         "cached":false,"elapsed_ms":15300,"store_root":"/tmp/backgrounds"}}
        """)
        let keychain = MemoryKeychain()
        keychain.secrets[BackgroundService.modelScopeKeyName] = "ms-test-key"
        let service = makeService(runner: runner, keychain: keychain)

        let outcome = try await service.generate(
            prompt: "custom prompt",
            style: "paper",
            mode: "texture",
            provider: "modelscope",
            title: "纸纹"
        )

        XCTAssertFalse(outcome.cached)
        XCTAssertEqual(outcome.background.id, "abcd1234abcd1234")
        let call = try XCTUnwrap(runner.calls.first)
        XCTAssertEqual(call.arguments.first, "background")
        XCTAssertTrue(call.arguments.contains("--prompt"))
        XCTAssertTrue(call.arguments.contains("custom prompt"))
        XCTAssertTrue(call.arguments.contains("--title"))
        // 密钥只能走环境，不能出现在参数里（ps 可见）。
        XCTAssertFalse(call.arguments.contains { $0.contains("ms-test-key") })
        XCTAssertEqual(call.environment, ["MODELSCOPE_API_KEY": "ms-test-key"])
    }

    func testMiniMaxFallsBackToTheSpeechKeyName() async throws {
        let runner = RecordingRunner()
        runner.enqueue(stdout: """
        {"schema_version":1,"receipt":{"operation":"background_generate",
         "background":{"id":"abcd1234abcd1234","title":"t","provider":"minimax",
           "model":"MiniMax-H3-Image","mode":"texture","prompt":"p","size":"1536x2048",
           "path":"/tmp/bg.png","created_at":"2026-12-09T15:35:22Z",
           "text_color":"#141414","scrim":0.0,"min_contrast":9.0,"meets_contract":true},
         "cached":true,"elapsed_ms":0,"store_root":"/tmp/backgrounds"}}
        """)
        let keychain = MemoryKeychain()
        keychain.secrets[BackgroundService.miniMaxFallbackKeyName] = "sk-speech"
        let service = makeService(runner: runner, keychain: keychain)

        _ = try await service.generate(
            prompt: nil,
            style: "night",
            mode: "illustration",
            provider: "minimax",
            title: nil
        )

        let call = try XCTUnwrap(runner.calls.first)
        XCTAssertEqual(call.environment, ["MINIMAX_API_KEY": "sk-speech"])
        XCTAssertFalse(call.arguments.contains("--prompt"), "空提示词交给 CLI 用模板拼")
    }

    func testMissingKeyStillRunsSoTheCliCanExplainWhichVariableIsMissing() async throws {
        let runner = RecordingRunner()
        runner.enqueue(
            stdout: "",
            stderr: """
            {"schema_version":1,"error":{"code":"IMAGE_AUTH_FAILED","message":"缺少密钥环境变量 MODELSCOPE_API_KEY",
             "remediation":"在 Keychain 中保存 MODELSCOPE_API_KEY",
             "details":{"provider":"modelscope","reason":"missing_api_key","unknown_result":false,
                        "api_key_env":"MODELSCOPE_API_KEY"}}}
            """,
            status: 1
        )
        let service = makeService(runner: runner)

        do {
            _ = try await service.generate(
                prompt: nil,
                style: "paper",
                mode: "texture",
                provider: "modelscope",
                title: nil
            )
            XCTFail("缺密钥应失败")
        } catch let error as BackgroundServiceError {
            XCTAssertEqual(error.errorDescription?.contains("IMAGE_AUTH_FAILED"), true)
            XCTAssertEqual(error.recoverySuggestion?.contains("Keychain"), true)
            XCTAssertFalse(error.isUnknownResult)
        }
    }

    func testAnUnknownResultIsFlaggedSoTheUiDoesNotInviteARetry() {
        let result = RustCLICommandResult.failure(
            status: 1,
            stderr: """
            {"schema_version":1,"error":{"code":"IMAGE_TIMEOUT","message":"等待超时（180 秒）",
             "remediation":"不要立即重试","details":{"provider":"modelscope","reason":"timeout","unknown_result":true}}}
            """
        )
        let error = BackgroundService.parseFailure(result)
        XCTAssertTrue(error.isUnknownResult)
        XCTAssertEqual(error.recoverySuggestion, "不要立即重试")
    }

    func testHasCredentialReportsPresenceOnly() async {
        let keychain = MemoryKeychain()
        keychain.secrets[BackgroundService.modelScopeKeyName] = "ms-key"
        let service = makeService(runner: RecordingRunner(), keychain: keychain)

        let hasModelScope = await service.hasCredential(for: "modelscope")
        let hasMiniMax = await service.hasCredential(for: "minimax")
        XCTAssertTrue(hasModelScope)
        XCTAssertFalse(hasMiniMax)
    }
}
