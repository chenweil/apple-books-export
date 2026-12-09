import AppKit
import CoreText
import Foundation

public enum ShareCardTheme: String, CaseIterable, Codable, Hashable {
    case mistWash
    case sageLeaf
    case blushArcs
    case sandContours
    case lavenderStars
    case stoneTextile
    case vintagePaper
    case pinkBlueWash
    case softStone
    case linePaper
    case ruledNote
    case collagePaper

    public var displayName: String {
        switch self {
        case .mistWash: return "雾洗"
        case .sageLeaf: return "鼠尾草"
        case .blushArcs: return "腮红"
        case .sandContours: return "沙纹"
        case .lavenderStars: return "星点"
        case .stoneTextile: return "石纹"
        case .vintagePaper: return "复古纸"
        case .pinkBlueWash: return "粉蓝水彩"
        case .softStone: return "柔和彩石"
        case .linePaper: return "线稿纸"
        case .ruledNote: return "横线便签"
        case .collagePaper: return "拼贴纸"
        }
    }

    fileprivate var resourceName: String {
        switch self {
        case .mistWash: return "mist-wash"
        case .sageLeaf: return "sage-leaf"
        case .blushArcs: return "blush-arcs"
        case .sandContours: return "sand-contours"
        case .lavenderStars: return "lavender-stars"
        case .stoneTextile: return "stone-textile"
        case .vintagePaper: return "vintage-paper"
        case .pinkBlueWash: return "pink-blue-wash"
        case .softStone: return "soft-stone"
        case .linePaper: return "line-paper"
        case .ruledNote: return "ruled-note"
        case .collagePaper: return "collage-paper"
        }
    }

    fileprivate var fallbackColor: NSColor {
        switch self {
        case .mistWash: return NSColor(calibratedRed: 0.86, green: 0.89, blue: 0.88, alpha: 1)
        case .sageLeaf: return NSColor(calibratedRed: 0.79, green: 0.85, blue: 0.77, alpha: 1)
        case .blushArcs: return NSColor(calibratedRed: 0.93, green: 0.80, blue: 0.80, alpha: 1)
        case .sandContours: return NSColor(calibratedRed: 0.89, green: 0.83, blue: 0.71, alpha: 1)
        case .lavenderStars: return NSColor(calibratedRed: 0.83, green: 0.80, blue: 0.90, alpha: 1)
        case .stoneTextile: return NSColor(calibratedWhite: 0.78, alpha: 1)
        case .vintagePaper: return NSColor(calibratedRed: 0.86, green: 0.70, blue: 0.48, alpha: 1)
        case .pinkBlueWash: return NSColor(calibratedRed: 0.88, green: 0.86, blue: 0.90, alpha: 1)
        case .softStone: return NSColor(calibratedRed: 0.80, green: 0.82, blue: 0.81, alpha: 1)
        case .linePaper: return NSColor(calibratedWhite: 0.94, alpha: 1)
        case .ruledNote: return NSColor(calibratedRed: 0.94, green: 0.91, blue: 0.82, alpha: 1)
        case .collagePaper: return NSColor(calibratedRed: 0.86, green: 0.82, blue: 0.75, alpha: 1)
        }
    }
}

public enum ShareCardFont: String, CaseIterable, Codable {
    case system
    case sourceHanSansSC
    case slideYouran
    case slideFu
    case sourceHanSerifSC
    case zcoolWenYiTi
    case pangMenZhengDao
    case huiwenMingChaoGBK
    case huiwenFangSong
    case huiwenZhengKai
    case huiwenGangHei
    case lxgwWenKai

    public var displayName: String {
        switch self {
        case .system: return "系统默认"
        case .sourceHanSansSC: return "思源黑体"
        case .slideYouran: return "演示悠然小楷"
        case .slideFu: return "演示佛系体"
        case .sourceHanSerifSC: return "思源宋体"
        case .zcoolWenYiTi: return "站酷文艺体"
        case .pangMenZhengDao: return "庞门正道粗书体"
        case .huiwenMingChaoGBK: return "汇文明朝体"
        case .huiwenFangSong: return "汇文仿宋"
        case .huiwenZhengKai: return "汇文正楷"
        case .huiwenGangHei: return "汇文港黑"
        case .lxgwWenKai: return "霞鹜文楷"
        }
    }

    fileprivate var resourceName: String? {
        switch self {
        case .system: return nil
        case .sourceHanSansSC: return "SourceHanSansSC-Regular"
        case .slideYouran: return "SlideYouran-Regular"
        case .slideFu: return "Slidefu-Regular"
        case .sourceHanSerifSC: return "SourceHanSerifSC-Regular"
        case .zcoolWenYiTi: return "ZcoolWenYiTi"
        case .pangMenZhengDao: return "PangMenZhengDao-Cu6.0-Regular"
        case .huiwenMingChaoGBK: return "HuiwenMingChaoGBK"
        case .huiwenFangSong: return "HuiwenFangSong"
        case .huiwenZhengKai: return "HuiwenZhengKai"
        case .huiwenGangHei: return "HuiwenGangHei"
        case .lxgwWenKai: return "LXGWWenKai-Regular"
        }
    }

    fileprivate var resourceExtension: String? {
        switch self {
        case .system: return nil
        case .sourceHanSansSC: return "otf"
        case .slideYouran, .slideFu, .zcoolWenYiTi, .pangMenZhengDao,
             .huiwenMingChaoGBK, .huiwenFangSong, .huiwenZhengKai, .huiwenGangHei,
             .lxgwWenKai:
            return "ttf"
        case .sourceHanSerifSC: return "otf"
        }
    }

    fileprivate var postScriptName: String? {
        switch self {
        case .system: return nil
        case .sourceHanSansSC: return "SourceHanSansSC-Regular"
        case .slideYouran: return "slideyouran-Regular"
        case .slideFu: return "Slidefu-Regular"
        case .sourceHanSerifSC: return "SourceHanSerifSC-Regular"
        case .zcoolWenYiTi: return "zcoolwenyiti"
        case .pangMenZhengDao: return "PangMenZhengDao-Cu6.0"
        case .huiwenMingChaoGBK: return "Huiwen-MinchoGBK-Regular"
        case .huiwenFangSong: return "HuiwenFangsong-Regular"
        case .huiwenZhengKai: return "HuiwenZhengkai-Regular"
        case .huiwenGangHei: return "HuiwenHKHei-Regular"
        case .lxgwWenKai: return "LXGWWenKai-Regular"
        }
    }
}

public enum ShareCardFontSizeMode: String, CaseIterable, Codable {
    case automatic
    case fixed

    public var displayName: String {
        switch self {
        case .automatic: return "自动字号"
        case .fixed: return "固定字号"
        }
    }
}

public enum ShareCardHorizontalAlignment: String, CaseIterable, Codable {
    case left
    case center
    case right

    public var displayName: String {
        switch self {
        case .left: return "左对齐"
        case .center: return "居中"
        case .right: return "右对齐"
        }
    }
}

public enum ShareCardVerticalAlignment: String, CaseIterable, Codable {
    case top
    case center
    case bottom

    public var displayName: String {
        switch self {
        case .top: return "靠上"
        case .center: return "居中"
        case .bottom: return "靠下"
        }
    }
}

public struct ShareCardTypography: Equatable, Codable {
    public static let minimumReadableFontSize: CGFloat = 42
    public static let maximumReadableFontSize: CGFloat = 72

    public let font: ShareCardFont
    public let sizeMode: ShareCardFontSizeMode
    public let fontSize: CGFloat
    public let horizontalAlignment: ShareCardHorizontalAlignment
    public let verticalAlignment: ShareCardVerticalAlignment

    public init(
        font: ShareCardFont = .system,
        sizeMode: ShareCardFontSizeMode = .automatic,
        fontSize: CGFloat = 56,
        horizontalAlignment: ShareCardHorizontalAlignment = .left,
        verticalAlignment: ShareCardVerticalAlignment = .center
    ) {
        self.font = font
        self.sizeMode = sizeMode
        let normalizedFontSize = fontSize.isFinite ? fontSize : Self.minimumReadableFontSize
        self.fontSize = min(
            max(normalizedFontSize, Self.minimumReadableFontSize),
            Self.maximumReadableFontSize
        )
        self.horizontalAlignment = horizontalAlignment
        self.verticalAlignment = verticalAlignment
    }

