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
    /// 整套排版（字体、字号模式、字号、对齐）。
    ///
    /// 内置模板切换时**不**覆盖用户排版（ADR 0003）；「我的主题」相反，它是用户自己存下来的
    /// 整套版式快照，选中就该回到当时的样子。旧文件没有这个字段，解码为 nil 并沿用当前排版。
    public let typography: ShareCardTypography?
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
        typography: ShareCardTypography? = nil,
        createdAt: Date = Date()
    ) {
        self.id = id
        self.name = name
        self.bundledTheme = bundledTheme
        self.customBackgroundID = customBackgroundID
        self.primaryColor = primaryColor
        self.attributionColor = attributionColor
        self.scrim = scrim
        self.typography = typography
        self.createdAt = createdAt
    }

    /// 由当前模板与排版推导。背景身份按自定义背景 ID 或内置主题名二选一。
    public static func from(
        template: ShareCardTemplate,
        typography: ShareCardTypography,
        name: String
    ) -> SavedShareCardTheme {
        SavedShareCardTheme(
            name: name,
            bundledTheme: template.customBackgroundID == nil ? template.theme.rawValue : nil,
            customBackgroundID: template.customBackgroundID,
            primaryColor: template.primaryTextColor,
            attributionColor: template.attributionColor,
            scrim: template.scrim,
            typography: typography
        )
    }
}

/// `share-card-themes.json` 的外层。
struct SavedThemeFile: Codable {
    var version: Int
    var themes: [SavedShareCardTheme]
}
