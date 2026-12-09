//! 生成背景的可读性分析：安全区采样 → 文字色 → 蒙层。
//!
//! 现有十二套内置背景在制作时就声明了正文/笔记/署名安全区，并逐像素验证对比度
//! （见 `ShareCardServiceTests`，阈值 4.5）。生成的图无法预声明任何东西，所以只能在
//! 落地时**测**：按画布坐标采样三个安全区，选出对比度最好的文字色；仍然不够就给出一个
//! 蒙层不透明度，由渲染端按区域盖上去。蒙层不写进 PNG——图片本身保持干净，换模板时
//! 还能重新算。

use image::imageops::FilterType;
use image::{DynamicImage, ImageOutputFormat, RgbImage};
use std::io::Cursor;

use crate::background::provider::{CANVAS_HEIGHT, CANVAS_WIDTH};

/// 安全区对比度下限，与 AppKit 侧的模板契约测试保持一致。
pub const MIN_CONTRAST: f32 = 4.5;

/// 蒙层不透明度上限。再高就不是「背景图」而是一块色板了。
pub const MAX_SCRIM: f32 = 0.6;

/// 蒙层「已经明显洗掉画面」的分界线。
pub const HEAVY_SCRIM: f32 = 0.35;

/// 一个矩形安全区，坐标以画布左上角为原点。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Region {
    /// 区域名，进机器 JSON。
    pub name: &'static str,
    /// 左边界。
    pub x0: u32,
    /// 上边界。
    pub y0: u32,
    /// 右边界（不含）。
    pub x1: u32,
    /// 下边界（不含）。
    pub y1: u32,
}

impl Region {
    /// 按目标画布尺寸缩放。
    fn scaled(self, width: u32, height: u32) -> Self {
        let sx = width as f32 / CANVAS_WIDTH as f32;
        let sy = height as f32 / CANVAS_HEIGHT as f32;
        Self {
            name: self.name,
            x0: (self.x0 as f32 * sx) as u32,
            y0: (self.y0 as f32 * sy) as u32,
            x1: ((self.x1 as f32 * sx) as u32).min(width),
            y1: ((self.y1 as f32 * sy) as u32).min(height),
        }
    }
}

/// 默认安全区。
///
/// 取自 `ShareCardService` 里最保守的一套（`mistWash`）：正文 `(130,500,940,800)`、
/// 笔记 `(130,300,940,130)`、署名 `(130,90,940,180)`，AppKit 画布坐标原点在左下，
/// 这里换算成左上原点（`y_top = 1600 - (y + height)`）。生成图没有专属模板，
/// 用同一套保守区域意味着：能通过分析的图，压在任何一套内置模板的安全区上都安全。
pub fn default_regions() -> [Region; 3] {
    [
        Region {
            name: "primary",
            x0: 130,
            y0: 300,
            x1: 1070,
            y1: 1100,
        },
        Region {
            name: "note",
            x0: 130,
            y0: 1170,
            x1: 1070,
            y1: 1300,
        },
        Region {
            name: "attribution",
            x0: 130,
            y0: 1330,
            x1: 1070,
            y1: 1510,
        },
    ]
}

/// 单个安全区的结果。
#[derive(Debug, Clone, PartialEq)]
pub struct RegionContrast {
    /// 区域名。
    pub name: &'static str,
    /// 该区域内最差的像素对比度。
    pub min_contrast: f32,
}

/// 分析结果。
#[derive(Debug, Clone, PartialEq)]
pub struct Analysis {
    /// 建议文字色（sRGB）。
    pub text_color: [u8; 3],
    /// 建议蒙层不透明度（0 表示不需要）。
    pub scrim: f32,
    /// 套用建议后，所有安全区里最差的对比度。
    pub min_contrast: f32,
    /// 每个安全区的最差对比度。
    pub regions: Vec<RegionContrast>,
}

impl Analysis {
    /// 是否达到契约阈值。
    pub fn meets_contract(&self) -> bool {
        self.min_contrast >= MIN_CONTRAST
    }

    /// 蒙层是否重到会明显洗掉画面。
    ///
    /// 阈值来自取舍：`0.35` 以内还能看出图片本身，再高就接近一块色板了。产品上这不该
    /// 靠「已经达标」蒙混过关——达标是数学结论，好看是另一回事。
    pub fn is_heavy_scrim(&self) -> bool {
        self.scrim > HEAVY_SCRIM
    }
}

