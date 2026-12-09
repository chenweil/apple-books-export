//! 背景提示词拼装。
//!
//! 实测结论直接决定了这里的写法（2026-12，两条通道各跑过）：
//!
//! - **中文提示词会把模型带进「卡片样机」模式**：一句「竖版阅读笔记卡片背景」直接
//!   生成了一张带假汉字排版的卡片。所以模板一律英文，中文输入只作为素材词拼接。
//! - 模型会把「card」理解成要画一张卡，于是这里统一说 "background for an editorial
//!   note page"，并强制 full-bleed。
//! - 负向约束必须写进正向提示词：魔搭通道的 `negative_prompt` 参数传了不生效。

use crate::background::provider::ImageMode;

/// 固定负向约束。
///
/// 每一项都来自实测失败：第 3 张试片在下方画了成排的假汉字，第 3 张还带了卡片边框。
pub const NEGATIVE_TAIL: &str = "No text, no letters, no numbers, no writing, no signature, \
no watermark, no logo, no border, no frame, no margins, no mockup, no card, no poster.";

/// 风格预设。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StylePreset {
    /// 纸张纹理。
    Paper,
    /// 水彩晕染。
    Watercolor,
    /// 柔和渐变。
    Gradient,
    /// 植物线稿。
    Botanical,
    /// 夜色。
    Night,
    /// 石纹。
    Stone,
    /// 拼贴。
    Collage,
}

impl StylePreset {
    /// 全部预设，按 CLI 展示顺序。
    pub const ALL: [Self; 7] = [
        Self::Paper,
        Self::Watercolor,
        Self::Gradient,
        Self::Botanical,
        Self::Night,
        Self::Stone,
        Self::Collage,
    ];

    /// 稳定标识。
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Paper => "paper",
            Self::Watercolor => "watercolor",
            Self::Gradient => "gradient",
            Self::Botanical => "botanical",
            Self::Night => "night",
            Self::Stone => "stone",
            Self::Collage => "collage",
        }
    }

    /// 解析用户输入。
    pub fn parse(value: &str) -> Option<Self> {
        match value.trim().to_ascii_lowercase().as_str() {
            "paper" | "纸纹" => Some(Self::Paper),
            "watercolor" | "水彩" => Some(Self::Watercolor),
            "gradient" | "渐变" => Some(Self::Gradient),
            "botanical" | "植物" => Some(Self::Botanical),
            "night" | "夜色" => Some(Self::Night),
            "stone" | "石纹" => Some(Self::Stone),
            "collage" | "拼贴" => Some(Self::Collage),
            _ => None,
        }
    }

    /// 人类可读名称。
    pub const fn display_name(self) -> &'static str {
        match self {
            Self::Paper => "纸纹",
            Self::Watercolor => "水彩",
            Self::Gradient => "渐变",
            Self::Botanical => "植物",
            Self::Night => "夜色",
            Self::Stone => "石纹",
            Self::Collage => "拼贴",
        }
    }

    /// 英文风格片段。
    pub const fn fragment(self) -> &'static str {
        match self {
            Self::Paper => {
                "warm handmade paper with visible fibers, faint flecks and a soft deckled grain"
            }
            Self::Watercolor => {
                "soft watercolor washes with bleeding edges, wet-on-wet blooms and paper grain"
            }
            Self::Gradient => {
                "a smooth muted gradient of layered translucent color fields, no visible strokes"
            }
            Self::Botanical => {
                "sparse botanical line drawings on textured paper, thin ink strokes, lots of empty space"
            }
            Self::Night => {
                "a quiet night scene in deep indigo and dusty violet, faint stars, soft haze, very low contrast"
            }
            Self::Stone => {
                "pale weathered stone with fine mineral speckle and matte chalky surface"
            }
            Self::Collage => {
                "torn paper collage of muted color blocks with soft fiber edges and visible layering"
            }
        }
    }
}