    public static let `default` = ShareCardTypography()
}

public struct ShareCardColor: Equatable, Codable {
    public let red: CGFloat
    public let green: CGFloat
    public let blue: CGFloat
    public let alpha: CGFloat

    public init(red: CGFloat, green: CGFloat, blue: CGFloat, alpha: CGFloat = 1) {
        self.red = red
        self.green = green
        self.blue = blue
        self.alpha = alpha
    }

    fileprivate var nsColor: NSColor {
        NSColor(calibratedRed: red, green: green, blue: blue, alpha: alpha)
    }

    fileprivate func withAlpha(_ alpha: CGFloat) -> ShareCardColor {
        ShareCardColor(red: red, green: green, blue: blue, alpha: alpha)
    }

    public static let nearBlack = ShareCardColor(red: 0.12, green: 0.12, blue: 0.12)
}

/// 文字色档位。
///
/// `automatic` 用这张背景自己的设计值：内置主题是手工挑的色，自定义背景是生成时测出来的
/// 中性灰。后三档是用户覆盖，换色时蒙层会跟着重算，否则对比度会掉到读不清。
public enum ShareCardTextColorMode: Equatable {
    case automatic
    case dark
    case light
    case custom(ShareCardColor)

    public var displayName: String {
        switch self {
        case .automatic: return "自动"
        case .dark: return "深色"
        case .light: return "浅色"
        case .custom: return "自定义"
        }
    }
}

/// 换色结果。`minContrast` 是三个安全区里最差的那个值。
public struct ShareCardRecolorResult: Equatable {
    public let template: ShareCardTemplate
    /// 正文与笔记（正文安全区 + 笔记区）里最差的对比度。
    public let minContrast: Double
    /// 归属行（书名 · 作者）的对比度。与正文同色时与 `minContrast` 的取值来源不同，
    /// 因为归属行有自己的区域。
    public let attributionContrast: Double
    /// 是否真的测到了对比度。背景图缺失时为 false——这时不能声称「对比度不足」。
    public let measured: Bool
    public let meetsContract: Bool
    public let attributionMeetsContract: Bool
    public let isHeavyScrim: Bool
}

public struct ShareCardTemplate: Equatable, Codable {
    public let id: String
    public let theme: ShareCardTheme
    public let textSafeArea: CGRect
    public let noteArea: CGRect
    public let attributionArea: CGRect
    public let primaryTextColor: ShareCardColor
    public let attributionColor: ShareCardColor
    /// 非空时用自定义背景图替代打包素材；值是 `GeneratedBackground.id`。
    public let customBackgroundID: String?
    /// 蒙层不透明度；0 表示这张背景不需要蒙层。
    ///
    /// 蒙层不写进 PNG，渲染时按三个安全区各盖一层。这样同一张背景换模板、或者分析算法
    /// 改进后重算，都不需要重新生成图片。
    public let scrim: Double

    public init(
        id: String,
        theme: ShareCardTheme,
        textSafeArea: CGRect = CGRect(x: 130, y: 500, width: 940, height: 800),
        noteArea: CGRect = CGRect(x: 130, y: 300, width: 940, height: 130),
        attributionArea: CGRect = CGRect(x: 130, y: 90, width: 940, height: 180),
        primaryTextColor: ShareCardColor = .nearBlack,
        attributionColor: ShareCardColor = ShareCardColor(red: 0.18, green: 0.18, blue: 0.18),
        customBackgroundID: String? = nil,
        scrim: Double = 0
    ) {
        self.id = id
        self.theme = theme
        self.textSafeArea = textSafeArea
        self.noteArea = noteArea
        self.attributionArea = attributionArea
        self.primaryTextColor = primaryTextColor
        self.attributionColor = attributionColor
        self.customBackgroundID = customBackgroundID
        self.scrim = max(0, scrim)
    }

    /// 是否使用自定义背景图。
    public var usesCustomBackground: Bool {
        customBackgroundID != nil
    }

    enum CodingKeys: String, CodingKey {
        case id
        case theme
        case textSafeArea
        case noteArea
        case attributionArea
        case primaryTextColor
        case attributionColor
        case customBackgroundID
        case scrim
    }

    /// 旧草稿里没有 `customBackgroundID` / `scrim`：缺省为「内置素材、无蒙层」，
    /// 不能因为加了字段就让已保存的草稿解不出来。
    public init(from decoder: Decoder) throws {
        let container = try decoder.container(keyedBy: CodingKeys.self)
        id = try container.decode(String.self, forKey: .id)
        theme = try container.decode(ShareCardTheme.self, forKey: .theme)
        textSafeArea = try container.decode(CGRect.self, forKey: .textSafeArea)
        noteArea = try container.decode(CGRect.self, forKey: .noteArea)
        attributionArea = try container.decode(CGRect.self, forKey: .attributionArea)
        primaryTextColor = try container.decode(ShareCardColor.self, forKey: .primaryTextColor)
        attributionColor = try container.decode(ShareCardColor.self, forKey: .attributionColor)
        customBackgroundID = try container.decodeIfPresent(String.self, forKey: .customBackgroundID)
        scrim = max(0, try container.decodeIfPresent(Double.self, forKey: .scrim) ?? 0)
    }
}

public struct ShareCard: Equatable {
    public let bookTitle: String
    public let author: String?
    public let primaryText: String
    public let supplementaryNote: String?
    public let template: ShareCardTemplate
    public let typography: ShareCardTypography

    public init(
        bookTitle: String,
        author: String?,
        primaryText: String,
        supplementaryNote: String?,
        template: ShareCardTemplate,
        font: ShareCardFont = .system
    ) {
        self.init(
            bookTitle: bookTitle,
            author: author,
            primaryText: primaryText,
            supplementaryNote: supplementaryNote,
            template: template,
            typography: ShareCardTypography(font: font)
        )
    }

    public init(
        bookTitle: String,
        author: String?,
        primaryText: String,
        supplementaryNote: String?,
        template: ShareCardTemplate,
        typography: ShareCardTypography
    ) {
        self.bookTitle = bookTitle
        self.author = author
        self.primaryText = primaryText
        self.supplementaryNote = supplementaryNote
        self.template = template
        self.typography = typography
    }

    public var font: ShareCardFont {
        typography.font
    }

    public var theme: ShareCardTheme {
        template.theme
    }

    public var attributionText: String {
        guard let author, !author.isEmpty else { return bookTitle }
        return "\(bookTitle) · \(author)"
    }
}

public struct ShareCardPage: Equatable {
    public let index: Int
    public let primaryText: String
    public let supplementaryNote: String?
    public let fontSize: CGFloat
    public let primaryTextFrame: CGRect
    public let supplementaryNoteFrame: CGRect?
    public let supplementaryNoteDividerFrame: CGRect?
    public let supplementaryNoteFontSize: CGFloat
    public let attributionFrame: CGRect

    public init(
        index: Int,
        primaryText: String,
        supplementaryNote: String?,
        fontSize: CGFloat,
        primaryTextFrame: CGRect = .zero,
        supplementaryNoteFrame: CGRect? = nil,
        supplementaryNoteDividerFrame: CGRect? = nil,
        supplementaryNoteFontSize: CGFloat = 0,
        attributionFrame: CGRect = .zero
    ) {
        self.index = index
        self.primaryText = primaryText
        self.supplementaryNote = supplementaryNote
        let normalizedFontSize = fontSize.isFinite
            ? fontSize
            : ShareCardTypography.minimumReadableFontSize
        self.fontSize = min(
            max(normalizedFontSize, ShareCardTypography.minimumReadableFontSize),
            ShareCardTypography.maximumReadableFontSize
        )
        self.primaryTextFrame = primaryTextFrame
        self.supplementaryNoteFrame = supplementaryNoteFrame
        self.supplementaryNoteDividerFrame = supplementaryNoteDividerFrame
        self.supplementaryNoteFontSize = supplementaryNoteFontSize
        self.attributionFrame = attributionFrame
    }
}