/// 分析失败。
#[derive(Debug)]
pub enum AnalyzeError {
    /// 图片无法解码。
    Decode,
    /// 图片无法编码。
    Encode,
}

/// 解码并缩放到画布尺寸。
///
/// 生成物是 1536×2048，画布是 1200×1600（同为 3:4），用 Lanczos3 缩到画布尺寸后
/// 落盘：渲染端不用再缩放，分析也在最终像素上进行。
pub fn normalize_to_canvas(bytes: &[u8]) -> Result<RgbImage, AnalyzeError> {
    let image = image::load_from_memory(bytes).map_err(|_| AnalyzeError::Decode)?;
    Ok(image
        .resize_exact(CANVAS_WIDTH, CANVAS_HEIGHT, FilterType::Lanczos3)
        .to_rgb8())
}

/// 把画布尺寸的图编码成 PNG。
pub fn encode_png(image: &RgbImage) -> Result<Vec<u8>, AnalyzeError> {
    let mut buffer = Cursor::new(Vec::new());
    DynamicImage::ImageRgb8(image.clone())
        .write_to(&mut buffer, ImageOutputFormat::Png)
        .map_err(|_| AnalyzeError::Encode)?;
    Ok(buffer.into_inner())
}

/// 分析一张画布尺寸的图。
///
/// 选色规则不是「plain 对比度最高」，而是**需要最少蒙层的那个候选**：插画模式下深底图
/// 用浅色文字 plain 对比度很好，但只要有几块亮瓦片就要 0.5 的深蒙层，画面会被洗掉；
/// 换成深色文字配 0.15 的白蒙层反而更保画面。plain 对比度只用于同蒙层量级的平手。
pub fn analyze(image: &RgbImage) -> Analysis {
    let (width, height) = image.dimensions();
    let regions: Vec<Region> = default_regions()
        .iter()
        .map(|region| region.scaled(width, height))
        .collect();
    let candidates: [[u8; 3]; 5] = [
        [20, 20, 20],
        [31, 31, 31],
        [42, 42, 42],
        [245, 245, 245],
        [250, 250, 250],
    ];
    let mut best: Option<Candidate> = None;
    for color in candidates {
        let candidate = evaluate(image, &regions, color);
        let better = match best.as_ref() {
            None => true,
            Some(current) => (candidate.scrim, -candidate.plain) < (current.scrim, -current.plain),
        };
        if better {
            best = Some(candidate);
        }
    }
    let best = best.expect("候选色非空");
    Analysis {
        text_color: best.color,
        scrim: round_hundredths(best.scrim),
        min_contrast: best.achieved,
        regions: per_region(image, &regions, best.color, best.scrim),
    }
}

/// 单个候选色的评估结果。
struct Candidate {
    color: [u8; 3],
    plain: f32,
    scrim: f32,
    achieved: f32,
}

/// 评估一个候选色需要多少蒙层才能达标。
fn evaluate(image: &RgbImage, regions: &[Region], color: [u8; 3]) -> Candidate {
    let plain = min_contrast_for(image, regions, color, 0.0);
    if plain >= MIN_CONTRAST {
        return Candidate {
            color,
            plain,
            scrim: 0.0,
            achieved: plain,
        };
    }
    let scrim_color = if is_dark(color) {
        [255, 255, 255]
    } else {
        [0, 0, 0]
    };
    // 以 0.05 为步长找最小的达标不透明度；用整数步长避免浮点累加误差。
    let steps = (MAX_SCRIM / 0.05).round() as u32;
    let mut best_scrim = MAX_SCRIM;
    let mut achieved = contrast_with_scrim(image, regions, color, scrim_color, MAX_SCRIM);
    for step in 1..=steps {
        let alpha = step as f32 * 0.05;
        let contrast = contrast_with_scrim(image, regions, color, scrim_color, alpha);
        if contrast >= MIN_CONTRAST {
            best_scrim = alpha;
            achieved = contrast;
            break;
        }
    }
    Candidate {
        color,
        plain,
        scrim: best_scrim,
        achieved,
    }
}

