import AppKit
import XCTest
@testable import BooksExporterCore

/// 自定义背景的渲染契约。
///
/// Rust 侧生成时测好的「文字色 + 蒙层」必须被原样用上，且蒙层只盖在安全区上、不进 PNG
/// 文件本身。这些断言就是为了防止「编辑器里能读、导出后读不了」。
final class CustomBackgroundTests: XCTestCase {
    private func makeBackground(
        id: String = "0123456789abcdef",
        textColor: String = "#141414",
        scrim: Double = 0,
        mode: String = "texture"
    ) -> GeneratedBackground {
        GeneratedBackground(
            id: id,
            title: "纸纹",
            provider: "modelscope",
            model: "MiniMax/MiniMax-H3-Image",
            mode: mode,
            prompt: "paper",
            revisedPrompt: nil,
            size: "1536x2048",
            path: "/tmp/bg-\(id).png",
            createdAt: "2026-12-09T15:35:22Z",
            textColor: textColor,
            scrim: scrim,
            minContrast: 12.8,
            meetsContract: true,
            requestID: nil
        )
    }

    private func makeCard(template: ShareCardTemplate) -> ShareCard {
        ShareCard(
            bookTitle: "The Quiet Book",
            author: "A. Reader",
            primaryText: "A meaningful passage worth keeping, long enough to fill a few lines of the card.",
            supplementaryNote: nil,
            template: template,
            typography: .default
        )
    }

    /// 在临时主目录里写一张纯色 PNG，模拟已经生成好的背景。
    private func writeBackground(id: String, color: NSColor, in home: URL) throws {
        let directory = home
            .appendingPathComponent("Library/Application Support/books-exporter/backgrounds", isDirectory: true)
        try FileManager.default.createDirectory(at: directory, withIntermediateDirectories: true)

        let size = NSSize(width: 1200, height: 1600)
        let image = NSImage(size: size)
        image.lockFocus()
        color.setFill()
        NSRect(origin: .zero, size: size).fill()
        image.unlockFocus()

        guard let tiff = image.tiffRepresentation,
              let bitmap = NSBitmapImageRep(data: tiff),
              let png = bitmap.representation(using: .png, properties: [:])
        else {
            throw XCTSkip("无法构造测试 PNG")
        }
        try png.write(to: directory.appendingPathComponent("bg-\(id).png"))
    }

    private func meanLuminance(of bitmap: NSBitmapImageRep, in rect: CGRect) -> CGFloat {
        var total: CGFloat = 0
        var count = 0
        var y = Int(rect.minY)
        while y < Int(rect.maxY) {
            var x = Int(rect.minX)
            while x < Int(rect.maxX) {
                if let color = bitmap.colorAt(x: x, y: y)?.usingColorSpace(.deviceRGB) {
                    let channel = { (value: CGFloat) -> CGFloat in
                        value <= 0.03928 ? value / 12.92 : pow((value + 0.055) / 1.055, 2.4)
                    }
                    total += 0.2126 * channel(color.redComponent)
                        + 0.7152 * channel(color.greenComponent)
                        + 0.0722 * channel(color.blueComponent)
                    count += 1
                }
                x += 8
            }
            y += 8
        }
        return count > 0 ? total / CGFloat(count) : 0
    }

    func testLegacyTemplateJSONWithoutCustomFieldsStillDecodes() throws {
        let legacy = """
        {
          "id": "mistWash",
          "theme": "mistWash",
          "textSafeArea": [[130, 500], [940, 800]],
          "noteArea": [[130, 300], [940, 130]],
          "attributionArea": [[130, 90], [940, 180]],
          "primaryTextColor": {"red": 0.12, "green": 0.12, "blue": 0.12, "alpha": 1},
          "attributionColor": {"red": 0.18, "green": 0.18, "blue": 0.18, "alpha": 1}
        }
        """.data(using: .utf8)!

        let template = try JSONDecoder().decode(ShareCardTemplate.self, from: legacy)
        XCTAssertNil(template.customBackgroundID)
        XCTAssertEqual(template.scrim, 0)
        XCTAssertFalse(template.usesCustomBackground)
    }