public struct ShareCardRenderedPage {
    public let page: ShareCardPage
    public let image: NSImage

    public init(page: ShareCardPage, image: NSImage) {
        self.page = page
        self.image = image
    }
}

public struct ShareCardExportResult: Equatable {
    public let files: [URL]
    public let pageCount: Int
    public let didRevealExportFolder: Bool

    public init(files: [URL], pageCount: Int, didRevealExportFolder: Bool) {
        self.files = files
        self.pageCount = pageCount
        self.didRevealExportFolder = didRevealExportFolder
    }
}

public enum ShareCardPreferences {
    public static let openExportFolderKey = "appkit.shareCard.openExportFolder"

    public static var openExportFolder: Bool {
        UserDefaults.standard.bool(forKey: openExportFolderKey)
    }
}

public enum ShareCardExportError: LocalizedError {
    case emptyCardText
    case imageEncodingFailed
    case textRenderingFailed

    public var errorDescription: String? {
        switch self {
        case .emptyCardText: return "卡片没有可导出的正文。"
        case .imageEncodingFailed: return "无法生成 PNG 图片。"
        case .textRenderingFailed: return "文字无法完整放入卡片安全区域。"
        }
    }
}

/// Public generation-and-export seam for AppKit Share Cards.
public final class ShareCardService {
    public static let canvasSize = CGSize(width: 1200, height: 1600)
    public static let minimumReadableFontSize = ShareCardTypography.minimumReadableFontSize
    public static let maximumReadableFontSize = ShareCardTypography.maximumReadableFontSize
    public static let lineHeightMultiple: CGFloat = 1.4
    public static let minimumSupplementaryNoteFontSize: CGFloat = 30
    public static let supplementaryNoteScale: CGFloat = 0.6
    public static let supplementaryNoteObliqueness: CGFloat = 0.12
    public static let supplementaryNoteDividerHeight: CGFloat = 2
    private static let supplementaryNoteDividerSpacing: CGFloat = 16

    public static func supplementaryNoteFontSize(for primaryFontSize: CGFloat) -> CGFloat {
        let boundedFontSize = primaryFontSize.isFinite
            ? primaryFontSize
            : minimumReadableFontSize
        let normalizedFontSize = min(
            max(boundedFontSize, minimumReadableFontSize),
            maximumReadableFontSize
        )
        return max(
            minimumSupplementaryNoteFontSize,
            normalizedFontSize * supplementaryNoteScale
        )
    }

    private static let fontRegistrationLock = NSLock()
    private static var registeredFontResources = Set<String>()

    private let fileManager: FileManager
    private let folderRevealer: (URL) -> Void
    /// 主目录只用来定位背景库；注入后测试不必碰真实 Application Support。
    private let homeDirectory: URL
    private let alternativeCursorLock = NSLock()
    private var alternativeCursor = 0
    private let backgroundImageLock = NSLock()
    private var backgroundImageCache: [ShareCardTheme: NSImage] = [:]
    private var customBackgroundImageCache: [String: NSImage] = [:]
    /// 安全区瓦片亮度按背景缓存：它只取决于图片，与选了什么颜色无关。
    /// 每次换色都重新采样 1M 像素会把选中动作拖到几百毫秒。
    private var tileCache: [String: [TileSample]] = [:]

    public init(
        fileManager: FileManager = .default,
        folderRevealer: @escaping (URL) -> Void = { folderURL in
            NSWorkspace.shared.activateFileViewerSelecting([folderURL])
        },
        homeDirectory: URL = FileManager.default.homeDirectoryForCurrentUser
    ) {
        self.fileManager = fileManager
        self.folderRevealer = folderRevealer
        self.homeDirectory = homeDirectory
    }

    public func makeCard(
        for book: Book,
        annotation: Annotation,
        includeNote: Bool = false,
        textOverride: String? = nil,
        theme: ShareCardTheme = .mistWash,
        font: ShareCardFont = .system
    ) -> ShareCard {
        makeCard(
            for: book,
            annotation: annotation,
            includeNote: includeNote,
            textOverride: textOverride,
            theme: theme,
            typography: ShareCardTypography(font: font)
        )
    }

    public func makeCard(
        for book: Book,
        annotation: Annotation,
        includeNote: Bool = false,
        textOverride: String? = nil,
        theme: ShareCardTheme = .mistWash,
        typography: ShareCardTypography
    ) -> ShareCard {
        let highlight = nonEmpty(annotation.contentText)
        let note = nonEmpty(annotation.noteText)
        let primaryText = textOverride ?? highlight ?? note ?? ""
        let author = nonEmpty(book.author)
        let supplementaryNote = highlight == nil || !includeNote ? nil : note

        return ShareCard(
            bookTitle: book.title,
            author: author,
            primaryText: primaryText,
            supplementaryNote: supplementaryNote,
            template: template(for: theme),
            typography: typography
        )
    }

    public func alternativeCards(for card: ShareCard) -> [ShareCard] {
        let themes = ShareCardTheme.allCases
        guard !themes.isEmpty else { return [] }

        alternativeCursorLock.lock()
        let cursor = alternativeCursor % themes.count
        alternativeCursor = (cursor + 4) % themes.count
        alternativeCursorLock.unlock()

        var candidateThemes: [ShareCardTheme] = []
        var offset = 1
        while candidateThemes.count < min(4, themes.count - 1) && offset < themes.count {
            let theme = themes[(cursor + offset) % themes.count]
            if theme != card.theme {
                candidateThemes.append(theme)
            }
            offset += 1
        }

        return candidateThemes.map { theme in
            ShareCard(
                bookTitle: card.bookTitle,
                author: card.author,
                primaryText: card.primaryText,
                supplementaryNote: card.supplementaryNote,
                template: template(for: theme),
                typography: card.typography
            )
        }
    }

    public func pages(for card: ShareCard) -> [ShareCardPage] {
        let text = card.primaryText
        guard !text.isEmpty else { return [] }

        let fontSize = fittingFontSize(for: text, card: card)
        let segments = split(text: text, card: card, fontSize: fontSize)
        var pageContents: [(primaryText: String, supplementaryNote: String?)] = segments.map {
            (primaryText: $0, supplementaryNote: nil)
        }
        if let note = card.supplementaryNote, !note.isEmpty {
            let noteFontSize = Self.supplementaryNoteFontSize(for: fontSize)
            let noteSegments = splitSupplementaryNote(
                text: note,
                card: card,
                fontSize: noteFontSize
            )
            if let firstNoteSegment = noteSegments.first {
                pageContents[pageContents.count - 1].supplementaryNote = firstNoteSegment
                for noteSegment in noteSegments.dropFirst() {
                    pageContents.append((primaryText: "", supplementaryNote: noteSegment))
                }
            }
        }

        return pageContents.enumerated().map { index, segment in
            let supplementaryNote = segment.supplementaryNote
            let supplementaryNoteArea = segment.primaryText.isEmpty
                ? card.template.textSafeArea
                : card.template.noteArea
            let supplementaryNoteFontSize = supplementaryNote.map { _ in
                Self.supplementaryNoteFontSize(for: fontSize)
            } ?? 0
            let supplementaryNoteFrame = supplementaryNote.map {
                textFrame(
                    for: $0,
                    in: supplementaryNoteArea,
                    card: card,
                    fontSize: supplementaryNoteFontSize,
                    style: .note
                )
            }
            let supplementaryNoteDividerFrame = segment.primaryText.isEmpty
                ? nil
                : supplementaryNote.map { _ in
                    self.supplementaryNoteDividerFrame(for: card.template)
                }
            return ShareCardPage(
                index: index,
                primaryText: segment.primaryText,
                supplementaryNote: supplementaryNote,
                fontSize: fontSize,
                primaryTextFrame: segment.primaryText.isEmpty
                    ? .zero
                    : primaryTextFrame(for: segment.primaryText, card: card, fontSize: fontSize),
                supplementaryNoteFrame: supplementaryNoteFrame,
                supplementaryNoteDividerFrame: supplementaryNoteDividerFrame,
                supplementaryNoteFontSize: supplementaryNoteFontSize,
                attributionFrame: card.template.attributionArea
            )
        }
    }

