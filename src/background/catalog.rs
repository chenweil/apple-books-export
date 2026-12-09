//! 自定义背景库。
//!
//! 根目录固定为 `~/Library/Application Support/books-exporter/backgrounds/`，与语音状态
//! 根平级（`speech/`）。目录里是画布尺寸的 PNG 加一份 `index.json`；索引只记录元数据，
//! 不记录任何密钥。
//!
//! 生成结果按内容寻址：`id` 由「通道 + 模型 + 尺寸 + 模式 + 提示词」的哈希决定。同一句
//! 提示词再点一次生成会直接命中缓存，不重复消耗额度——两条通道都不是幂等的，重复请求
//! 就是重复计费。

use crate::background::analyze::Analysis;
use crate::background::provider::{ImageMode, ImageProvider};
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::fmt;
use std::fs;
use std::path::{Path, PathBuf};

/// 索引文件名。
pub const INDEX_FILE_NAME: &str = "index.json";
/// 索引格式版本。
pub const INDEX_VERSION: u32 = 1;

/// 一条自定义背景。
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct BackgroundEntry {
    /// 内容寻址 ID（16 位十六进制）。
    pub id: String,
    /// 展示名，可改。
    pub title: String,
    /// 通道标识。
    pub provider: String,
    /// 供应商模型 ID。
    pub model: String,
    /// 用法模式。
    pub mode: ImageMode,
    /// 实际发出的提示词。
    pub prompt: String,
    /// 供应商的提示词增强结果。
    #[serde(skip_serializing_if = "Option::is_none")]
    pub revised_prompt: Option<String>,
    /// 请求尺寸。
    pub size: String,
    /// 相对文件名。
    pub file: String,
    /// 创建时间。
    pub created_at: DateTime<Utc>,
    /// 建议文字色，`#RRGGBB`。
    pub text_color: String,
    /// 建议蒙层不透明度。
    pub scrim: f32,
    /// 套用建议后最差安全区对比度。
    pub min_contrast: f32,
    /// 供应商请求 ID。
    #[serde(skip_serializing_if = "Option::is_none")]
    pub request_id: Option<String>,
}

impl BackgroundEntry {
    /// 是否达到安全区契约。
    pub fn meets_contract(&self) -> bool {
        self.min_contrast >= crate::background::analyze::MIN_CONTRAST
    }
}

/// 索引文件。
#[derive(Debug, Clone, Serialize, Deserialize)]
struct IndexFile {
    version: u32,
    backgrounds: Vec<BackgroundEntry>,
}

/// 背景库。
pub struct BackgroundStore {
    root: PathBuf,
}

impl BackgroundStore {
    /// 由调用方注入的主目录推导状态根；测试可以完全隔离。
    pub fn from_home(home: &Path) -> Self {
        Self {
            root: home
                .join("Library")
                .join("Application Support")
                .join("books-exporter")
                .join("backgrounds"),
        }
    }

    /// 直接指定根目录。
    pub fn with_root(root: impl Into<PathBuf>) -> Self {
        Self { root: root.into() }
    }

    /// 状态根。
    pub fn root(&self) -> &Path {
        &self.root
    }

    /// 索引路径。
    pub fn index_path(&self) -> PathBuf {
        self.root.join(INDEX_FILE_NAME)
    }

    /// 某条背景的图片路径。
    pub fn file_path(&self, entry: &BackgroundEntry) -> PathBuf {
        self.root.join(&entry.file)
    }

    /// 读取索引。目录不存在时返回空列表，不创建目录。
    pub fn load(&self) -> Result<Vec<BackgroundEntry>, CatalogError> {
        let path = self.index_path();
        if !path.exists() {
            return Ok(Vec::new());
        }
        let content = fs::read_to_string(&path).map_err(|error| CatalogError::Unavailable {
            path: path.display().to_string(),
            message: error.to_string(),
        })?;
        let file: IndexFile =
            serde_json::from_str(&content).map_err(|error| CatalogError::Corrupt {
                message: format!("{}: {error}", path.display()),
            })?;
        Ok(file.backgrounds)
    }

    /// 写索引。
    fn save(&self, entries: &[BackgroundEntry]) -> Result<(), CatalogError> {
        fs::create_dir_all(&self.root).map_err(|error| CatalogError::Unavailable {
            path: self.root.display().to_string(),
            message: error.to_string(),
        })?;
        let file = IndexFile {
            version: INDEX_VERSION,
            backgrounds: entries.to_vec(),
        };
        let mut json =
            serde_json::to_string_pretty(&file).map_err(|error| CatalogError::Corrupt {
                message: error.to_string(),
            })?;
        json.push('\n');
        write_atomic(&self.index_path(), json.as_bytes())
    }

