import Foundation

/// The speech channels this app can drive, and the credential kinds one of
/// them offers.
///
/// This mirrors the Rust registry rather than inventing its own list. The CLI
/// is the authority on which providers exist and on what the default key
/// variable is called; keeping a second copy here is the same duplication the
/// provider seam exists to prevent. The mapping is written out because the app
/// needs it *before* any command runs -- to look up the right Keychain entry
/// for a channel the user has not switched to yet.
enum SpeechProviderOption: String, CaseIterable {
    case senseAudio = "senseaudio"
    case miniMax = "minimax"
    case fishAudio = "fishaudio"

    /// Stable name used on the command line and in the config file.
    var identifier: String { rawValue }

    var displayName: String {
        switch self {
        case .senseAudio: return "SenseAudio"
        case .miniMax: return "MiniMax"
        case .fishAudio: return "Fish Audio"
        }
    }

    /// Default synthesis model for this channel.
    var defaultModel: String {
        switch self {
        case .senseAudio: return "sensenova-tts-2.0"
        case .miniMax: return "speech-2.8-hd"
        // 免费档与 s3-pro 是同一个模型，没有充值也能跑通。
        case .fishAudio: return "s3-pro-free"
        }
    }

    /// The default voice, subject to being checked against the live catalog
    /// before it is trusted -- a default that the account cannot use is a
    /// starting point, not a promise.
    var defaultVoiceID: String {
        switch self {
        case .senseAudio: return "male_0004_a"
        case .miniMax: return "male-qn-qingse"
        case .fishAudio: return "9a9cf47702da476aa4629e2506d4a857"
        }
    }

    /// Whether the channel lets the user choose between a pay-as-you-go key
    /// and a subscription key.
    ///
    /// True only for MiniMax. The two credential kinds are the same Bearer
    /// header to the provider -- they differ in which wallet gets charged --
    /// so a channel with one wallet must not offer the choice.
    var supportsCredentialSelection: Bool {
        self == .miniMax
    }

    /// Whether the channel accepts a pitch parameter at all.
    ///
    /// Fish Audio's TTS contract has none. The picker is disabled rather than
    /// left live: a slider that changes nothing is a promise the channel does
    /// not keep, and the CLI refuses a non-zero pitch for that channel anyway.
    var supportsPitch: Bool {
        self != .fishAudio
    }

    /// Whether the channel can confirm a single voice id handed to it.
    ///
    /// Only Fish Audio exposes `GET /model/{id}`. A channel that cannot answer
    /// "does this id exist" must not accept a hand-typed one: the mistake would
    /// only surface at generation time, after the request was billed.
    var supportsVoiceLookup: Bool {
        self == .fishAudio
    }

    /// Credential kinds, as the command line spells them.
    enum Credential: String, CaseIterable {
        case apiPoints = "api_points"
        case subscription

        var displayName: String {
            switch self {
            case .apiPoints: return "按量计费 API Key（API 积分）"
            case .subscription: return "订阅 Key（M Plan 套餐与积分）"
            }
        }

        /// Name of the environment variable the CLI reads for this credential.
        ///
        /// These must stay identical to `SpeechProvider::default_credential` /
        /// `CredentialKind::default_api_key_env` on the Rust side: a mismatch
        /// shows up only as an unexplained `SPEECH_AUTH_FAILED`.
        func environmentName(for provider: SpeechProviderOption) -> String {
            switch provider {
            case .senseAudio: return "SENSEAUDIO_API_KEY"
            case .miniMax:
                return self == .subscription ? "MINIMAX_SUBSCRIPTION_KEY" : "MINIMAX_API_KEY"
            case .fishAudio: return "FISH_API_KEY"
            }
        }
    }

    /// The credential the channel uses unless the user says otherwise.
    var defaultCredential: Credential { .apiPoints }

    static func named(_ raw: String) -> SpeechProviderOption? {
        SpeechProviderOption(rawValue: raw.trimmingCharacters(in: .whitespacesAndNewlines).lowercased())
    }

    /// The credential kinds offered in the UI for this channel.
    var availableCredentials: [Credential] {
        supportsCredentialSelection ? Credential.allCases : [defaultCredential]
    }
}