    public func previewImage(for card: ShareCard, pageIndex: Int = 0) throws -> NSImage {
        let cardPages = pages(for: card)
        guard cardPages.indices.contains(pageIndex) else {
            throw ShareCardExportError.emptyCardText
        }
        let data = try pngData(for: card, page: cardPages[pageIndex])
        guard let image = NSImage(data: data) else {
            throw ShareCardExportError.imageEncodingFailed
        }
        return image
    }

    public func render(for card: ShareCard) throws -> [ShareCardRenderedPage] {
        let cardPages = pages(for: card)
        return try cardPages.map { page in
            let data = try pngData(for: card, page: page)
            guard let image = NSImage(data: data) else {
                throw ShareCardExportError.imageEncodingFailed
            }
            return ShareCardRenderedPage(page: page, image: image)
        }
    }

    public func temporaryPNGURL(for card: ShareCard, pageIndex: Int) throws -> URL {
        let cardPages = pages(for: card)
        guard cardPages.indices.contains(pageIndex) else {
            throw ShareCardExportError.emptyCardText
        }

        return try temporaryPNGURL(
            for: card,
            page: cardPages[pageIndex],
            pageCount: cardPages.count
        )
    }

    public func temporaryPNGURL(
        for card: ShareCard,
        page: ShareCardPage,
        pageCount: Int
    ) throws -> URL {
        guard pageCount > 0, page.index >= 0, page.index < pageCount else {
            throw ShareCardExportError.emptyCardText
        }

        let data = try pngData(for: card, page: page)
        return try writeTemporaryPNG(
            data,
            for: card,
            pageIndex: page.index,
            pageCount: pageCount
        )
    }

    public func temporaryPNGURL(
        for card: ShareCard,
        renderedPage: ShareCardRenderedPage,
        pageCount: Int
    ) throws -> URL {
        let page = renderedPage.page
        guard !card.primaryText.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty,
              pageCount > 0,
              page.index >= 0,
              page.index < pageCount else {
            throw ShareCardExportError.emptyCardText
        }

        let data = try pngData(for: renderedPage.image)
        return try writeTemporaryPNG(
            data,
            for: card,
            pageIndex: page.index,
            pageCount: pageCount
        )
    }

    public func export(
        _ card: ShareCard,
        to directoryURL: URL,
        openExportFolder: Bool = ShareCardPreferences.openExportFolder
    ) throws -> ShareCardExportResult {
        return try export(
            card,
            pages: pages(for: card),
            to: directoryURL,
            openExportFolder: openExportFolder
        )
    }

    public func export(
        _ card: ShareCard,
        pages: [ShareCardPage],
        to directoryURL: URL,
        openExportFolder: Bool = ShareCardPreferences.openExportFolder
    ) throws -> ShareCardExportResult {
        return try export(
            card,
            pageCount: pages.count,
            to: directoryURL,
            openExportFolder: openExportFolder
        ) { index in
            try pngData(for: card, page: pages[index])
        }
    }

    public func export(
        _ card: ShareCard,
        renderedPages: [ShareCardRenderedPage],
        to directoryURL: URL,
        openExportFolder: Bool = ShareCardPreferences.openExportFolder
    ) throws -> ShareCardExportResult {
        return try export(
            card,
            pageCount: renderedPages.count,
            to: directoryURL,
            openExportFolder: openExportFolder
        ) { index in
            try pngData(for: renderedPages[index].image)
        }
    }

    private func export(
        _ card: ShareCard,
        pageCount: Int,
        to directoryURL: URL,
        openExportFolder: Bool,
        dataForPage: (Int) throws -> Data
    ) throws -> ShareCardExportResult {
        guard !card.primaryText.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty,
              pageCount > 0 else {
            throw ShareCardExportError.emptyCardText
        }

        try fileManager.createDirectory(at: directoryURL, withIntermediateDirectories: true)
        let files = try (0..<pageCount).map { index in
            let fileURL = directoryURL.appendingPathComponent(
                fileName(for: card, pageIndex: index, pageCount: pageCount)
            )
            let data = try dataForPage(index)
            try data.write(to: fileURL, options: .atomic)
            return fileURL
        }

        if openExportFolder {
            folderRevealer(directoryURL)
        }

        return ShareCardExportResult(
            files: files,
            pageCount: pageCount,
            didRevealExportFolder: openExportFolder
        )
    }

    public func template(for theme: ShareCardTheme) -> ShareCardTemplate {
        makeTemplate(for: theme)
    }

    public func backgroundImage(for theme: ShareCardTheme) -> NSImage? {
        backgroundImageLock.lock()
        if let cached = backgroundImageCache[theme] {
            backgroundImageLock.unlock()
            return cached
        }
        backgroundImageLock.unlock()

        guard let backgroundURL = resourceBundle.url(
            forResource: theme.resourceName,
            withExtension: "png"
        ), let background = NSImage(contentsOf: backgroundURL) else {
            return nil
        }

        backgroundImageLock.lock()
        backgroundImageCache[theme] = background
        backgroundImageLock.unlock()
        return background
    }

    /// 自定义背景库目录，与 Rust 侧 `BackgroundStore` 一致。
    public func customBackgroundsDirectory() -> URL {
        homeDirectory
            .appendingPathComponent("Library", isDirectory: true)
            .appendingPathComponent("Application Support", isDirectory: true)
            .appendingPathComponent("books-exporter", isDirectory: true)
            .appendingPathComponent("backgrounds", isDirectory: true)
    }

    /// 某条自定义背景的图片文件。
    ///
    /// 文件名规则来自 Rust 侧 `catalog::file_name`（`bg-<id>.png`）：两边共用同一个约定，
    /// 渲染时不必再向 CLI 问一次路径。
    public func customBackgroundURL(id: String) -> URL {
        customBackgroundsDirectory().appendingPathComponent("bg-\(id).png")
    }

    /// 读取并缓存一条自定义背景图。
    public func customBackgroundImage(id: String) -> NSImage? {
        backgroundImageLock.lock()
        if let cached = customBackgroundImageCache[id] {
            backgroundImageLock.unlock()
            return cached
        }
        backgroundImageLock.unlock()

        let url = customBackgroundURL(id: id)
        guard let image = NSImage(contentsOf: url) else { return nil }

        backgroundImageLock.lock()
        customBackgroundImageCache[id] = image
        backgroundImageLock.unlock()
        return image
    }

    /// 用一条自定义背景构造模板。
    ///
    /// 安全区取 `mistWash` 那套：Rust 侧的分析器就是用这套最保守的矩形测出来的文字色与
    /// 蒙层，这里换成别的安全区会让「测出来的对比度」和「实际压字的位置」对不上。
    public func customBackgroundTemplate(for background: GeneratedBackground) -> ShareCardTemplate {
        let base = makeTemplate(for: .mistWash)
        return ShareCardTemplate(
            id: "custom:\(background.id)",
            theme: .mistWash,
            textSafeArea: base.textSafeArea,
            noteArea: base.noteArea,
            attributionArea: base.attributionArea,
            primaryTextColor: background.shareCardColor,
            attributionColor: background.shareCardColor,
            customBackgroundID: background.id,
            scrim: background.scrim
        )
    }

    /// 换一套文字色，并按需要重算蒙层。
    ///
    /// 与 Rust 侧分析器同一套规则：16px 瓦片的平均亮度、WCAG 对比度、0.05 步长、
    /// 上限 0.6，蒙层往文字色的反方向推。区别只是这里在用户的显式选择上重算，而不是在
    /// 生成时测一次。
    /// 只改正文色；归属行跟随正文（旧行为）。
    public func recolor(
        _ template: ShareCardTemplate,
        mode: ShareCardTextColorMode
    ) -> ShareCardRecolorResult {
        recolor(template, textMode: mode, attributionMode: nil)
    }