    /// 按 ID 查一条。
    pub fn get(&self, id: &str) -> Result<Option<BackgroundEntry>, CatalogError> {
        Ok(self.load()?.into_iter().find(|entry| entry.id == id))
    }

    /// 图片是否已经在盘上。
    pub fn has_image(&self, entry: &BackgroundEntry) -> bool {
        self.file_path(entry).is_file()
    }

    /// 写入一条背景：先落 PNG，再落索引。
    pub fn insert(&self, mut entry: BackgroundEntry, png: &[u8]) -> Result<PathBuf, CatalogError> {
        fs::create_dir_all(&self.root).map_err(|error| CatalogError::Unavailable {
            path: self.root.display().to_string(),
            message: error.to_string(),
        })?;
        entry.file = file_name(&entry.id);
        let path = self.file_path(&entry);
        write_atomic(&path, png)?;
        let mut entries = self.load()?;
        entries.retain(|existing| existing.id != entry.id);
        entries.push(entry);
        entries.sort_by(|left, right| right.created_at.cmp(&left.created_at));
        self.save(&entries)?;
        Ok(path)
    }

    /// 改名。只改展示名，不改 ID 与文件。
    pub fn rename(&self, id: &str, title: &str) -> Result<BackgroundEntry, CatalogError> {
        let title = title.trim();
        if title.is_empty() {
            return Err(CatalogError::Corrupt {
                message: "背景名不能为空".to_string(),
            });
        }
        let mut entries = self.load()?;
        let entry = entries
            .iter_mut()
            .find(|entry| entry.id == id)
            .ok_or_else(|| CatalogError::NotFound { id: id.to_string() })?;
        entry.title = title.to_string();
        let updated = entry.clone();
        self.save(&entries)?;
        Ok(updated)
    }

    /// 删除一条背景及其图片。
    pub fn delete(&self, id: &str) -> Result<BackgroundEntry, CatalogError> {
        let mut entries = self.load()?;
        let index = entries
            .iter()
            .position(|entry| entry.id == id)
            .ok_or_else(|| CatalogError::NotFound { id: id.to_string() })?;
        let entry = entries.remove(index);
        self.save(&entries)?;
        // 索引已经更新；文件删不掉只影响磁盘占用，不该让删除操作报失败。
        let _ = fs::remove_file(self.file_path(&entry));
        Ok(entry)
    }

    /// 用已有分析结果更新一条背景的可读性字段。
    pub fn apply_analysis(
        &self,
        id: &str,
        analysis: &Analysis,
    ) -> Result<BackgroundEntry, CatalogError> {
        let mut entries = self.load()?;
        let entry = entries
            .iter_mut()
            .find(|entry| entry.id == id)
            .ok_or_else(|| CatalogError::NotFound { id: id.to_string() })?;
        entry.text_color = hex_color(analysis.text_color);
        entry.scrim = analysis.scrim;
        entry.min_contrast = analysis.min_contrast;
        let updated = entry.clone();
        self.save(&entries)?;
        Ok(updated)
    }
}

/// 图片文件名。索引与生成流程共用，避免两处各拼一次。
pub fn file_name(id: &str) -> String {
    format!("bg-{id}.png")
}

/// 内容寻址 ID。
pub fn background_id(
    provider: ImageProvider,
    model: &str,
    size: &str,
    mode: ImageMode,
    prompt: &str,
) -> String {
    let mut hasher = Sha256::new();
    hasher.update(provider.as_str().as_bytes());
    hasher.update(b"|");
    hasher.update(model.as_bytes());
    hasher.update(b"|");
    hasher.update(size.as_bytes());
    hasher.update(b"|");
    hasher.update(mode.as_str().as_bytes());
    hasher.update(b"|");
    hasher.update(prompt.as_bytes());
    let digest = hasher.finalize();
    digest
        .iter()
        .take(8)
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

/// 把 sRGB 转成 `#RRGGBB`。
pub fn hex_color(color: [u8; 3]) -> String {
    format!("#{:02X}{:02X}{:02X}", color[0], color[1], color[2])
}

fn write_atomic(path: &Path, bytes: &[u8]) -> Result<(), CatalogError> {
    let temp = path.with_extension("tmp");
    fs::write(&temp, bytes).map_err(|error| CatalogError::Unavailable {
        path: temp.display().to_string(),
        message: error.to_string(),
    })?;
    fs::rename(&temp, path).map_err(|error| CatalogError::Unavailable {
        path: path.display().to_string(),
        message: error.to_string(),
    })
}

/// 背景库错误。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CatalogError {
    /// 目录或文件不可用。
    Unavailable { path: String, message: String },
    /// 索引损坏。
    Corrupt { message: String },
    /// 找不到指定 ID。
    NotFound { id: String },
}