    func testCustomTemplateCarriesTheMeasuredColorAndScrimOnTheConservativeSafeAreas() {
        let service = ShareCardService()
        let background = makeBackground(textColor: "#FAFAFA", scrim: 0.2)
        let template = service.customBackgroundTemplate(for: background)
        let bundled = service.template(for: .mistWash)

        XCTAssertEqual(template.customBackgroundID, background.id)
        XCTAssertTrue(template.usesCustomBackground)
        XCTAssertEqual(template.id, "custom:\(background.id)")
        XCTAssertEqual(template.scrim, 0.2)
        XCTAssertEqual(template.primaryTextColor, ShareCardColor(hexString: "#FAFAFA"))
        XCTAssertEqual(template.attributionColor, template.primaryTextColor)
        // 分析器用的就是这套矩形，换模板会让「测出来的对比度」对不上实际压字的位置。
        XCTAssertEqual(template.textSafeArea, bundled.textSafeArea)
        XCTAssertEqual(template.noteArea, bundled.noteArea)
        XCTAssertEqual(template.attributionArea, bundled.attributionArea)
    }

    func testScrimLightensADarkBackgroundInTheSafeAreaOnly() throws {
        let home = try makeTemporaryDirectory()
        defer { try? FileManager.default.removeItem(at: home) }

        let id = "aaaabbbbccccdddd"
        try writeBackground(id: id, color: NSColor(calibratedWhite: 0.25, alpha: 1), in: home)

        let service = ShareCardService(homeDirectory: home)
        // 深色文字配白色蒙层：这是分析器在深底图上选出的组合，蒙层方向由文字色决定。
        let plainTemplate = service.customBackgroundTemplate(
            for: makeBackground(id: id, textColor: "#141414", scrim: 0)
        )
        let scrimmedTemplate = service.customBackgroundTemplate(
            for: makeBackground(id: id, textColor: "#141414", scrim: 0.4)
        )

        let plainImage = try service.previewImage(for: makeCard(template: plainTemplate))
        let scrimmedImage = try service.previewImage(for: makeCard(template: scrimmedTemplate))

        let plainBitmap = try XCTUnwrap(NSBitmapImageRep(data: try XCTUnwrap(plainImage.tiffRepresentation)))
        let scrimmedBitmap = try XCTUnwrap(NSBitmapImageRep(data: try XCTUnwrap(scrimmedImage.tiffRepresentation)))

        // NSBitmapImageRep 的 y 轴向下，安全区矩形来自 AppKit 的左下原点，这里换算。
        let safeArea = CGRect(x: 130, y: 300, width: 940, height: 800)
        let plain = meanLuminance(of: plainBitmap, in: safeArea)
        let scrimmed = meanLuminance(of: scrimmedBitmap, in: safeArea)
        XCTAssertGreaterThan(scrimmed, plain, "白色蒙层应提亮安全区")

        // 安全区之外不受蒙层影响：取最下方 60px 的一条带做对照。
        let outside = CGRect(x: 130, y: 1540, width: 940, height: 40)
        XCTAssertEqual(
            meanLuminance(of: plainBitmap, in: outside),
            meanLuminance(of: scrimmedBitmap, in: outside),
            accuracy: 0.02,
            "蒙层只应盖在安全区上"
        )
    }

    func testMissingCustomImageFallsBackWithoutThrowing() throws {
        let home = try makeTemporaryDirectory()
        defer { try? FileManager.default.removeItem(at: home) }

        let service = ShareCardService(homeDirectory: home)
        let template = service.customBackgroundTemplate(for: makeBackground(id: "doesnotexist"))
        XCTAssertNil(service.customBackgroundImage(id: "doesnotexist"))

        let image = try service.previewImage(for: makeCard(template: template))
        let bitmap = try XCTUnwrap(NSBitmapImageRep(data: try XCTUnwrap(image.tiffRepresentation)))
        XCTAssertEqual(bitmap.pixelsWide, 1200)
        XCTAssertEqual(bitmap.pixelsHigh, 1600)
    }