    /// 正文与归属行分别取色。
    ///
    /// `attributionMode` 为 nil 表示归属行跟随正文。两者分别测量：归属行有自己的安全区，
    /// 同一套蒙层下浅一档的颜色可能在正文区达标、在归属区不达标。
    public func recolor(
        _ template: ShareCardTemplate,
        textMode: ShareCardTextColorMode,
        attributionMode: ShareCardTextColorMode?
    ) -> ShareCardRecolorResult {
        let color = resolve(textMode, fallback: template.primaryTextColor)
        let attributionColor = attributionMode.map {
            resolve($0, fallback: template.attributionColor)
        } ?? color

        var scrim = template.scrim
        var contrast = 0.0
        let tiles = panelTileLuminances(for: template)
        let measured = tiles != nil
        if let tiles {
            let keepsDesignValues: Bool = {
                if case .automatic = textMode {
                    if attributionMode == nil { return true }
                    if case .automatic = attributionMode { return true }
                }
                return false
            }()
            if keepsDesignValues {
                // 两个色都没覆盖：沿用设计值，按全部三个区域取最差值。
                contrast = minimumContrast(
                    tiles,
                    regions: Self.allRegions,
                    textColor: color,
                    scrim: scrim
                )
            } else {
                // 先试 0：本来就达标时不该平白加一层蒙层。
                let plain = minimumContrast(tiles, regions: Self.textRegions, textColor: color, scrim: 0)
                if plain >= Self.minimumContrastRatio {
                    scrim = 0
                    contrast = plain
                } else {
                    var best = 0.6
                    var bestContrast = minimumContrast(tiles, regions: Self.textRegions, textColor: color, scrim: best)
                    for step in 0...12 {
                        let candidate = Double(step) * 0.05
                        let value = minimumContrast(tiles, regions: Self.textRegions, textColor: color, scrim: candidate)
                        if value >= Self.minimumContrastRatio {
                            best = candidate
                            bestContrast = value
                            break
                        }
                    }
                    scrim = best
                    contrast = bestContrast
                }
            }
        }

        let attributionContrast = tiles.map {
            minimumContrast(
                $0,
                regions: Self.attributionRegions,
                textColor: attributionColor,
                scrim: scrim
            )
        } ?? 0

        let recolored = ShareCardTemplate(
            id: template.id,
            theme: template.theme,
            textSafeArea: template.textSafeArea,
            noteArea: template.noteArea,
            attributionArea: template.attributionArea,
            primaryTextColor: color,
            attributionColor: attributionColor,
            customBackgroundID: template.customBackgroundID,
            scrim: scrim
        )
        return ShareCardRecolorResult(
            template: recolored,
            minContrast: contrast,
            attributionContrast: attributionContrast,
            measured: measured,
            meetsContract: measured && contrast >= Self.minimumContrastRatio,
            attributionMeetsContract: measured && attributionContrast >= Self.minimumContrastRatio,
            isHeavyScrim: measured && scrim > 0.35
        )
    }

    /// 安全区对比度下限，与 Rust 侧 `analyze::MIN_CONTRAST` 及模板契约测试一致。
    public static let minimumContrastRatio: Double = 4.5

    /// 安全区瓦片平均亮度。
    ///
    /// 与 Rust 侧一样按 16px 瓦片取均值而不是逐像素：纸纹里一个 2px 的深色纤维不该把
    /// 整张图判成对比度不足。
    private struct TileSample {
        let region: Int
        let luminance: Double
    }

    /// 正文安全区与笔记区。
    private static let textRegions: Set<Int> = [0, 1]
    /// 三个区域全部。
    private static let allRegions: Set<Int> = [0, 1, 2]
    /// 归属行区域。
    private static let attributionRegions: Set<Int> = [2]

    private func resolve(_ mode: ShareCardTextColorMode, fallback: ShareCardColor) -> ShareCardColor {
        switch mode {
        case .automatic: return fallback
        case .dark: return ShareCardColor(red: 0.11, green: 0.11, blue: 0.11)
        case .light: return ShareCardColor(red: 0.98, green: 0.98, blue: 0.98)
        case .custom(let custom): return custom
        }
    }

    private func panelTileLuminances(for template: ShareCardTemplate) -> [TileSample]? {
        let key = template.customBackgroundID ?? "bundled:\(template.theme.rawValue)"
        backgroundImageLock.lock()
        if let cached = tileCache[key] {
            backgroundImageLock.unlock()
            return cached
        }
        backgroundImageLock.unlock()

        let image: NSImage?
        if let customID = template.customBackgroundID {
            image = customBackgroundImage(id: customID)
        } else {
            image = backgroundImage(for: template.theme)
        }
        guard let image,
              let tiff = image.tiffRepresentation,
              let bitmap = NSBitmapImageRep(data: tiff) else {
            return nil
        }

        guard let bytes = bitmap.bitmapData,
              bitmap.bitsPerSample == 8,
              bitmap.samplesPerPixel >= 3 else {
            return nil
        }
        let samplesPerPixel = bitmap.samplesPerPixel
        let bytesPerRow = bitmap.bytesPerRow

        let scaleX = Double(bitmap.pixelsWide) / Double(Self.canvasSize.width)
        let scaleY = Double(bitmap.pixelsHigh) / Double(Self.canvasSize.height)
        var sums: [Int: (sum: Double, count: Double)] = [:]

        let areas = [template.textSafeArea, template.noteArea, template.attributionArea]
        for (region, area) in areas.enumerated() {
            // AppKit 的安全区原点在左下，位图按左上采样，这里换算。
            let topInCanvas = Double(Self.canvasSize.height) - Double(area.maxY)
            let x0 = Int(Double(area.minX) * scaleX)
            let x1 = min(bitmap.pixelsWide, Int(Double(area.maxX) * scaleX))
            let y0 = max(0, Int(topInCanvas * scaleY))
            let y1 = min(bitmap.pixelsHigh, Int((topInCanvas + Double(area.height)) * scaleY))
            guard x1 > x0, y1 > y0 else { continue }

            let stride = max(1, Int((8 * scaleX).rounded()))
            var y = y0
            while y < y1 {
                var x = x0
                while x < x1 {
                    // 直接读位图字节：colorAt 每次调用都做一次色彩空间换算，1M 像素量级
                    // 会把「点一下主题」拖成明显卡顿。
                    let offset = y * bytesPerRow + x * samplesPerPixel
                    let luminance = channelLuminance(
                        Int(bytes[offset]),
                        Int(bytes[offset + 1]),
                        Int(bytes[offset + 2])
                    )
                    // 区域与瓦片坐标一起进 key：同一位置在不同区域不该合并。
                    let tileKey = region * 100_000_000 + (y / 16) * 10_000 + (x / 16)
                    var entry = sums[tileKey] ?? (0, 0)
                    entry.sum += luminance
                    entry.count += 1
                    sums[tileKey] = entry
                    x += stride
                }
                y += stride
            }
        }

        guard !sums.isEmpty else { return nil }
        let tiles = sums.map { key, value in
            TileSample(region: key / 100_000_000, luminance: value.sum / value.count)
        }
        backgroundImageLock.lock()
        tileCache[key] = tiles
        backgroundImageLock.unlock()
        return tiles
    }

    /// sRGB 8 位三元组的 WCAG 相对亮度。
    private func channelLuminance(_ red: Int, _ green: Int, _ blue: Int) -> Double {
        func linear(_ value: Int) -> Double {
            let normalized = Double(value) / 255
            return normalized <= 0.03928
                ? normalized / 12.92
                : pow((normalized + 0.055) / 1.055, 2.4)
        }
        return 0.2126 * linear(red) + 0.7152 * linear(green) + 0.0722 * linear(blue)
    }

    private func minimumContrast(
        _ tiles: [TileSample],
        regions: Set<Int>,
        textColor: ShareCardColor,
        scrim: Double
    ) -> Double {
        let textLuminance = Double(textColor.relativeLuminance)
        let scrimLuminance = textColor.isDark ? 1.0 : 0.0
        var minimum = Double.greatestFiniteMagnitude
        for sample in tiles where regions.contains(sample.region) {
            let tile = sample.luminance
            let blended = tile * (1 - scrim) + scrimLuminance * scrim
            let lighter = max(textLuminance, blended)
            let darker = min(textLuminance, blended)
            let ratio = (lighter + 0.05) / (darker + 0.05)
            minimum = min(minimum, ratio)
        }
        return minimum.isFinite ? minimum : 0
    }

