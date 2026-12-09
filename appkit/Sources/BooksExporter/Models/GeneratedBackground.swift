import AppKit
import Foundation

/// 一条自定义背景，对应 Rust 侧 `background` 子命令返回的 `BackgroundDto`。
///
/// 背景图本身由 CLI 生成并测量可读性；AppKit 只负责挑选、预览与渲染。文字色与蒙层是
/// 生成时算好的结论，这里不再重算——预览与导出必须用同一份参数，否则编辑器里读得清的
/// 文字导出后可能读不清。
public struct GeneratedBackground: Equatable, Decodable, Identifiable {
    /// 内容寻址 ID（16 位十六进制）。
    public let id: String
    /// 展示名，可改。
    public let title: String
    /// 通道标识：`modelscope` 或 `minimax`。
    public let provider: String
    /// 供应商模型 ID。
    public let model: String
    /// 用法模式：`texture` 或 `illustration`。
    public let mode: String
    /// 实际发出的提示词。
    public let prompt: String
    /// 供应商的提示词增强结果。
    public let revisedPrompt: String?
    /// 请求尺寸。
    public let size: String
    /// 图片绝对路径。
    public let path: String
    /// 创建时间（RFC 3339）。
    public let createdAt: String
    /// 建议文字色，`#RRGGBB`。
    public let textColor: String
    /// 建议蒙层不透明度。
    public let scrim: Double
    /// 套用建议后最差安全区对比度。
    public let minContrast: Double
    /// 是否达到 4.5 阈值。
    public let meetsContract: Bool
    /// 供应商请求 ID。
    public let requestID: String?

    enum CodingKeys: String, CodingKey {
        case id
        case title
        case provider
        case model
        case mode
        case prompt
        case size
        case path
        case scrim
        case revisedPrompt = "revised_prompt"
        case createdAt = "created_at"
        case textColor = "text_color"
        case minContrast = "min_contrast"
        case meetsContract = "meets_contract"
        case requestID = "request_id"
    }

    /// 蒙层是否重到会明显洗掉画面。
    ///
    /// 与 Rust 侧 `analyze::HEAVY_SCRIM` 保持一致：0.35 以内还能看出图片本身。
    public var isHeavyScrim: Bool {
        scrim > 0.35
    }

    /// 图片文件位置。
    public var imageURL: URL {
        URL(fileURLWithPath: path)
    }

    /// 通道与模式的短描述，用于列表副标题。
    public var subtitle: String {
        let channel: String
        switch provider {
        case "modelscope": channel = "魔搭"
        case "minimax": channel = "MiniMax"
        default: channel = provider
        }
        let modeName = mode == "illustration" ? "插画" : "纹理"
        return "\(channel) · \(modeName)"
    }

    /// 生成时测出的文字色；解析失败回落到近黑，宁可偏暗也不让文字消失。
    public var shareCardColor: ShareCardColor {
        ShareCardColor(hexString: textColor) ?? .nearBlack
    }
}

/// `background generate --json` 的信封。
struct BackgroundGenerateEnvelope: Decodable {
    struct Receipt: Decodable {
        let background: GeneratedBackground
        let cached: Bool
        let elapsedMs: Int?

        enum CodingKeys: String, CodingKey {
            case background
            case cached
            case elapsedMs = "elapsed_ms"
        }
    }

    let schemaVersion: Int
    let receipt: Receipt

    enum CodingKeys: String, CodingKey {
        case schemaVersion = "schema_version"
        case receipt
    }
}

/// `background list --json` 的信封。
struct BackgroundListEnvelope: Decodable {
    let schemaVersion: Int
    let backgrounds: [GeneratedBackground]

    enum CodingKeys: String, CodingKey {
        case schemaVersion = "schema_version"
        case backgrounds
    }
}

/// `background prompt --json` 的信封。
struct BackgroundPromptEnvelope: Decodable {
    let schemaVersion: Int
    let prompt: String

    enum CodingKeys: String, CodingKey {
        case schemaVersion = "schema_version"
        case prompt
    }
}

/// Machine JSON 的错误信封。
struct BackgroundErrorEnvelope: Decodable {
    struct Payload: Decodable {
        struct Details: Decodable {
            let provider: String?
            let reason: String?
            let unknownResult: Bool?
            let apiKeyEnv: String?

            enum CodingKeys: String, CodingKey {
                case provider
                case reason
                case unknownResult = "unknown_result"
                case apiKeyEnv = "api_key_env"
            }
        }

        let code: String
        let message: String
        let remediation: String?
        let details: Details?
    }

    let schemaVersion: Int
    let error: Payload

    enum CodingKeys: String, CodingKey {
        case schemaVersion = "schema_version"
        case error
    }
}

public extension ShareCardColor {
    /// 解析 `#RRGGBB` / `#RGB`。非法输入返回 nil，由调用方决定回落值。
    init?(hexString: String) {
        var text = hexString.trimmingCharacters(in: .whitespacesAndNewlines)
        if text.hasPrefix("#") {
            text.removeFirst()
        }
        if text.count == 3 {
            text = text.map { "\($0)\($0)" }.joined()
        }
        guard text.count == 6, let value = UInt32(text, radix: 16) else {
            return nil
        }
        self.init(
            red: CGFloat((value >> 16) & 0xFF) / 255,
            green: CGFloat((value >> 8) & 0xFF) / 255,
            blue: CGFloat(value & 0xFF) / 255
        )
    }

    /// 是否为深色。用于决定蒙层往白推还是往黑推。
    var isDark: Bool {
        relativeLuminance < 0.5
    }

    /// WCAG 相对亮度。
    var relativeLuminance: CGFloat {
        func channel(_ value: CGFloat) -> CGFloat {
            value <= 0.03928 ? value / 12.92 : pow((value + 0.055) / 1.055, 2.4)
        }
        return 0.2126 * channel(red) + 0.7152 * channel(green) + 0.0722 * channel(blue)
    }
}
