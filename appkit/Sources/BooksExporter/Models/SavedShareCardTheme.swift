import Foundation

/// 一套存下来的配色方案：背景 + 正文色 + 归属行色 + 蒙层。
///
/// 内置主题是「背景 + 手工配色 + 安全区」的固定组合，用户改不了；这里存的是用户自己
/// 调好的那一份，用来免掉每次重选颜色。它不复制背景图，只引用背景身份：
/// 自定义背景按 ID，内置主题按 `ShareCardTheme` 的 rawValue。
public struct SavedShareCardTheme: Equatable, Codable, Identifiable {
    /// 稳定 ID。
    public let id: String
    /// 展示名，可改。
    public var name: String
    /// 内置主题的 rawValue；与 `customBackgroundID` 二选一。
    public let bundledTheme: String?
    /// 自定义背景 ID；与 `bundledTheme` 二选一。
    public let customBackgroundID: String?
    /// 正文色。
    public let primaryColor: ShareCardColor
    /// 归属行色。
    public let attributionColor: ShareCardColor
    /// 蒙层不透明度。
    public let scrim: Double
    /// 创建时间。
    public let createdAt: Date

    public init(
        id: String = UUID().uuidString,
        name: String,
        bundledTheme: String?,
        customBackgroundID: String?,
        primaryColor: ShareCardColor,
        attributionColor: ShareCardColor,
        scrim: Double,
        createdAt: Date = Date()
    ) {
        self.id = id
        self.name = name
        self.bundledTheme = bundledTheme
        self.customBackgroundID = customBackgroundID
        self.primaryColor = primaryColor
        self.attributionColor = attributionColor
        self.scrim = scrim
        self.createdAt = createdAt
    }

    /// 由当前模板推导。两个背景身份必须恰好给出一个。
    public static func from(template: ShareCardTemplate, name: String) -> SavedShareCardTheme? {
        if let customID = template.customBackgroundID {
            return SavedShareCardTheme(
                name: name,
                bundledTheme: nil,
                customBackgroundID: customID,
                primaryColor: template.primaryTextColor,
                attributionColor: template.attributionColor,
                scrim: template.scrim
            )
        }
        return SavedShareCardTheme(
            name: name,
            bundledTheme: template.theme.rawValue,
            customBackgroundID: nil,
            primaryColor: template.primaryTextColor,
            attributionColor: template.attributionColor,
            scrim: template.scrim
        )
    }
}

/// `share-card-themes.json` 的外层。
struct SavedThemeFile: Codable {
    var version: Int
    var themes: [SavedShareCardTheme]
}