    /// 自定义主题的存储位置，与背景库平级。
    public func savedThemesURL() -> URL {
        customBackgroundsDirectory()
            .deletingLastPathComponent()
            .appendingPathComponent("share-card-themes.json")
    }

    /// 读取已保存的主题。文件缺失或损坏都按「没有」处理，不让编辑器打不开。
    public func loadSavedThemes() -> [SavedShareCardTheme] {
        let url = savedThemesURL()
        guard let data = try? Data(contentsOf: url),
              let file = try? JSONDecoder().decode(SavedThemeFile.self, from: data) else {
            return []
        }
        return file.themes
    }

    /// 写回已保存的主题。
    public func saveSavedThemes(_ themes: [SavedShareCardTheme]) throws {
        let url = savedThemesURL()
        try fileManager.createDirectory(
            at: url.deletingLastPathComponent(),
            withIntermediateDirectories: true
        )
        let encoder = JSONEncoder()
        encoder.outputFormatting = [.prettyPrinted, .sortedKeys]
        let data = try encoder.encode(SavedThemeFile(version: 1, themes: themes))
        try data.write(to: url, options: .atomic)
    }

    /// 把一套已保存的配色还原成模板。
    ///
    /// 安全区与背景来源绑定：内置主题用它自己的，自定义背景用 `mistWash` 那套
    /// （Rust 分析器测出的对比度就是按它算的）。
    public func template(for saved: SavedShareCardTheme) -> ShareCardTemplate {
        let base: ShareCardTemplate
        if saved.customBackgroundID != nil {
            base = makeTemplate(for: .mistWash)
        } else {
            let theme = saved.bundledTheme.flatMap(ShareCardTheme.init(rawValue:)) ?? .mistWash
            base = makeTemplate(for: theme)
        }
        return ShareCardTemplate(
            id: "saved:\(saved.id)",
            theme: base.theme,
            textSafeArea: base.textSafeArea,
            noteArea: base.noteArea,
            attributionArea: base.attributionArea,
            primaryTextColor: saved.primaryColor,
            attributionColor: saved.attributionColor,
            customBackgroundID: saved.customBackgroundID,
            scrim: saved.scrim
        )
    }

    /// 画背景：底色 → 图片（自定义或打包素材）→ 安全区蒙层。
    ///
    /// 蒙层盖在图片上、文字下，三个安全区各一层；它不进 PNG 文件本身。
    private func drawBackground(for template: ShareCardTemplate) {
        template.theme.fallbackColor.setFill()
        NSRect(origin: .zero, size: Self.canvasSize).fill()

        let image: NSImage?
        if let customID = template.customBackgroundID {
            image = customBackgroundImage(id: customID)
        } else {
            image = backgroundImage(for: template.theme)
        }
        image?.draw(
            in: NSRect(origin: .zero, size: Self.canvasSize),
            from: .zero,
            operation: .sourceOver,
            fraction: 1
        )

        guard template.scrim > 0 else { return }
        let scrimColor = template.primaryTextColor.isDark ? NSColor.white : NSColor.black

        // 一块连续的圆角面板，而不是三个各自独立的矩形。
        //
        // 三个安全区本来就上下排布，分别铺底会在正文与笔记之间留下两道缝，看起来像渲染
        // 出错。合并成一块面板后，画面被切成「图」和「纸」两块，是刻意为之的版式。
        // 面板面积只会变大，不会变小，因此每个安全区拿到的蒙层都不少于分析时测出的值。
        let panel = template.textSafeArea
            .union(template.noteArea)
            .union(template.attributionArea)
            .insetBy(dx: -24, dy: -24)

        scrimColor.withAlphaComponent(CGFloat(template.scrim)).setFill()
        NSBezierPath(roundedRect: panel, xRadius: 32, yRadius: 32).fill()
    }

    private func pngData(for card: ShareCard, page: ShareCardPage) throws -> Data {
        let width = Int(Self.canvasSize.width)
        let height = Int(Self.canvasSize.height)
        guard let bitmap = NSBitmapImageRep(
            bitmapDataPlanes: nil,
            pixelsWide: width,
            pixelsHigh: height,
            bitsPerSample: 8,
            samplesPerPixel: 4,
            hasAlpha: true,
            isPlanar: false,
            colorSpaceName: .deviceRGB,
            bitmapFormat: [],
            bytesPerRow: 0,
            bitsPerPixel: 0
        ), let bitmapData = bitmap.bitmapData,
        let colorSpace = CGColorSpace(name: CGColorSpace.sRGB),
        let context = CGContext(
            data: bitmapData,
            width: width,
            height: height,
            bitsPerComponent: 8,
            bytesPerRow: bitmap.bytesPerRow,
            space: colorSpace,
            bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue
        ) else {
            throw ShareCardExportError.imageEncodingFailed
        }

        let graphicsContext = NSGraphicsContext(cgContext: context, flipped: false)
        NSGraphicsContext.saveGraphicsState()
        NSGraphicsContext.current = graphicsContext
        defer { NSGraphicsContext.restoreGraphicsState() }

        drawBackground(for: card.template)

        guard drawText(
            page.primaryText,
            in: page.primaryTextFrame,
            fontSize: page.fontSize,
            font: card.font,
            color: card.template.primaryTextColor,
            alignment: card.typography.horizontalAlignment,
            lineBreakMode: .byWordWrapping,
            style: .primary,
            context: context
        ) else {
            throw ShareCardExportError.textRenderingFailed
        }

        if let dividerFrame = page.supplementaryNoteDividerFrame {
            card.template.primaryTextColor.nsColor.setFill()
            dividerFrame.fill()
        }

        if let note = page.supplementaryNote {
            guard drawText(
                note,
                in: page.supplementaryNoteFrame ?? card.template.noteArea,
                fontSize: page.supplementaryNoteFontSize,
                font: card.font,
                color: card.template.primaryTextColor,
                alignment: card.typography.horizontalAlignment,
                lineBreakMode: .byWordWrapping,
                style: .note,
                context: context
            ) else {
                throw ShareCardExportError.textRenderingFailed
            }
        }

        guard drawText(
            card.attributionText,
            in: page.attributionFrame,
            fontSize: 30,
            font: card.font,
            color: card.template.attributionColor,
            alignment: .left,
            lineBreakMode: .byCharWrapping,
            weight: .medium,
            style: .attribution,
            context: context
        ) else {
            throw ShareCardExportError.textRenderingFailed
        }

        guard let data = bitmap.representation(using: .png, properties: [:]) else {
            throw ShareCardExportError.imageEncodingFailed
        }
        return data
    }

    private func pngData(for image: NSImage) throws -> Data {
        let width = Int(Self.canvasSize.width)
        let height = Int(Self.canvasSize.height)
        guard let bitmap = NSBitmapImageRep(
            bitmapDataPlanes: nil,
            pixelsWide: width,
            pixelsHigh: height,
            bitsPerSample: 8,
            samplesPerPixel: 4,
            hasAlpha: true,
            isPlanar: false,
            colorSpaceName: .deviceRGB,
            bitmapFormat: [],
            bytesPerRow: 0,
            bitsPerPixel: 0
        ) else {
            throw ShareCardExportError.imageEncodingFailed
        }

        let graphicsContext = NSGraphicsContext(bitmapImageRep: bitmap)
        NSGraphicsContext.saveGraphicsState()
        NSGraphicsContext.current = graphicsContext
        defer { NSGraphicsContext.restoreGraphicsState() }

        NSColor.clear.setFill()
        NSRect(origin: .zero, size: Self.canvasSize).fill()
        graphicsContext?.imageInterpolation = .high
        image.draw(
            in: NSRect(origin: .zero, size: Self.canvasSize),
            from: NSRect(origin: .zero, size: image.size),
            operation: .copy,
            fraction: 1
        )

        guard let data = bitmap.representation(using: .png, properties: [:]) else {
            throw ShareCardExportError.imageEncodingFailed
        }
        return data
    }