    func testHexColorsAndHeavyScrimThreshold() {
        XCTAssertEqual(ShareCardColor(hexString: "#141414"), ShareCardColor(red: 20.0 / 255, green: 20.0 / 255, blue: 20.0 / 255))
        XCTAssertEqual(ShareCardColor(hexString: "fff"), ShareCardColor(red: 1, green: 1, blue: 1))
        XCTAssertNil(ShareCardColor(hexString: "not-a-color"))

        XCTAssertFalse(makeBackground(scrim: 0.35).isHeavyScrim)
        XCTAssertTrue(makeBackground(scrim: 0.36).isHeavyScrim)
        XCTAssertTrue(ShareCardColor(hexString: "#141414")!.isDark)
        XCTAssertFalse(ShareCardColor(hexString: "#FAFAFA")!.isDark)
    }

    /// 上下两半深浅分明：任何单一文字色都会有一侧达不到 4.5，必须靠蒙层。
    private func writeSplitBackground(id: String, in home: URL) throws {
        let directory = home
            .appendingPathComponent("Library/Application Support/books-exporter/backgrounds", isDirectory: true)
        try FileManager.default.createDirectory(at: directory, withIntermediateDirectories: true)
        let size = NSSize(width: 1200, height: 1600)
        let image = NSImage(size: size)
        image.lockFocus()
        NSColor(calibratedWhite: 0.15, alpha: 1).setFill()
        NSRect(origin: .zero, size: size).fill()
        NSColor(calibratedWhite: 0.85, alpha: 1).setFill()
        NSRect(x: 0, y: 0, width: 1200, height: 800).fill()
        image.unlockFocus()
        guard let tiff = image.tiffRepresentation,
              let bitmap = NSBitmapImageRep(data: tiff),
              let png = bitmap.representation(using: .png, properties: [:]) else {
            throw XCTSkip("无法构造测试 PNG")
        }
        try png.write(to: directory.appendingPathComponent("bg-\(id).png"))
    }

    func testRecolorKeepsASafeCombinationFreeOfScrim() throws {
        let home = try makeTemporaryDirectory()
        defer { try? FileManager.default.removeItem(at: home) }
        let id = "cafe0000cafe0000"
        try writeBackground(id: id, color: NSColor(calibratedWhite: 0.93, alpha: 1), in: home)

        let service = ShareCardService(homeDirectory: home)
        let template = service.customBackgroundTemplate(for: makeBackground(id: id, scrim: 0))
        let result = service.recolor(template, mode: .dark)

        XCTAssertEqual(result.template.scrim, 0, "浅底配深字不该需要蒙层")
        XCTAssertTrue(result.meetsContract)
        XCTAssertFalse(result.isHeavyScrim)
    }

    func testRecolorAddsTheScrimTheChosenColorNeeds() throws {
        let home = try makeTemporaryDirectory()
        defer { try? FileManager.default.removeItem(at: home) }
        let id = "cafe1111cafe1111"
        try writeBackground(id: id, color: NSColor(calibratedWhite: 0.93, alpha: 1), in: home)

        let service = ShareCardService(homeDirectory: home)
        let template = service.customBackgroundTemplate(for: makeBackground(id: id, scrim: 0))
        // 浅色文字压在浅色纸上：0.6 的深蒙层也救不回来，必须如实报告而不是假装能读。
        let result = service.recolor(template, mode: .light)

        XCTAssertEqual(result.template.scrim, 0.6, "应给出上限蒙层")
        XCTAssertFalse(result.meetsContract, "浅底配浅字在上限内达不到 4.5")
        XCTAssertTrue(result.isHeavyScrim)
        XCTAssertEqual(result.template.primaryTextColor, result.template.attributionColor)
    }