impl fmt::Display for CatalogError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Unavailable { path, message } => {
                write!(formatter, "背景库不可用：{path}（{message}）")
            }
            Self::Corrupt { message } => write!(formatter, "背景索引损坏：{message}"),
            Self::NotFound { id } => write!(formatter, "找不到背景：{id}"),
        }
    }
}

impl std::error::Error for CatalogError {}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::background::analyze::{default_regions, Analysis, RegionContrast};
    use tempfile::TempDir;

    fn entry(id: &str) -> BackgroundEntry {
        BackgroundEntry {
            id: id.to_string(),
            title: "纸纹".to_string(),
            provider: "modelscope".to_string(),
            model: "MiniMax/MiniMax-H3-Image".to_string(),
            mode: ImageMode::Texture,
            prompt: "paper".to_string(),
            revised_prompt: None,
            size: "1536x2048".to_string(),
            file: String::new(),
            created_at: Utc::now(),
            text_color: "#141414".to_string(),
            scrim: 0.0,
            min_contrast: 9.0,
            request_id: None,
        }
    }

    #[test]
    fn ids_are_content_addressed_and_stable() {
        let first = background_id(
            ImageProvider::ModelScope,
            "MiniMax/MiniMax-H3-Image",
            "1536x2048",
            ImageMode::Texture,
            "paper",
        );
        let second = background_id(
            ImageProvider::ModelScope,
            "MiniMax/MiniMax-H3-Image",
            "1536x2048",
            ImageMode::Texture,
            "paper",
        );
        assert_eq!(first, second);
        assert_eq!(first.len(), 16);
        let other = background_id(
            ImageProvider::MiniMax,
            "MiniMax-H3-Image",
            "1536x2048",
            ImageMode::Texture,
            "paper",
        );
        assert_ne!(first, other, "换通道就是另一条背景");
    }

    #[test]
    fn insert_list_rename_delete_round_trip() {
        let temp = TempDir::new().expect("temp");
        let store = BackgroundStore::from_home(temp.path());
        assert!(store.load().expect("empty").is_empty());

        let path = store.insert(entry("aaaa"), b"png-bytes").expect("insert");
        assert!(path.is_file());
        assert_eq!(path.file_name().unwrap(), "bg-aaaa.png");

        let listed = store.load().expect("listed");
        assert_eq!(listed.len(), 1);
        assert_eq!(listed[0].file, "bg-aaaa.png");

        let renamed = store.rename("aaaa", "旧纸").expect("rename");
        assert_eq!(renamed.title, "旧纸");

        let deleted = store.delete("aaaa").expect("delete");
        assert_eq!(deleted.id, "aaaa");
        assert!(!path.exists());
        assert!(store.load().expect("empty again").is_empty());
    }

    #[test]
    fn inserting_the_same_id_replaces_instead_of_duplicating() {
        let temp = TempDir::new().expect("temp");
        let store = BackgroundStore::from_home(temp.path());
        store.insert(entry("aaaa"), b"one").expect("first");
        store.insert(entry("aaaa"), b"two").expect("second");
        assert_eq!(store.load().expect("listed").len(), 1);
        assert_eq!(
            std::fs::read(store.root().join("bg-aaaa.png")).expect("bytes"),
            b"two"
        );
    }

    #[test]
    fn deleting_an_unknown_id_reports_not_found() {
        let temp = TempDir::new().expect("temp");
        let store = BackgroundStore::from_home(temp.path());
        assert_eq!(
            store.delete("nope"),
            Err(CatalogError::NotFound {
                id: "nope".to_string()
            })
        );
    }

    #[test]
    fn analysis_updates_only_the_readability_fields() {
        let temp = TempDir::new().expect("temp");
        let store = BackgroundStore::from_home(temp.path());
        store.insert(entry("aaaa"), b"png").expect("insert");
        let analysis = Analysis {
            text_color: [250, 250, 250],
            scrim: 0.25,
            min_contrast: 5.1,
            regions: default_regions()
                .iter()
                .map(|region| RegionContrast {
                    name: region.name,
                    min_contrast: 5.1,
                })
                .collect(),
        };
        let updated = store.apply_analysis("aaaa", &analysis).expect("applied");
        assert_eq!(updated.text_color, "#FAFAFA");
        assert_eq!(updated.scrim, 0.25);
        assert_eq!(updated.title, "纸纹", "改名不该被分析覆盖");
        assert!(updated.meets_contract());
    }

    #[test]
    fn hex_colors_are_uppercase_rrggbb() {
        assert_eq!(hex_color([20, 20, 20]), "#141414");
        assert_eq!(hex_color([255, 0, 128]), "#FF0080");
    }
}