    private func writeTemporaryPNG(
        _ data: Data,
        for card: ShareCard,
        pageIndex: Int,
        pageCount: Int
    ) throws -> URL {
        let directoryURL = fileManager.temporaryDirectory
            .appendingPathComponent("BooksExporter-ShareCard-\(UUID().uuidString)", isDirectory: true)
        try fileManager.createDirectory(at: directoryURL, withIntermediateDirectories: true)

        let fileURL = directoryURL.appendingPathComponent(
            fileName(for: card, pageIndex: pageIndex, pageCount: pageCount)
        )
        try data.write(to: fileURL, options: .atomic)
        return fileURL
    }

    private func drawText(
        _ text: String,
        in rect: CGRect,
        fontSize: CGFloat,
        font: ShareCardFont,
        color: ShareCardColor,
        alignment: ShareCardHorizontalAlignment,
        lineBreakMode: NSLineBreakMode,
        weight: NSFont.Weight = .regular,
        style: ShareCardTextStyle = .primary,
        context: CGContext
    ) -> Bool {
        guard !text.isEmpty, !text.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty else {
            return true
        }
        guard rect.width > 0, rect.height > 0 else { return false }

        let string = attributedText(
            text,
            fontSize: fontSize,
            font: font,
            alignment: alignment,
            color: color,
            weight: weight,
            lineBreakMode: lineBreakMode,
            style: style
        )
        let framesetter = CTFramesetterCreateWithAttributedString(string as CFAttributedString)
        let path = CGPath(rect: rect, transform: nil)
        let frame = CTFramesetterCreateFrame(
            framesetter,
            CFRange(location: 0, length: string.length),
            path,
            nil
        )
        let visibleRange = CTFrameGetVisibleStringRange(frame)
        guard visibleRange.location == 0, visibleRange.length == string.length else {
            return false
        }
        CTFrameDraw(frame, context)
        return true
    }

    private func fileName(for card: ShareCard, pageIndex: Int, pageCount: Int) -> String {
        let title = sanitized(card.bookTitle)
        let baseName: String
        if let author = card.author {
            baseName = "\(title) - \(sanitized(author))"
        } else {
            baseName = title
        }
        return pageCount == 1
            ? "\(baseName).png"
            : "\(baseName) \(pageIndex + 1).png"
    }

    private func sanitized(_ value: String) -> String {
        let invalidCharacters = CharacterSet(charactersIn: "/\\:*?\"<>|")
        let sanitized = value.components(separatedBy: invalidCharacters).joined(separator: "-")
        let trimmed = sanitized.trimmingCharacters(in: .whitespacesAndNewlines)
        return trimmed.isEmpty ? "Share Card" : trimmed
    }

    private func nonEmpty(_ value: String?) -> String? {
        guard let value else { return nil }
        let trimmed = value.trimmingCharacters(in: .whitespacesAndNewlines)
        return trimmed.isEmpty ? nil : value
    }

    private func makeTemplate(for theme: ShareCardTheme) -> ShareCardTemplate {
        let regions: (textSafeArea: CGRect, noteArea: CGRect, attributionArea: CGRect)
        switch theme {
        case .mistWash:
            regions = (
                CGRect(x: 130, y: 500, width: 940, height: 800),
                CGRect(x: 130, y: 300, width: 940, height: 130),
                CGRect(x: 130, y: 90, width: 940, height: 180)
            )
        case .sageLeaf:
            regions = (
                CGRect(x: 150, y: 480, width: 900, height: 820),
                CGRect(x: 150, y: 300, width: 900, height: 130),
                CGRect(x: 150, y: 90, width: 900, height: 180)
            )
        case .blushArcs:
            regions = (
                CGRect(x: 130, y: 520, width: 940, height: 780),
                CGRect(x: 130, y: 330, width: 940, height: 120),
                CGRect(x: 130, y: 100, width: 940, height: 170)
            )
        case .sandContours:
            regions = (
                CGRect(x: 170, y: 470, width: 860, height: 840),
                CGRect(x: 170, y: 300, width: 860, height: 130),
                CGRect(x: 170, y: 80, width: 860, height: 190)
            )
        case .lavenderStars:
            regions = (
                CGRect(x: 140, y: 500, width: 920, height: 800),
                CGRect(x: 140, y: 300, width: 920, height: 140),
                CGRect(x: 140, y: 90, width: 920, height: 180)
            )
        case .stoneTextile:
            regions = (
                CGRect(x: 160, y: 480, width: 880, height: 820),
                CGRect(x: 160, y: 290, width: 880, height: 140),
                CGRect(x: 160, y: 80, width: 880, height: 180)
            )
        case .vintagePaper:
            regions = (
                CGRect(x: 145, y: 500, width: 910, height: 800),
                CGRect(x: 145, y: 300, width: 910, height: 130),
                CGRect(x: 145, y: 90, width: 910, height: 180)
            )
        case .pinkBlueWash:
            regions = (
                CGRect(x: 150, y: 480, width: 900, height: 820),
                CGRect(x: 150, y: 300, width: 900, height: 130),
                CGRect(x: 150, y: 90, width: 900, height: 180)
            )
        case .softStone:
            regions = (
                CGRect(x: 130, y: 520, width: 940, height: 780),
                CGRect(x: 130, y: 330, width: 940, height: 120),
                CGRect(x: 130, y: 100, width: 940, height: 170)
            )
        case .linePaper:
            regions = (
                CGRect(x: 150, y: 450, width: 900, height: 850),
                CGRect(x: 150, y: 280, width: 900, height: 130),
                CGRect(x: 150, y: 80, width: 900, height: 180)
            )
        case .ruledNote:
            regions = (
                CGRect(x: 130, y: 480, width: 940, height: 820),
                CGRect(x: 130, y: 300, width: 940, height: 130),
                CGRect(x: 130, y: 90, width: 940, height: 180)
            )
        case .collagePaper:
            regions = (
                CGRect(x: 260, y: 650, width: 680, height: 450),
                CGRect(x: 180, y: 300, width: 840, height: 130),
                CGRect(x: 180, y: 450, width: 840, height: 180)
            )
        }
        let primaryTextColor = primaryTextColor(for: theme)
        return ShareCardTemplate(
            id: theme.rawValue,
            theme: theme,
            textSafeArea: regions.textSafeArea,
            noteArea: regions.noteArea,
            attributionArea: regions.attributionArea,
            primaryTextColor: primaryTextColor,
            attributionColor: primaryTextColor
        )
    }

    private func primaryTextColor(for theme: ShareCardTheme) -> ShareCardColor {
        switch theme {
        case .mistWash: return .nearBlack
        case .sageLeaf: return ShareCardColor(red: 0.10, green: 0.20, blue: 0.12)
        case .blushArcs: return ShareCardColor(red: 0.26, green: 0.10, blue: 0.12)
        case .sandContours: return ShareCardColor(red: 0.22, green: 0.15, blue: 0.07)
        case .lavenderStars: return ShareCardColor(red: 0.15, green: 0.10, blue: 0.25)
        case .stoneTextile: return ShareCardColor(red: 0.10, green: 0.10, blue: 0.10)
        case .vintagePaper: return ShareCardColor(red: 0.22, green: 0.12, blue: 0.06)
        case .pinkBlueWash: return ShareCardColor(red: 0.06, green: 0.20, blue: 0.22)
        case .softStone: return ShareCardColor(red: 0.08, green: 0.08, blue: 0.08)
        case .linePaper: return ShareCardColor(red: 0.12, green: 0.12, blue: 0.12)
        case .ruledNote: return ShareCardColor(red: 0.08, green: 0.15, blue: 0.22)
        case .collagePaper: return ShareCardColor(red: 0.22, green: 0.12, blue: 0.07)
        }
    }

    private var resourceBundle: Bundle {
#if SWIFT_PACKAGE
        return Bundle.module
#else
        return Bundle(for: ShareCardService.self)
#endif
    }