    func testRecolorOnAMixedBackgroundFindsTheSmallestWorkableScrim() throws {
        let home = try makeTemporaryDirectory()
        defer { try? FileManager.default.removeItem(at: home) }
        let id = "cafe2222cafe2222"
        try writeSplitBackground(id: id, in: home)

        let service = ShareCardService(homeDirectory: home)
        let template = service.customBackgroundTemplate(for: makeBackground(id: id, scrim: 0))
        let result = service.recolor(template, mode: .dark)

        XCTAssertGreaterThan(result.template.scrim, 0, "深浅并存时任何单色都需要蒙层")
        XCTAssertTrue(result.meetsContract, "上限内应达标，实际 \(result.minContrast)")
    }

    func testAttributionColorIsMeasuredOnItsOwnRegion() throws {
        let home = try makeTemporaryDirectory()
        defer { try? FileManager.default.removeItem(at: home) }
        let id = "cafe4444cafe4444"
        try writeBackground(id: id, color: NSColor(calibratedWhite: 0.93, alpha: 1), in: home)

        let service = ShareCardService(homeDirectory: home)
        let template = service.customBackgroundTemplate(for: makeBackground(id: id, scrim: 0))
        // 正文深字达标，归属行用中灰则在浅纸上读不清。
        let result = service.recolor(
            template,
            textMode: .dark,
            attributionMode: .custom(ShareCardColor(hexString: "#8A8A8A")!)
        )

        XCTAssertTrue(result.meetsContract, "正文应达标")
        XCTAssertFalse(result.attributionMeetsContract, "中灰归属行在浅纸上达不到 4.5，必须报出来")
        XCTAssertLessThan(result.attributionContrast, result.minContrast)
    }

    func testAttributionFollowingPrimaryKeepsOneColor() throws {
        let home = try makeTemporaryDirectory()
        defer { try? FileManager.default.removeItem(at: home) }
        let id = "cafe5555cafe5555"
        try writeBackground(id: id, color: NSColor(calibratedWhite: 0.93, alpha: 1), in: home)

        let service = ShareCardService(homeDirectory: home)
        let template = service.customBackgroundTemplate(for: makeBackground(id: id, scrim: 0))
        let result = service.recolor(template, textMode: .dark, attributionMode: nil)

        XCTAssertEqual(result.template.primaryTextColor, result.template.attributionColor)
        XCTAssertTrue(result.attributionMeetsContract)
        XCTAssertGreaterThan(result.attributionContrast, 0)
    }

    func testAutomaticModeKeepsTheMeasuredScrim() throws {
        let home = try makeTemporaryDirectory()
        defer { try? FileManager.default.removeItem(at: home) }
        let id = "cafe3333cafe3333"
        try writeBackground(id: id, color: NSColor(calibratedWhite: 0.93, alpha: 1), in: home)

        let service = ShareCardService(homeDirectory: home)
        let template = service.customBackgroundTemplate(for: makeBackground(id: id, textColor: "#141414", scrim: 0.2))
        let result = service.recolor(template, mode: .automatic)

        XCTAssertEqual(result.template.scrim, 0.2, "自动档不应改动生成时测出的蒙层")
        XCTAssertEqual(result.template.primaryTextColor, ShareCardColor(hexString: "#141414"))
        XCTAssertTrue(result.measured)
    }