fn per_region(
    image: &RgbImage,
    regions: &[Region],
    text_color: [u8; 3],
    scrim: f32,
) -> Vec<RegionContrast> {
    regions
        .iter()
        .map(|region| RegionContrast {
            name: region.name,
            min_contrast: min_contrast_with_scrim(image, region, text_color, scrim),
        })
        .collect()
}

fn min_contrast_for(image: &RgbImage, regions: &[Region], text_color: [u8; 3], scrim: f32) -> f32 {
    let mut minimum = f32::INFINITY;
    for region in regions {
        minimum = minimum.min(min_contrast_with_scrim(image, region, text_color, scrim));
    }
    if minimum.is_finite() {
        minimum
    } else {
        0.0
    }
}

fn contrast_with_scrim(
    image: &RgbImage,
    regions: &[Region],
    text_color: [u8; 3],
    scrim_color: [u8; 3],
    alpha: f32,
) -> f32 {
    let mut minimum = f32::INFINITY;
    for region in regions {
        minimum = minimum.min(min_contrast_over(
            image,
            region,
            text_color,
            scrim_color,
            alpha,
        ));
    }
    if minimum.is_finite() {
        minimum
    } else {
        0.0
    }
}

fn min_contrast_with_scrim(
    image: &RgbImage,
    region: &Region,
    text_color: [u8; 3],
    alpha: f32,
) -> f32 {
    let scrim_color = if is_dark(text_color) {
        [255, 255, 255]
    } else {
        [0, 0, 0]
    };
    min_contrast_over(image, region, text_color, scrim_color, alpha)
}

/// 采样瓦片边长。
///
/// 按瓦片平均而不是逐像素取最小值：AI 生成的纸纹里有零星的深色纤维，逐像素判定会让
/// 一个 2px 的斑点把整张图判成「对比度不足」，逼出 0.35 的蒙层。文字的一笔大约 30px 高，
/// 用 16px 瓦片的局部均值更接近人眼看到的底色，同时仍能抓到真正成片的深色区域。
const TILE: u32 = 16;

fn min_contrast_over(
    image: &RgbImage,
    region: &Region,
    text_color: [u8; 3],
    scrim_color: [u8; 3],
    alpha: f32,
) -> f32 {
    let text_luminance = relative_luminance(text_color);
    let scrim_luminance = relative_luminance(scrim_color);
    let mut minimum = f32::INFINITY;
    let mut y = region.y0;
    while y < region.y1 {
        let mut x = region.x0;
        while x < region.x1 {
            let tile = tile_luminance(image, x, y);
            if let Some(tile_luminance) = tile {
                let blended = tile_luminance * (1.0 - alpha) + scrim_luminance * alpha;
                let ratio = contrast_ratio(text_luminance, blended);
                if ratio < minimum {
                    minimum = ratio;
                }
            }
            x += TILE;
        }
        y += TILE;
    }
    if minimum.is_finite() {
        minimum
    } else {
        0.0
    }
}

/// 一个瓦片的平均相对亮度；瓦片完全落在图外时返回 `None`。
fn tile_luminance(image: &RgbImage, x0: u32, y0: u32) -> Option<f32> {
    let (width, height) = image.dimensions();
    let x1 = (x0 + TILE).min(width);
    let y1 = (y0 + TILE).min(height);
    if x0 >= x1 || y0 >= y1 {
        return None;
    }
    let mut sum = 0.0_f32;
    let mut count = 0_u32;
    for y in y0..y1 {
        for x in x0..x1 {
            sum += relative_luminance(image.get_pixel(x, y).0);
            count += 1;
        }
    }
    (count > 0).then(|| sum / count as f32)
}

fn is_dark(color: [u8; 3]) -> bool {
    relative_luminance(color) < 0.5
}

/// WCAG 相对亮度。
pub fn relative_luminance(color: [u8; 3]) -> f32 {
    let channel = |value: u8| -> f32 {
        let value = value as f32 / 255.0;
        if value <= 0.03928 {
            value / 12.92
        } else {
            ((value + 0.055) / 1.055).powf(2.4)
        }
    };
    0.2126 * channel(color[0]) + 0.7152 * channel(color[1]) + 0.0722 * channel(color[2])
}

/// WCAG 对比度。
pub fn contrast_ratio(first: f32, second: f32) -> f32 {
    let (lighter, darker) = if first > second {
        (first, second)
    } else {
        (second, first)
    };
    (lighter + 0.05) / (darker + 0.05)
}