    private func font(
        for selection: ShareCardFont,
        size: CGFloat,
        weight: NSFont.Weight = .regular
    ) -> NSFont {
        guard let postScriptName = selection.postScriptName else {
            return NSFont.systemFont(ofSize: size, weight: weight)
        }

        register(selection)
        return NSFont(name: postScriptName, size: size)
            ?? NSFont.systemFont(ofSize: size, weight: weight)
    }

    private func register(_ selection: ShareCardFont) {
        guard let resourceName = selection.resourceName,
              let resourceExtension = selection.resourceExtension,
              let url = resourceBundle.url(forResource: resourceName, withExtension: resourceExtension) else {
            return
        }

        let key = url.standardizedFileURL.path
        Self.fontRegistrationLock.lock()
        defer { Self.fontRegistrationLock.unlock() }

        guard !Self.registeredFontResources.contains(key) else { return }
        _ = CTFontManagerRegisterFontsForURL(url as CFURL, .process, nil)
        Self.registeredFontResources.insert(key)
    }

    private func fittingFontSize(for text: String, card: ShareCard) -> CGFloat {
        if card.typography.sizeMode == .fixed {
            return card.typography.fontSize
        }

        return stride(from: Self.maximumReadableFontSize, through: Self.minimumReadableFontSize, by: -2)
            .first { textFits(text, card: card, fontSize: $0) }
            ?? Self.minimumReadableFontSize
    }

    private func textFits(_ text: String, card: ShareCard, fontSize: CGFloat) -> Bool {
        let framesetter = CTFramesetterCreateWithAttributedString(
            attributedText(
                text,
                fontSize: fontSize,
                font: card.font,
                alignment: card.typography.horizontalAlignment
            ) as CFAttributedString
        )
        let path = CGPath(rect: card.template.textSafeArea, transform: nil)
        let frame = CTFramesetterCreateFrame(
            framesetter,
            CFRange(location: 0, length: text.utf16.count),
            path,
            nil
        )
        let visible = CTFrameGetVisibleStringRange(frame)
        return visible.location + visible.length >= text.utf16.count
    }

    private func split(
        text: String,
        card: ShareCard,
        fontSize: CGFloat,
        area: CGRect? = nil,
        style: ShareCardTextStyle = .primary
    ) -> [String] {
        let framesetter = CTFramesetterCreateWithAttributedString(
            attributedText(
                text,
                fontSize: fontSize,
                font: card.font,
                alignment: card.typography.horizontalAlignment,
                style: style
            ) as CFAttributedString
        )
        let length = text.utf16.count
        let textArea = area ?? card.template.textSafeArea
        var offset = 0
        var segments: [String] = []

        while offset < length {
            let path = CGPath(rect: textArea, transform: nil)
            let frame = CTFramesetterCreateFrame(
                framesetter,
                CFRange(location: offset, length: 0),
                path,
                nil
            )
            let visible = CTFrameGetVisibleStringRange(frame)
            let end = visible.location + visible.length
            guard end > offset else {
                let fallback = String(decoding: text.utf16.dropFirst(offset).prefix(1), as: UTF16.self)
                segments.append(fallback)
                offset += max(fallback.utf16.count, 1)
                continue
            }

            let segment = String(decoding: text.utf16.dropFirst(offset).prefix(end - offset), as: UTF16.self)
            segments.append(segment)
            offset = end
        }

        return segments
    }

    private func splitSupplementaryNote(
        text: String,
        card: ShareCard,
        fontSize: CGFloat
    ) -> [String] {
        let firstSegment = split(
            text: text,
            card: card,
            fontSize: fontSize,
            area: card.template.noteArea,
            style: .note
        ).first
        guard let firstSegment, !firstSegment.isEmpty else { return [] }

        let remaining = String(decoding: text.utf16.dropFirst(firstSegment.utf16.count), as: UTF16.self)
        guard !remaining.isEmpty else { return [firstSegment] }

        return [firstSegment] + split(
            text: remaining,
            card: card,
            fontSize: fontSize,
            area: card.template.textSafeArea,
            style: .note
        )
    }

    private func attributedText(
        _ text: String,
        fontSize: CGFloat,
        font: ShareCardFont,
        alignment: ShareCardHorizontalAlignment,
        color: ShareCardColor? = nil,
        weight: NSFont.Weight = .regular,
        lineBreakMode: NSLineBreakMode = .byWordWrapping,
        style: ShareCardTextStyle = .primary
    ) -> NSAttributedString {
        let paragraphStyle = NSMutableParagraphStyle()
        paragraphStyle.alignment = alignment.nsTextAlignment
        paragraphStyle.lineBreakMode = lineBreakMode
        paragraphStyle.lineHeightMultiple = Self.lineHeightMultiple
        let lineHeight = fontSize * Self.lineHeightMultiple
        paragraphStyle.minimumLineHeight = lineHeight
        paragraphStyle.maximumLineHeight = lineHeight
        var attributes: [NSAttributedString.Key: Any] = [
            .font: self.coreTextFont(for: font, size: fontSize, weight: weight),
            .paragraphStyle: paragraphStyle
        ]
        if let color {
            attributes[.foregroundColor] = color.nsColor
        }
        if style == .note {
            attributes[.obliqueness] = Self.supplementaryNoteObliqueness
        }
        return NSAttributedString(
            string: text,
            attributes: attributes
        )
    }

    private func coreTextFont(
        for selection: ShareCardFont,
        size: CGFloat,
        weight: NSFont.Weight
    ) -> CTFont {
        if let postScriptName = selection.postScriptName {
            register(selection)
            return CTFontCreateWithName(postScriptName as CFString, size, nil)
        }

        return self.font(for: selection, size: size, weight: weight) as CTFont
    }

    private func primaryTextFrame(for text: String, card: ShareCard, fontSize: CGFloat) -> CGRect {
        textFrame(for: text, in: card.template.textSafeArea, card: card, fontSize: fontSize)
    }

    private func textFrame(
        for text: String,
        in safeArea: CGRect,
        card: ShareCard,
        fontSize: CGFloat,
        style: ShareCardTextStyle = .primary
    ) -> CGRect {
        let measuredHeight = measuredHeight(
            for: text,
            card: card,
            fontSize: fontSize,
            width: safeArea.width,
            style: style
        )
        let height = min(
            safeArea.height,
            max(measuredHeight + 4, fontSize * Self.lineHeightMultiple)
        )
        let y: CGFloat
        switch card.typography.verticalAlignment {
        case .top:
            y = safeArea.maxY - height
        case .center:
            y = safeArea.midY - height / 2
        case .bottom:
            y = safeArea.minY
        }
        return CGRect(x: safeArea.minX, y: y, width: safeArea.width, height: height)
    }

    private func measuredHeight(
        for text: String,
        card: ShareCard,
        fontSize: CGFloat,
        width: CGFloat,
        style: ShareCardTextStyle = .primary
    ) -> CGFloat {
        let framesetter = CTFramesetterCreateWithAttributedString(
            attributedText(
                text,
                fontSize: fontSize,
                font: card.font,
                alignment: card.typography.horizontalAlignment,
                style: style
            ) as CFAttributedString
        )
        var fitRange = CFRange()
        let size = CTFramesetterSuggestFrameSizeWithConstraints(
            framesetter,
            CFRange(location: 0, length: text.utf16.count),
            nil,
            CGSize(width: width, height: CGFloat.greatestFiniteMagnitude),
            &fitRange
        )
        return ceil(size.height)
    }

    private func supplementaryNoteDividerFrame(for template: ShareCardTemplate) -> CGRect {
        CGRect(
            x: template.noteArea.minX,
            y: template.noteArea.maxY + Self.supplementaryNoteDividerSpacing,
            width: template.noteArea.width,
            height: Self.supplementaryNoteDividerHeight
        )
    }
}

private enum ShareCardTextStyle: Equatable {
    case primary
    case note
    case attribution
}

private extension ShareCardHorizontalAlignment {
    var nsTextAlignment: NSTextAlignment {
        switch self {
        case .left: return .left
        case .center: return .center
        case .right: return .right
        }
    }
}