    func testASavedThemeRoundTripsThroughStorage() throws {
        let home = try makeTemporaryDirectory()
        defer { try? FileManager.default.removeItem(at: home) }
        let id = "cafe6666cafe6666"
        try writeBackground(id: id, color: NSColor(calibratedWhite: 0.93, alpha: 1), in: home)

        let service = ShareCardService(homeDirectory: home)
        let base = service.customBackgroundTemplate(for: makeBackground(id: id, scrim: 0))
        let recolored = service.recolor(
            base,
            textMode: .custom(ShareCardColor(hexString: "#223344")!),
            attributionMode: .custom(ShareCardColor(hexString: "#556677")!)
        )

        let typography = ShareCardTypography(
            font: .lxgwWenKai,
            sizeMode: .fixed,
            fontSize: 64,
            horizontalAlignment: .center,
            verticalAlignment: .top
        )
        let saved = SavedShareCardTheme.from(
            template: recolored.template,
            typography: typography,
            name: "我的纸纹"
        )
        XCTAssertEqual(saved.customBackgroundID, id)
        XCTAssertNil(saved.bundledTheme)
        XCTAssertEqual(saved.scrim, recolored.template.scrim)
        XCTAssertEqual(saved.typography, typography, "排版必须跟着主题存下来")

        try service.saveSavedThemes([saved])
        XCTAssertEqual(service.loadSavedThemes(), [saved])

        let restored = service.template(for: saved)
        XCTAssertEqual(restored.primaryTextColor, ShareCardColor(hexString: "#223344"))
        XCTAssertEqual(restored.attributionColor, ShareCardColor(hexString: "#556677"))
        XCTAssertEqual(restored.scrim, saved.scrim)
        XCTAssertEqual(restored.customBackgroundID, id)
        XCTAssertEqual(restored.id, "saved:\(saved.id)")
    }

    func testASavedBundledThemeKeepsThatThemesSafeAreas() throws {
        let home = try makeTemporaryDirectory()
        defer { try? FileManager.default.removeItem(at: home) }
        let service = ShareCardService(homeDirectory: home)

        let base = service.template(for: .collagePaper)
        let saved = SavedShareCardTheme.from(
            template: base,
            typography: .default,
            name: "拼贴"
        )
        XCTAssertEqual(saved.bundledTheme, ShareCardTheme.collagePaper.rawValue)
        XCTAssertNil(saved.customBackgroundID)

        let restored = service.template(for: saved)
        XCTAssertEqual(restored.textSafeArea, base.textSafeArea)
        XCTAssertEqual(restored.noteArea, base.noteArea)
        XCTAssertEqual(restored.theme, .collagePaper)
        XCTAssertNil(restored.customBackgroundID)
    }

    func testAThemeSavedBeforeTypographyExistedStillLoads() throws {
        let home = try makeTemporaryDirectory()
        defer { try? FileManager.default.removeItem(at: home) }
        let service = ShareCardService(homeDirectory: home)
        let url = service.savedThemesURL()
        try FileManager.default.createDirectory(
            at: url.deletingLastPathComponent(),
            withIntermediateDirectories: true
        )
        // 旧格式：没有 typography 字段。
        let legacy = """
        {"version":1,"themes":[{"id":"A1","name":"旧主题","bundledTheme":"mistWash",
          "primaryColor":{"red":0.1,"green":0.1,"blue":0.1,"alpha":1},
          "attributionColor":{"red":0.2,"green":0.2,"blue":0.2,"alpha":1},
          "scrim":0.2,"createdAt":760000000}]}
        """
        try Data(legacy.utf8).write(to: url)

        let themes = service.loadSavedThemes()
        XCTAssertEqual(themes.count, 1)
        XCTAssertNil(themes[0].typography, "旧文件没有排版，解码为 nil")
        let template = service.template(for: themes[0])
        XCTAssertEqual(template.theme, .mistWash)
        XCTAssertEqual(template.scrim, 0.2)
    }

    func testAThemeFileThatIsGarbageLoadsAsEmpty() throws {
        let home = try makeTemporaryDirectory()
        defer { try? FileManager.default.removeItem(at: home) }
        let service = ShareCardService(homeDirectory: home)
        let url = service.savedThemesURL()
        try FileManager.default.createDirectory(
            at: url.deletingLastPathComponent(),
            withIntermediateDirectories: true
        )
        try Data("not json".utf8).write(to: url)
        XCTAssertEqual(service.loadSavedThemes(), [])
    }

    private func makeTemporaryDirectory() throws -> URL {
        let url = FileManager.default.temporaryDirectory
            .appendingPathComponent("CustomBackgroundTests-\(UUID().uuidString)", isDirectory: true)
        try FileManager.default.createDirectory(at: url, withIntermediateDirectories: true)
        return url
    }
}