/// 拼出一条完整提示词。
///
/// `subject` 是用户补充的描述，可以是中文——模型对短中文名词通常还能理解，但**整句中文
/// 会把模型带偏**，所以这里把素材词夹在英文骨架里，不整段翻译。
pub fn compose(mode: ImageMode, style: StylePreset, subject: Option<&str>) -> String {
    let subject = subject
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .map(|value| format!(" Subject note: {value}."))
        .unwrap_or_default();
    // 风格片段是独立小句，拼进正文时首字母大写。
    let style = capitalize_first(style.fragment());
    let body = match mode {
        ImageMode::Texture => format!(
            "Full-bleed vertical background surface for an editorial note page. \
{style}.{subject} The surface fills the entire frame edge to edge, even soft lighting, \
very low contrast, no focus point, calm and uncluttered, muted palette. {NEGATIVE_TAIL}",
            style = style,
        ),
        ImageMode::Illustration => format!(
            "Full-bleed vertical background image for an editorial note page. \
{style}.{subject} The scene fills the entire frame edge to edge, the middle and lower third \
stays calm, pale and low-detail so text can be placed over it, overall low contrast, \
muted palette. {NEGATIVE_TAIL}",
            style = style,
        ),
    };
    // 模板里换了行，实际发出的提示词压成单行。
    body.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn capitalize_first(text: &str) -> String {
    let mut characters = text.chars();
    match characters.next() {
        Some(first) => first.to_uppercase().collect::<String>() + characters.as_str(),
        None => String::new(),
    }
}

/// 文本里是否含中日韩字符。
///
/// 只用来提示「整句中文会出假字」，不做翻译，也不阻断生成。
pub fn contains_cjk(text: &str) -> bool {
    text.chars().any(|character| {
        matches!(character as u32,
            0x3000..=0x303F | 0x3040..=0x30FF | 0x3400..=0x4DBF | 0x4E00..=0x9FFF | 0xF900..=0xFAFF | 0xFF00..=0xFFEF)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_style_parses_from_its_own_identifier_and_a_chinese_alias() {
        for style in StylePreset::ALL {
            assert_eq!(StylePreset::parse(style.as_str()), Some(style));
            assert_eq!(StylePreset::parse(style.display_name()), Some(style));
        }
        assert_eq!(StylePreset::parse("unknown"), None);
    }

    #[test]
    fn texture_prompts_carry_the_negative_tail_and_never_say_card() {
        let prompt = compose(ImageMode::Texture, StylePreset::Paper, None);
        assert!(prompt.contains(NEGATIVE_TAIL));
        assert!(prompt.contains("no card"), "必须显式排除卡片样机");
        assert!(!prompt.contains("background for a card"));
        assert!(prompt.starts_with("Full-bleed"));
        assert!(prompt.contains("very low contrast"));
    }

    #[test]
    fn illustration_prompts_reserve_a_low_detail_text_area() {
        let prompt = compose(ImageMode::Illustration, StylePreset::Night, None);
        assert!(prompt.contains("lower third stays calm"));
        assert!(prompt.contains(NEGATIVE_TAIL));
    }

    #[test]
    fn a_subject_is_embedded_without_breaking_the_single_line() {
        let prompt = compose(ImageMode::Texture, StylePreset::Stone, Some(" 海边礁石 "));
        assert!(prompt.contains("Subject note: 海边礁石."));
        assert!(!prompt.contains('\n'));
        assert!(!prompt.contains("  "), "空白必须压平");
    }

    #[test]
    fn blank_subjects_are_ignored() {
        let with = compose(ImageMode::Texture, StylePreset::Paper, Some("   "));
        let without = compose(ImageMode::Texture, StylePreset::Paper, None);
        assert_eq!(with, without);
    }

    #[test]
    fn cjk_detection_covers_chinese_punctuation() {
        assert!(contains_cjk("竖版背景"));
        assert!(contains_cjk("note，背景"));
        assert!(!contains_cjk("quiet evening desk"));
    }
}