fn round_hundredths(value: f32) -> f32 {
    (value * 100.0).round() / 100.0
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::Rgb;

    fn solid(color: [u8; 3]) -> RgbImage {
        RgbImage::from_pixel(CANVAS_WIDTH, CANVAS_HEIGHT, Rgb(color))
    }

    #[test]
    fn a_flat_cream_surface_needs_dark_text_and_no_scrim() {
        let analysis = analyze(&solid([238, 232, 219]));
        assert_eq!(analysis.text_color, [20, 20, 20]);
        assert_eq!(analysis.scrim, 0.0);
        assert!(analysis.meets_contract(), "纯色背景不该需要蒙层");
    }

    #[test]
    fn a_flat_dark_surface_picks_light_text() {
        let analysis = analyze(&solid([28, 30, 34]));
        assert!(analysis.text_color[0] > 200, "深底应选浅色文字");
        assert!(analysis.meets_contract());
    }

    #[test]
    fn a_flat_mid_tone_needs_no_scrim_because_one_extreme_always_wins() {
        // 纯色面无论多灰，黑字或白字总有一边能到 4.5（最差约 4.58），所以纯色图不该要蒙层。
        let analysis = analyze(&solid([130, 130, 130]));
        assert_eq!(analysis.scrim, 0.0);
        assert!(analysis.meets_contract());
        assert!(!analysis.is_heavy_scrim());
    }

    #[test]
    fn a_region_with_both_dark_and_light_areas_asks_for_a_scrim() {
        // 安全区里同时有深色与浅色（真实插画的常态）：单一文字色必然有一半读不清。
        let mut image = solid([20, 20, 20]);
        for y in 300..1100 {
            for x in 600..1070 {
                image.put_pixel(x, y, Rgb([140, 140, 140]));
            }
        }
        let analysis = analyze(&image);
        assert!(analysis.scrim > 0.0, "深浅并存的区域必须给出蒙层");
        assert!(analysis.meets_contract());
    }

    #[test]
    fn a_single_dark_speck_does_not_force_a_scrim() {
        // 纸纹里的深色纤维是常态：逐像素判定会误报，瓦片均值不会。
        let mut image = solid([238, 232, 219]);
        image.put_pixel(500, 600, Rgb([10, 10, 10]));
        let analysis = analyze(&image);
        assert_eq!(analysis.scrim, 0.0, "一个斑点不该改变整张图的可读性判定");
        assert!(analysis.meets_contract());
    }

    #[test]
    fn a_black_and_white_split_still_asks_for_a_scrim() {
        let mut image = solid([255, 255, 255]);
        for y in 300..1100 {
            for x in 130..600 {
                image.put_pixel(x, y, Rgb([0, 0, 0]));
            }
        }
        let analysis = analyze(&image);
        assert!(analysis.scrim > 0.0, "黑白对分必须给蒙层");
        assert!(analysis.meets_contract());
    }

    #[test]
    fn heavy_scrims_are_flagged_above_the_threshold() {
        let heavy = Analysis {
            text_color: [20, 20, 20],
            scrim: HEAVY_SCRIM + 0.01,
            min_contrast: 4.6,
            regions: Vec::new(),
        };
        let mild = Analysis {
            text_color: [20, 20, 20],
            scrim: HEAVY_SCRIM - 0.01,
            min_contrast: 4.6,
            regions: Vec::new(),
        };
        assert!(heavy.is_heavy_scrim());
        assert!(!mild.is_heavy_scrim());
    }

    #[test]
    fn luminance_and_contrast_match_the_wcag_reference_values() {
        assert!((relative_luminance([255, 255, 255]) - 1.0).abs() < 1e-4);
        assert!(relative_luminance([0, 0, 0]).abs() < 1e-6);
        let ratio = contrast_ratio(1.0, 0.0);
        assert!((ratio - 21.0).abs() < 1e-3);
    }

    #[test]
    fn normalize_keeps_the_three_by_four_canvas() {
        let source = RgbImage::from_pixel(1536, 2048, Rgb([240, 240, 240]));
        let encoded = encode_png(&source).expect("encoded");
        let normalized = normalize_to_canvas(&encoded).expect("decoded");
        assert_eq!(normalized.dimensions(), (CANVAS_WIDTH, CANVAS_HEIGHT));
    }
}
