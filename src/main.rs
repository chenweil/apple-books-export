//! Apple Books Exporter - CLI Entry Point

use apple_books_exporter::speech::{
    self, machine as speech_machine, CachedVoiceCatalogSource, ProfileDraft, ProfileOutcome,
    SpeechError, SpeechStore, SpeechStoreError, VoiceCatalogResponse,
};
use apple_books_exporter::{
    build_enrich_prompt, generate_card, load_config, parse_llm_result, sanitize_filename,
    save_config, Annotation, AnnotationResponse, BookListResponse, CardStyle, DoctorResponse,
    ErrorResponse, ExportFormat, ExportResponse, ExportWriteError, LLMCache, LLMProvider,
    MachineError, DB,
};
use clap::{Parser, Subcommand};
use std::path::PathBuf;

/// 安全截断字符串（按字符数，不是字节数）
fn truncate_str(s: &str, max_chars: usize) -> String {
    if s.chars().count() > max_chars {
        s.chars().take(max_chars - 3).collect::<String>() + "..."
    } else {
        s.to_string()
    }
}

#[derive(Parser)]
#[command(name = "apple-books-exporter")]
#[command(about = "Export Apple Books notes and highlights to Markdown", long_about = None)]
#[command(version)]
struct Cli {
    #[command(subcommand)]
    command: Commands,

    /// 配置文件路径
    #[arg(long, default_value = "knowledge_config.json")]
    config: PathBuf,
}

#[derive(Subcommand)]
enum Commands {
    /// 列出所有有笔记的书籍
    List {
        /// 以稳定的机器可读 JSON 输出
        #[arg(long)]
        json: bool,
    },

    /// 获取一本书的标注详情
    Annotations {
        /// 书籍稳定标识
        #[arg(long)]
        asset_id: Option<String>,

        /// 以稳定的机器可读 JSON 输出
        #[arg(long)]
        json: bool,
    },

    /// 导出笔记为 Markdown
    Export {
        /// 书籍序号（人类 CLI）
        index: Option<usize>,

        /// 书籍稳定标识（机器 CLI）
        #[arg(long)]
        asset_id: Option<String>,

        /// 以稳定的机器可读 JSON 输出
        #[arg(long)]
        json: bool,

        /// 显式允许覆盖已有文件
        #[arg(long)]
        overwrite: bool,

        /// 输出目录
        #[arg(short, long)]
        output: Option<PathBuf>,

        /// 输出格式 (obsidian|markdown)
        #[arg(short, long, default_value = "obsidian")]
        format: String,
    },

    /// 诊断 binary 和 Apple Books 数据库可用性
    Doctor {
        /// 以稳定的机器可读 JSON 输出
        #[arg(long)]
        json: bool,
    },

    /// AI 增强笔记（调用 LLM）
    Enrich {
        /// 书籍序号
        book: usize,

        /// 处理单条笔记（1-based）
        #[arg(short, long)]
        index: Option<usize>,

        /// 处理整本书所有笔记
        #[arg(long)]
        all: bool,

        /// 强制重新生成（跳过缓存）
        #[arg(long)]
        force: bool,

        /// 输出目录
        #[arg(short, long)]
        output: Option<PathBuf>,

        /// 输出格式 (obsidian|markdown)
        #[arg(short, long, default_value = "obsidian")]
        format: String,
    },

    /// 导出图片卡片
    Card {
        /// 书籍序号
        book: usize,

        /// 处理单条笔记（1-based）
        #[arg(short, long)]
        index: Option<usize>,

        /// 批量导出所有笔记
        #[arg(long)]
        all: bool,

        /// 卡片样式 (dark|light|minimal)
        #[arg(short, long, default_value = "dark")]
        style: String,

        /// 输出目录
        #[arg(short, long)]
        output: Option<PathBuf>,
    },

    /// 查看缓存状态
    Cache {
        /// 书籍序号
        book: usize,
    },

    /// 语音功能（Voice Profile）
    Speech {
        #[command(subcommand)]
        command: SpeechCommands,
    },

    /// 生成并管理分享卡片的背景图（MiniMax-H3-Image）
    Background {
        #[command(subcommand)]
        command: BackgroundCommands,
    },

    /// 配置 LLM 和输出选项
    Config {
        /// LLM Base URL
        #[arg(long)]
        base_url: Option<String>,

        /// API Key
        #[arg(long)]
        api_key: Option<String>,

        /// Model name
        #[arg(long)]
        model: Option<String>,

        /// Provider name
        #[arg(long)]
        provider: Option<String>,
    },
}

#[derive(Subcommand)]
enum SpeechCommands {
    /// 浏览并缓存当前账号可用的 Voice Catalog
    Voices {
        /// 忽略 24 小时缓存并显式刷新
        #[arg(long)]
        refresh: bool,

        /// 只读地查看另一个 provider 的目录，不改变当前配置
        ///
        /// 切换渠道前需要先看到目标渠道有哪些音色，而 `set` 又要求音色必须对目标
        /// provider 可用——这是个鸡生蛋问题。这个参数只影响这一次查询，既不写配置，
        /// 也不写 Voice Profile，但会照常把目录按 provider 分别缓存。
        #[arg(long)]
        provider: Option<String>,

        /// 以指定计费方式的密钥浏览目录，只读，不改变当前配置
        ///
        /// 订阅 Key 与按量 Key 存在不同的环境变量里，而 `--provider` 只覆盖 provider、
        /// 默认按按量计费取密钥名。没有这个参数，订阅 Key 在切换前既无法验证也无法浏览
        /// 目录——而 `set` 又要求音色对目标渠道可用。只对支持凭证选择的 provider 有效。
        #[arg(long)]
        credential: Option<String>,

        /// 以稳定的机器可读 JSON 输出
        #[arg(long)]
        json: bool,
    },

    /// 管理全局 Voice Profile
    Profile {
        #[command(subcommand)]
        command: SpeechProfileCommands,
    },

    /// 维护本机自定义音色（ID + 名字），不联网浏览目录
    ///
    /// 用于目录里没有、但用户知道 ID 的音色：公共音色库有上千条，`speech voices`
    /// 只取一页。`add` 会先向供应商核实这个 ID，核实不通过就不会保存。
    /// 自定义条目会并入该渠道的 Voice Catalog，因此 `profile set` 与生成都能看到它们。
    Voice {
        #[command(subcommand)]
        command: SpeechVoiceCommands,
    },

    /// 为一个 Annotation 的高亮或笔记生成并缓存一个 Speech Clip
    Generate {
        /// 书籍显示序号（人类 CLI；1-based）
        #[arg(value_name = "BOOK_INDEX")]
        book_index: Option<usize>,

        /// Annotation 显示序号（人类 CLI；1-based）
        #[arg(long, value_name = "ANNOTATION_INDEX")]
        annotation: Option<usize>,

        /// 书籍稳定 ID（机器 CLI）
        #[arg(long)]
        asset_id: Option<String>,

        /// Annotation 稳定 ID（机器 CLI）
        #[arg(long)]
        annotation_id: Option<String>,

        /// 内容部分：highlight 或 note
        #[arg(long)]
        content: Option<String>,

        /// 覆盖音色 ID（精确匹配）
        #[arg(long)]
        voice_id: Option<String>,

        /// 覆盖语速，0.5-2.0
        #[arg(long, allow_hyphen_values = true)]
        speed: Option<String>,

        /// 覆盖音量，0.01-10.0
        #[arg(long, allow_hyphen_values = true)]
        volume: Option<String>,

        /// 覆盖声调，-12 到 12
        #[arg(long, allow_hyphen_values = true)]
        pitch: Option<String>,

        /// 显式越过 unknown gate 并替换有效缓存
        #[arg(long)]
        regenerate: bool,

        /// 已导出这本书的书籍导出根目录（不是 assets/audio/ 本身）
        ///
        /// 缓存没有这个 clip 时，从这里恢复已验证的 Exported Speech Clip：0 次
        /// provider 调用、不创建 Speech Attempt。验证通过后刷新 locator 投影。
        #[arg(long, value_name = "BOOK_EXPORT_DIRECTORY")]
        export_root: Option<PathBuf>,

        /// 以稳定的机器可读 JSON 输出
        #[arg(long)]
        json: bool,
    },

    /// 播放一个已接受并通过校验的 Cached Speech Clip（不联网）
    Play {
        /// 完整 clip ID（64 位小写 sha256 hex）
        #[arg(long, value_name = "CLIP_ID")]
        clip_id: String,

        /// 已导出这本书的书籍导出根目录（不是 assets/audio/ 本身）
        ///
        /// 缓存没有这个 clip 时，作为 Active Exported Speech Clip 的候选根；导出
        /// 目录被搬动后用它刷新 locator 投影。
        #[arg(long, value_name = "BOOK_EXPORT_DIRECTORY")]
        export_root: Option<PathBuf>,

        /// 以稳定的机器可读 JSON 输出；只返回路径与来源，不启动播放器
        #[arg(long)]
        json: bool,
    },

    /// 把一个已校验的 Cached Speech Clip 原子复制到书籍导出目录并更新导出清单（不联网）
    Export {
        /// 完整 clip ID（64 位小写 sha256 hex）
        #[arg(long, value_name = "CLIP_ID")]
        clip_id: String,

        /// 已选择书籍的导出根目录（不是 assets/audio/ 本身）
        #[arg(long, value_name = "BOOK_EXPORT_DIRECTORY")]
        output: PathBuf,

        /// 显式允许替换同一路径上内容不同的音频
        #[arg(long)]
        overwrite: bool,

        /// 以稳定的机器可读 JSON 输出
        #[arg(long)]
        json: bool,
    },

    /// 管理本地 Cached Speech Clip（可淘汰缓存与无有效音频的阻塞门）
    Cache {
        #[command(subcommand)]
        command: SpeechCacheCommands,
    },

    /// 管理 Speech Attempt History（metadata-only，默认保留 90 天）
    History {
        #[command(subcommand)]
        command: SpeechHistoryCommands,
    },
}

#[derive(Subcommand)]
enum SpeechCacheCommands {
    /// 显示 Cached Speech Clip 的预算、占用与异常 entry（只读，不联网）
    Status {
        /// 以稳定的机器可读 JSON 输出
        #[arg(long)]
        json: bool,
    },

    /// 删除可淘汰 Cached Speech Clip，并显式清除没有有效音频的阻塞门；跳过正在生成/播放/导出或持锁 entry
    Clear {
        /// 以稳定的机器可读 JSON 输出
        #[arg(long)]
        json: bool,
    },
}

#[derive(Subcommand)]
enum SpeechHistoryCommands {
    /// 只删除 attempt history；不清缓存、不清 unknown gate、不碰用户导出
    Clear {
        /// 以稳定的机器可读 JSON 输出
        #[arg(long)]
        json: bool,
    },
}

#[derive(Subcommand)]
enum SpeechVoiceCommands {
    /// 列出本机保存的自定义音色
    List {
        /// 只看某个渠道（默认当前配置的渠道）
        #[arg(long)]
        provider: Option<String>,

        /// 以稳定的机器可读 JSON 输出
        #[arg(long)]
        json: bool,
    },

    /// 加入一个音色（会先向供应商核实这个 ID）
    Add {
        /// 供应商的音色 ID（Fish Audio 是模型 ID）
        voice_id: String,

        /// 下拉框里显示的名字；不填就用供应商返回的标题
        #[arg(long)]
        name: Option<String>,

        /// 加到哪个渠道（默认当前配置的渠道）
        #[arg(long)]
        provider: Option<String>,

        /// 以稳定的机器可读 JSON 输出
        #[arg(long)]
        json: bool,
    },

    /// 移除一个自定义音色（不联网，幂等）
    Remove {
        /// 要移除的音色 ID
        voice_id: String,

        /// 从哪个渠道移除（默认当前配置的渠道）
        #[arg(long)]
        provider: Option<String>,

        /// 以稳定的机器可读 JSON 输出
        #[arg(long)]
        json: bool,
    },
}

#[derive(Subcommand)]
enum SpeechProfileCommands {
    /// 显示全局 Voice Profile（不联网，不写文件）
    Show {
        /// 以稳定的机器可读 JSON 输出
        #[arg(long)]
        json: bool,
    },

    /// 设置全局 Voice Profile（本地校验，不联网）
    Set {
        /// Speech Provider（senseaudio 或 minimax）
        #[arg(long)]
        provider: Option<String>,

        /// 模型名
        #[arg(long)]
        model: Option<String>,

        /// 具体音色 ID（必填，精确匹配，不做模糊匹配）
        #[arg(long)]
        voice_id: Option<String>,

        /// 情感展示标签（provider 拥有，不进入供应商请求）
        #[arg(long)]
        emotion_label: Option<String>,

        /// 风格展示标签（provider 拥有，不进入供应商请求）
        #[arg(long)]
        style_label: Option<String>,

        /// 语速，0.5-2.0，最多两位小数
        // allow_hyphen_values 让负值和非法前缀进入本地校验，得到稳定结构化错误，
        // 而不是被 clap 当成未知 flag。
        #[arg(long, allow_hyphen_values = true)]
        speed: Option<String>,

        /// 音量，0.01-10.0，最多两位小数
        #[arg(long, allow_hyphen_values = true)]
        volume: Option<String>,

        /// 声调，-12 到 12 的整数
        #[arg(long, allow_hyphen_values = true)]
        pitch: Option<String>,

        /// API Key 环境变量名（只保存名字，不保存密钥）
        #[arg(long)]
        api_key_env: Option<String>,

        /// 凭证种类：api_points（按量计费 API Key）或 subscription（订阅 Key）
        ///
        /// 目前只有 minimax 支持；两种凭证在 HTTP 层都是同一个 Bearer 头，
        /// 区别只在计费侧。不显式指定 --api-key-env 时，切换凭证会自动切到对应的默认环境变量名。
        #[arg(long, allow_hyphen_values = true)]
        credential: Option<String>,

        /// 以稳定的机器可读 JSON 输出
        #[arg(long)]
        json: bool,
    },

    /// 恢复默认全局 Voice Profile（不联网）
    Reset {
        /// 以稳定的机器可读 JSON 输出
        #[arg(long)]
        json: bool,
    },
}

#[derive(Subcommand)]
enum BackgroundCommands {
    /// 生成一张背景图；命中缓存时不请求供应商，也不计费
    Generate {
        /// 完整提示词（建议英文）；省略时用 --style/--mode/--subject 拼装
        #[arg(long)]
        prompt: Option<String>,

        /// 补充素材描述，可为中文短语
        #[arg(long)]
        subject: Option<String>,

        /// 风格预设：paper|watercolor|gradient|botanical|night|stone|collage
        #[arg(long, default_value = "paper")]
        style: String,

        /// 用法模式：texture|illustration
        #[arg(long, default_value = "texture")]
        mode: String,

        /// 通道：modelscope|minimax
        #[arg(long, default_value = "modelscope")]
        provider: String,

        /// 展示名
        #[arg(long)]
        title: Option<String>,

        /// 覆盖请求尺寸（仅联调用；魔搭每边上限 2048）
        #[arg(long)]
        size: Option<String>,

        /// 以稳定的机器可读 JSON 输出
        #[arg(long)]
        json: bool,
    },

    /// 只打印将要发送的提示词，不生成
    Prompt {
        /// 风格预设
        #[arg(long, default_value = "paper")]
        style: String,

        /// 用法模式
        #[arg(long, default_value = "texture")]
        mode: String,

        /// 补充素材描述
        #[arg(long)]
        subject: Option<String>,

        /// 以稳定的机器可读 JSON 输出
        #[arg(long)]
        json: bool,
    },

    /// 列出本地背景库
    List {
        /// 以稳定的机器可读 JSON 输出
        #[arg(long)]
        json: bool,
    },

    /// 修改背景展示名
    Rename {
        /// 背景 ID
        id: String,
        /// 新名字
        title: String,
        /// 以稳定的机器可读 JSON 输出
        #[arg(long)]
        json: bool,
    },

    /// 删除一条背景（索引与 PNG）
    Delete {
        /// 背景 ID
        id: String,
        /// 以稳定的机器可读 JSON 输出
        #[arg(long)]
        json: bool,
    },

    /// 按当前算法重新分析一条已存背景并更新索引
    ///
    /// 生成时算好的文字色与蒙层会存进索引；分析算法改进后（例如采样从逐像素改为瓦片
    /// 均值），旧条目需要重算。重算只读本地 PNG，不联网、不计费。
    Reanalyze {
        /// 背景 ID
        id: String,
        /// 以稳定的机器可读 JSON 输出
        #[arg(long)]
        json: bool,
    },

    /// 分析一张 PNG 的安全区对比度，不联网、不落库
    Analyze {
        /// PNG 路径
        path: PathBuf,
        /// 以稳定的机器可读 JSON 输出
        #[arg(long)]
        json: bool,
    },
}

#[tokio::main]
async fn main() {
    let cli = Cli::parse();

    let result = match cli.command {
        Commands::List { json: true } => {
            return finish_machine(cmd_list_json());
        }
        Commands::List { json: false } => cmd_list(false),
        Commands::Annotations {
            asset_id,
            json: true,
        } => {
            return finish_machine(cmd_annotations_json(asset_id.as_deref()));
        }
        Commands::Annotations {
            asset_id,
            json: false,
        } => match asset_id {
            Some(asset_id) => cmd_annotations(&asset_id),
            None => Err(anyhow::anyhow!("请提供 --asset-id")),
        },
        Commands::Export {
            index,
            asset_id,
            json: true,
            overwrite,
            output,
            format,
        } => {
            if index.is_some() {
                return finish_machine(Err(MachineError::invalid_argument(
                    "The JSON export command does not accept a positional book index.",
                )));
            }
            return finish_machine(cmd_export_json(
                asset_id.as_deref(),
                output,
                &format,
                overwrite,
            ));
        }
        Commands::Export {
            index,
            asset_id,
            json: false,
            overwrite,
            output,
            format,
        } => {
            if asset_id.is_some() {
                Err(anyhow::anyhow!("--asset-id 需要与 --json 一起使用"))
            } else if overwrite {
                Err(anyhow::anyhow!("--overwrite 仅用于 JSON 导出入口"))
            } else {
                match index {
                    Some(index) => cmd_export(index, output, &format),
                    None => Err(anyhow::anyhow!("请提供书籍序号")),
                }
            }
        }
        Commands::Doctor { json: true } => {
            return finish_machine(cmd_doctor_json());
        }
        Commands::Doctor { json: false } => cmd_doctor(),
        Commands::Enrich {
            book,
            index: single_index,
            all,
            force,
            output,
            format,
        } => cmd_enrich(&cli.config, book, single_index, all, force, output, &format).await,
        Commands::Card {
            book,
            index: single_index,
            all,
            style,
            output,
        } => cmd_card(&cli.config, book, single_index, all, &style, output),
        Commands::Cache { book } => cmd_cache(&cli.config, book),
        Commands::Speech { command } => cmd_speech(command).await,
        Commands::Background { command } => cmd_background(command).await,
        Commands::Config {
            base_url,
            api_key,
            model,
            provider,
        } => cmd_config(&cli.config, base_url, api_key, model, provider),
    };

    if let Err(error) = result {
        eprintln!("Error: {error:#}");
        std::process::exit(1);
    }
}

fn finish_machine(result: Result<String, MachineError>) {
    match result {
        Ok(json) => println!("{json}"),
        Err(error) => {
            let response = ErrorResponse::new(error);
            match serde_json::to_string(&response) {
                Ok(json) => eprintln!("{json}"),
                Err(_) => eprintln!(
                    "{{\"schema_version\":1,\"error\":{{\"code\":\"PROTOCOL_SERIALIZATION_FAILED\",\"message\":\"Failed to serialize machine error response.\"}}}}"
                ),
            }
            std::process::exit(1);
        }
    }
}

/// 输出失败 JSON 到 stderr 并以非零状态退出；用于 already-known 失败路径。
fn fail_machine(error: MachineError) -> ! {
    finish_machine(Err(error));
    std::process::exit(1);
}

async fn cmd_speech(command: SpeechCommands) -> anyhow::Result<()> {
    match command {
        SpeechCommands::Voices {
            refresh,
            provider,
            credential,
            json: true,
        } => {
            finish_machine(
                speech_voices_json(refresh, provider.as_deref(), credential.as_deref()).await,
            );
            Ok(())
        }
        SpeechCommands::Voices {
            refresh,
            provider,
            credential,
            json: false,
        } => cmd_speech_voices(refresh, provider.as_deref(), credential.as_deref()).await,
        SpeechCommands::Voice { command } => cmd_speech_voice(command).await,
        SpeechCommands::Profile { command } => match command {
            SpeechProfileCommands::Show { json: true } => {
                finish_machine(speech_profile_show_json());
                Ok(())
            }
            SpeechProfileCommands::Show { json: false } => cmd_speech_profile_show(),
            SpeechProfileCommands::Set {
                provider,
                model,
                voice_id,
                emotion_label,
                style_label,
                speed,
                volume,
                pitch,
                api_key_env,
                credential,
                json,
            } => {
                let draft = ProfileDraft {
                    provider,
                    model,
                    voice_id,
                    emotion_label,
                    style_label,
                    speed,
                    volume,
                    pitch,
                    api_key_env,
                    credential,
                };
                if json {
                    finish_machine(speech_profile_set_json(draft));
                    Ok(())
                } else {
                    cmd_speech_profile_set(draft)
                }
            }
            SpeechProfileCommands::Reset { json: true } => {
                finish_machine(speech_profile_reset_json());
                Ok(())
            }
            SpeechProfileCommands::Reset { json: false } => cmd_speech_profile_reset(),
        },
        SpeechCommands::Generate {
            book_index,
            annotation,
            asset_id,
            annotation_id,
            content,
            voice_id,
            speed,
            volume,
            pitch,
            regenerate,
            export_root,
            json,
        } => {
            let arguments = GenerateArguments {
                book_index,
                annotation,
                asset_id,
                annotation_id,
                content,
                voice_id,
                speed,
                volume,
                pitch,
                regenerate,
                export_root,
                json,
            };
            cmd_speech_generate(arguments).await
        }
        SpeechCommands::Play {
            clip_id,
            export_root,
            json,
        } => cmd_speech_play(&clip_id, export_root.as_deref(), json),
        SpeechCommands::Export {
            clip_id,
            output,
            overwrite,
            json,
        } => cmd_speech_export(&clip_id, &output, overwrite, json),
        SpeechCommands::Cache { command } => match command {
            SpeechCacheCommands::Status { json: true } => {
                finish_machine(speech_cache_status_json());
                Ok(())
            }
            SpeechCacheCommands::Status { json: false } => cmd_speech_cache_status(),
            SpeechCacheCommands::Clear { json: true } => {
                finish_machine(speech_cache_clear_json());
                Ok(())
            }
            SpeechCacheCommands::Clear { json: false } => cmd_speech_cache_clear(),
        },
        SpeechCommands::History { command } => match command {
            SpeechHistoryCommands::Clear { json: true } => {
                finish_machine(speech_history_clear_json());
                Ok(())
            }
            SpeechHistoryCommands::Clear { json: false } => cmd_speech_history_clear(),
        },
    }
}

/// `speech generate` 的原始 CLI 参数；human/machine 分流在 use case 之前完成。
struct GenerateArguments {
    book_index: Option<usize>,
    annotation: Option<usize>,
    asset_id: Option<String>,
    annotation_id: Option<String>,
    content: Option<String>,
    voice_id: Option<String>,
    speed: Option<String>,
    volume: Option<String>,
    pitch: Option<String>,
    regenerate: bool,
    export_root: Option<PathBuf>,
    json: bool,
}

impl GenerateArguments {
    /// 人类模式与机器模式的参数互斥检查，冲突返回稳定的 `INVALID_ARGUMENT`。
    fn conflict(&self) -> Option<String> {
        if self.json {
            if self.book_index.is_some() {
                return Some("The JSON generate command does not accept a positional book index; use --asset-id.".to_string());
            }
            if self.annotation.is_some() {
                return Some(
                    "The JSON generate command does not accept --annotation; use --annotation-id."
                        .to_string(),
                );
            }
        } else {
            if self.asset_id.is_some() {
                return Some(
                    "--asset-id 需要与 --json 一起使用；人类模式请用书籍显示序号。".to_string(),
                );
            }
            if self.annotation_id.is_some() {
                return Some(
                    "--annotation-id 需要与 --json 一起使用；人类模式请用 --annotation。"
                        .to_string(),
                );
            }
        }
        None
    }

    fn overrides(&self) -> speech::GenerationOverrides {
        speech::GenerationOverrides {
            voice_id: self.voice_id.clone(),
            speed: self.speed.clone(),
            volume: self.volume.clone(),
            pitch: self.pitch.clone(),
        }
    }
}

/// `speech generate`：先做 human/machine 分流，再进入同一个稳定身份合同。
async fn cmd_speech_generate(arguments: GenerateArguments) -> anyhow::Result<()> {
    if let Some(message) = arguments.conflict() {
        if arguments.json {
            fail_machine(MachineError::invalid_argument(message));
        }
        anyhow::bail!(message);
    }

    let content_kind = match arguments.content.as_deref() {
        Some(raw) => match speech::SpeechContentKind::parse(raw) {
            Some(kind) => kind,
            None => {
                let message = format!("--content 必须是 highlight 或 note，收到 '{raw}'");
                if arguments.json {
                    fail_machine(MachineError::invalid_argument(message));
                }
                anyhow::bail!(message);
            }
        },
        None => {
            let message = "--content 必须是 highlight 或 note".to_string();
            if arguments.json {
                fail_machine(MachineError::invalid_argument(message));
            }
            anyhow::bail!(message);
        }
    };

    let (asset_id, annotation_id) = if arguments.json {
        let missing = || {
            anyhow::anyhow!(
                "The JSON generate command requires --asset-id, --annotation-id and --content."
            )
        };
        let asset_id = arguments.asset_id.clone().ok_or_else(missing)?;
        let annotation_id = arguments.annotation_id.clone().ok_or_else(missing)?;
        (asset_id, annotation_id)
    } else {
        let book_index = match arguments.book_index {
            Some(index) => index,
            None => fail_machine(MachineError::invalid_argument(
                "人类模式需要书籍显示序号：speech generate BOOK_INDEX --annotation N --content KIND",
            )),
        };
        let annotation_index = match arguments.annotation {
            Some(index) => index,
            None => fail_machine(MachineError::invalid_argument(
                "人类模式需要 --annotation 显示序号：speech generate BOOK_INDEX --annotation N --content KIND",
            )),
        };
        let db = DB::open_apple_books()?;
        let books = db.list_books()?;
        // 人类显示序号是 1-based：0、越界或缺失都必须是稳定错误，
        // 绝不能用 saturating_sub 悄悄落到第一个条目上产生付费错误目标。
        let book_index = match resolve_display_index(book_index, books.len(), "书籍") {
            Ok(index) => index,
            Err(error) => fail_machine(error),
        };
        let book = books
            .get(book_index)
            .ok_or_else(|| anyhow::anyhow!("无效的书籍序号：{book_index}"))?;
        let annotations = db.get_annotations(&book.asset_id)?;
        let annotation_index =
            match resolve_display_index(annotation_index, annotations.len(), "Annotation") {
                Ok(index) => index,
                Err(error) => fail_machine(error),
            };
        let annotation = annotations
            .get(annotation_index)
            .ok_or_else(|| anyhow::anyhow!("无效的 Annotation 序号：{annotation_index}"))?;
        (book.asset_id.clone(), annotation.id.clone())
    };

    // Speech 状态根与配置也必须在任何 provider 连接之前可用；machine 模式同样要拿到
    // 稳定的错误信封，而不是一句纯文本。
    let store = match speech_store() {
        Ok(store) => store,
        Err(error) => return Err(fail_speech_setup(error, arguments.json)),
    };
    let config = match store.load_config() {
        Ok(config) => config,
        Err(error) => {
            return Err(fail_speech_setup(
                SpeechError::Storage(error),
                arguments.json,
            ));
        }
    };
    let api_key = std::env::var(&config.api_key_env)
        .ok()
        .filter(|value| !value.trim().is_empty());
    // 渠道选择在这里发生：CLI 只认「当前配置指向的 provider」，不认某一家供应商。
    let adapter = speech::SpeechAdapter::build(&config).map_err(speech_error)?;
    // catalog 与合成用两个独立副本：两者都只为单次请求读取密钥。
    let catalog_adapter = adapter.clone();

    let outcome = speech::generate_clip(
        speech::GenerationInput {
            store,
            annotations: generation_annotations(&asset_id)?,
            request: speech::GenerationRequest {
                asset_id,
                annotation_id,
                content_kind: Some(content_kind),
                overrides: arguments.overrides(),
                regenerate: arguments.regenerate,
            },
            lock_timeout: speech_lock_timeout(),
            export_root: arguments.export_root.clone(),
        },
        api_key,
        chrono::Utc::now(),
        move || async move { catalog_adapter.fetch_catalog().await },
        move |request| async move { adapter.synthesize(&request).await },
    )
    .await;

    match outcome {
        Ok(outcome) => {
            if arguments.json {
                // finish_machine 在失败时退出进程；成功时返回后由调用方结束。
                finish_machine(Ok(serde_json::to_string(
                    &speech::SpeechGenerateResponse::new(outcome.to_receipt()),
                )
                .expect("serialize generate receipt")));
                return Ok(());
            } else {
                print_generate_outcome(&outcome);
            }
            Ok(())
        }
        Err(error) => {
            if arguments.json {
                fail_machine(speech_machine::with_provider(
                    speech_machine::generate_error_response(&error),
                    &configured_provider_label(None),
                ));
            }
            Err(speech_generate_error(error))
        }
    }
}

/// 只读取内容选择需要的 Annotation 行；不写入任何状态。
fn generation_annotations(asset_id: &str) -> anyhow::Result<Vec<Annotation>> {
    let db = DB::open_apple_books()?;
    db.get_annotations(asset_id)
        .map_err(|error| anyhow::anyhow!("无法读取 Annotation：{error}"))
}

/// Speech 状态根 / 配置不可用时的稳定失败：JSON 模式输出机器错误信封，
/// human 模式给出一句可读说明；两种情况都以非零状态退出，绝不 panic。
fn fail_speech_setup(error: SpeechError, json: bool) -> anyhow::Error {
    if json {
        fail_machine(speech_machine::error_response(&error));
    }
    speech_error(error)
}

/// 把人类显示序号（1-based）解析成 0-based 下标。///
/// 0、越界或缺失都返回稳定的 `INVALID_ARGUMENT` 错误，而不是 panic，也绝不像
/// `saturating_sub` 那样把 0 悄悄降级成第一个条目：那会让 `speech generate`
/// 对错误的书籍或 Annotation 发起付费请求。`len` 是当前列表长度，错误信息里
/// 给出合法范围，人类与机器调用方都能稳定解析。
fn resolve_display_index(index: usize, len: usize, label: &str) -> Result<usize, MachineError> {
    if index == 0 || index > len {
        return Err(MachineError::invalid_argument(format!(
            "无效的{label}序号：{index}；{label}显示序号必须是 1..={len} 之间的正整数。"
        )));
    }
    Ok(index - 1)
}

/// 人类可读的生成结果：显示内容类型、音色与字符估算，不输出完整 Speech Text。
fn print_generate_outcome(outcome: &speech::GenerateOutcome) {
    println!(
        "Speech Clip 已{}",
        match outcome.source {
            // 零 provider 调用：缓存命中或从已验证的导出音频恢复。
            speech::SpeechClipSource::Cache => "复用缓存",
            speech::SpeechClipSource::ExportRehydration => "从导出音频恢复缓存（未调用 provider）",
            speech::SpeechClipSource::Provider => "生成",
        }
    );
    println!("  Content: {}", outcome.content_kind.as_str());
    println!("  Voice ID: {}", outcome.profile.voice_id);
    println!(
        "  Speed: {}  Volume: {}  Pitch: {}",
        outcome.profile.speed, outcome.profile.volume, outcome.profile.pitch
    );
    println!(
        "  Characters: {} (estimated billing {})",
        outcome.billing.unicode_characters, outcome.billing.estimated_billing_characters
    );
    println!("  Source: {}", outcome.source.as_str());
    println!(
        "  Audio: {} ({} ms)",
        outcome.audio_path.display(),
        outcome.audio_duration_ms
    );
    if let Some(attempt_id) = outcome.attempt_id.as_deref() {
        println!("  Attempt: {attempt_id}");
    }
    if let Some(trace_id) = outcome.trace_id.as_deref() {
        println!("  Trace: {trace_id}");
    }
    for warning in &outcome.warnings {
        println!("  Warning [{}]: {}", warning.reason, warning.message);
    }
}

fn speech_generate_error(error: speech::GenerationError) -> anyhow::Error {
    anyhow::anyhow!(error.message())
}

/// 等待同 clip writer 锁的上限（毫秒）环境变量。
///
/// 只允许**缩短**生产默认值（[`speech::CLIP_LOCK_TIMEOUT`]）：测试与运维可以用它稳定
/// 触发 `SPEECH_IN_PROGRESS`，而无法把「不自动重放」的边界拖长或缩短到 0。
const SPEECH_LOCK_TIMEOUT_ENV: &str = "APPLE_BOOKS_SPEECH_LOCK_TIMEOUT_MS";

fn speech_lock_timeout() -> Option<std::time::Duration> {
    let raw = std::env::var(SPEECH_LOCK_TIMEOUT_ENV).ok()?;
    let milliseconds: u64 = raw.trim().parse().ok()?;
    let timeout = std::time::Duration::from_millis(milliseconds);
    let allowed = !timeout.is_zero() && timeout <= speech::CLIP_LOCK_TIMEOUT;
    allowed.then_some(timeout)
}

/// `speech play`：校验并播放一个已接受的 Cached Speech Clip；任何路径都不联网。
///
/// human / machine 分流发生在同一个 use case 之前：human 模式才启动 macOS 系统播放器，
/// `--json` 传入 [`speech::NeverPlayer`]——它一旦被调用就 panic，因此「machine 不启动
/// 播放器」是被证明的，而不是一句约定。
fn cmd_speech_play(
    clip_id: &str,
    export_root: Option<&std::path::Path>,
    json: bool,
) -> anyhow::Result<()> {
    let store = match speech_store() {
        Ok(store) => store,
        Err(error) => {
            if json {
                fail_machine(speech_machine::error_response(&error));
            }
            return Err(speech_error(error));
        }
    };
    let mode = if json {
        speech::PlayMode::Machine
    } else {
        speech::PlayMode::Human
    };
    let request = speech::PlayRequest {
        store,
        clip_id: clip_id.to_string(),
        mode,
        export_root: export_root.map(|root| root.to_path_buf()),
    };

    let (outcome, _guard) = if json {
        speech::play_clip(request, &speech::NeverPlayer, chrono::Utc::now())
    } else {
        speech::play_clip(request, &speech::AfplayPlayer, chrono::Utc::now())
    }
    .map_err(|error| {
        if json {
            fail_machine(speech_machine::play_error_response(&error));
        }
        anyhow::anyhow!("{}", error.message())
    })?;

    if json {
        let json = serde_json::to_string(&speech::SpeechPlayResponse::new(&outcome))
            .unwrap_or_else(|error| {
                fail_machine(MachineError::protocol_serialization_failed(
                    error.to_string(),
                ))
            });
        finish_machine(Ok(json));
        return Ok(());
    }
    println!("Speech Clip 已播放");
    println!("  Content: {}", outcome.content_kind.as_str());
    println!("  Clip ID: {}", outcome.clip_id);
    println!("  Source: {}", outcome.source.as_str());
    if let Some(origin) = outcome.export_origin {
        println!("  Export candidate: {}", origin.as_str());
    }
    for warning in &outcome.warnings {
        println!("  Warning [{}]: {}", warning.code, warning.message);
    }
    println!(
        "  Audio: {} ({} ms)",
        outcome.audio_path.display(),
        outcome.audio_duration_ms
    );
    Ok(())
}

/// `speech export`：把已校验的 Cached Speech Clip 原子复制到书籍导出目录并提交 manifest。
///
/// 任何路径都不联网；`speech export` 也**从不修改已有 Markdown**——音频链接由下一次
/// 常规 Markdown/Obsidian 导出读取 manifest 后生成。
fn cmd_speech_export(
    clip_id: &str,
    output: &std::path::Path,
    overwrite: bool,
    json: bool,
) -> anyhow::Result<()> {
    let store = match speech_store() {
        Ok(store) => store,
        Err(error) => {
            if json {
                fail_machine(speech_machine::error_response(&error));
            }
            return Err(speech_error(error));
        }
    };
    let request = speech::ExportRequest {
        store,
        clip_id: clip_id.to_string(),
        book_export_root: output.to_path_buf(),
        overwrite,
    };
    // guard 在整个导出期间持有（locks/<clip_id>.export），Drop 时释放。
    let (outcome, _guard) = speech::export_clip(request, chrono::Utc::now()).map_err(|error| {
        if json {
            fail_machine(speech_machine::export_error_response(&error));
        }
        anyhow::anyhow!("{}", error.message())
    })?;

    if json {
        let document = serde_json::to_string(&speech_machine::SpeechExportResponse::new(&outcome))
            .unwrap_or_else(|error| {
                fail_machine(MachineError::protocol_serialization_failed(
                    error.to_string(),
                ))
            });
        finish_machine(Ok(document));
        return Ok(());
    }
    println!(
        "Speech Clip 已{}",
        if outcome.reused {
            "复用导出"
        } else {
            "导出"
        }
    );
    println!("  Content: {}", outcome.content_kind.as_str());
    println!("  Clip ID: {}", outcome.clip_id);
    println!("  Audio: {}", outcome.relative_path);
    println!("  Active: {}", outcome.active_clip_id);
    if outcome.replaced {
        println!("  已按 --overwrite 替换同一路径上内容不同的音频");
    }
    println!("  下一次常规 Markdown/Obsidian 导出会写入该音频的相对链接");
    for warning in &outcome.warnings {
        println!("  [{}] {}", warning.code, warning.message);
    }
    Ok(())
}

/// `speech cache status --json`：只读的本地 budget / 占用视图，零 provider 连接。
fn speech_cache_status_json() -> Result<String, MachineError> {
    let store = speech_store().map_err(|error| speech_machine::error_response(&error))?;
    let report = speech::speech_cache_status(&store)
        .map_err(|error| speech_machine::error_response(&error))?;
    serde_json::to_string(&speech::SpeechCacheStatusResponse {
        schema_version: 1,
        receipt: speech::SpeechCacheStatusReceipt::new(&report),
    })
    .map_err(|error| MachineError::protocol_serialization_failed(error.to_string()))
}

fn cmd_speech_cache_status() -> anyhow::Result<()> {
    let store = speech_store().map_err(speech_error)?;
    let report = speech::speech_cache_status(&store).map_err(speech_error)?;
    println!("Speech Cache 状态");
    println!("  预算: {} bytes", report.budget_bytes);
    println!("  安全余量: {} bytes", report.safety_margin_bytes);
    println!("  可用预算: {} bytes", report.usable_budget_bytes);
    println!("  已占用: {} bytes", report.used_bytes);
    println!("  已接受 entry: {}", report.accepted_entries);
    println!("  无有效音频 entry: {}", report.absent_entries);
    println!("  阻塞中的 entry: {}", report.blocked_entries);
    println!("  损坏 entry: {}", report.corrupt_entries);
    println!("  占用中的 entry: {}", report.locked_entries);
    println!("  可回收孤立 version: {}", report.reclaimable_versions);
    for entry in &report.entries {
        let in_use = entry
            .in_use
            .map(|kind| kind.as_str())
            .unwrap_or("-")
            .to_string();
        println!(
            "  - {} status={} bytes={} in_use={}",
            entry.clip_id,
            entry.status.as_str(),
            entry.used_bytes,
            in_use
        );
        // 归属只在通过校验时才有。没有可校验的音频时 `clip_id` 什么都不指向，
        // 打印一个看似确定的归属会误导排障 —— 那一行必须和 `status` 一致。
        if let (Some(asset_id), Some(annotation_id), Some(content_kind)) = (
            entry.asset_id.as_deref(),
            entry.annotation_id.as_deref(),
            entry.content_kind,
        ) {
            let duration = entry
                .duration_ms
                .map(|ms| format!("{ms} ms"))
                .unwrap_or_else(|| "-".to_string());
            println!(
                "      书={asset_id} 标注={annotation_id} 内容={} 时长={duration}",
                content_kind.as_str()
            );
        }
    }
    Ok(())
}

/// `speech cache clear --json`：不联网，只维护本地 Speech 状态。
fn speech_cache_clear_json() -> Result<String, MachineError> {
    let store = speech_store().map_err(|error| speech_machine::error_response(&error))?;
    let report = speech::clear_speech_cache(&store, chrono::Utc::now())
        .map_err(|error| speech_machine::error_response(&error))?;
    serde_json::to_string(&speech::SpeechCacheClearResponse {
        schema_version: 1,
        receipt: speech::SpeechCacheClearReceipt::new(&report),
    })
    .map_err(|error| MachineError::protocol_serialization_failed(error.to_string()))
}

/// `speech history clear --json`：不联网，只删除 attempt history。
fn speech_history_clear_json() -> Result<String, MachineError> {
    let store = speech_store().map_err(|error| speech_machine::error_response(&error))?;
    let report = speech::clear_speech_history(&store, chrono::Utc::now())
        .map_err(|error| speech_machine::error_response(&error))?;
    serde_json::to_string(&speech::SpeechHistoryClearResponse {
        schema_version: 1,
        receipt: speech::SpeechHistoryClearReceipt::new(&report),
    })
    .map_err(|error| MachineError::protocol_serialization_failed(error.to_string()))
}

fn cmd_speech_cache_clear() -> anyhow::Result<()> {
    let store = speech_store().map_err(speech_error)?;
    let report = speech::clear_speech_cache(&store, chrono::Utc::now()).map_err(speech_error)?;
    println!("Speech Cache 已清理");
    println!("  Removed: {}", report.removed.len());
    println!("  Skipped (in use): {}", report.skipped.len());
    for skip in &report.skipped_reasons {
        println!("    {} ({})", skip.clip_id, skip.in_use.as_str());
    }
    println!(
        "  Cleared generation gates: {}",
        report.cleared_generation_gates
    );
    Ok(())
}

fn cmd_speech_history_clear() -> anyhow::Result<()> {
    let store = speech_store().map_err(speech_error)?;
    let report = speech::clear_speech_history(&store, chrono::Utc::now()).map_err(speech_error)?;
    println!("Speech Attempt History 已清理");
    println!("  Removed attempts: {}", report.removed_attempts);
    println!(
        "  Cleared generation gates: {}",
        report.cleared_generation_gates
    );
    Ok(())
}

/// Speech 状态根只由用户主目录推导，不跟随当前工作目录、`--config` 或导出目录。
fn speech_store() -> Result<SpeechStore, SpeechError> {
    let home = apple_books_exporter::home_dir().ok_or(SpeechError::Storage(
        SpeechStoreError::Unavailable {
            path: std::path::PathBuf::from("~"),
            message: "the user home directory is not available".to_string(),
        },
    ))?;
    Ok(SpeechStore::from_home(&home))
}

fn speech_profile_show_json() -> Result<String, MachineError> {
    let store = speech_store().map_err(|error| speech_machine::error_response(&error))?;
    let outcome =
        speech::show_profile(&store).map_err(|error| speech_machine::error_response(&error))?;
    serialize_profile_outcome(&outcome)
}

fn speech_profile_set_json(draft: ProfileDraft) -> Result<String, MachineError> {
    let store = speech_store().map_err(|error| speech_machine::error_response(&error))?;
    // Profile 只读缓存目录来源；不会刷新，也不会隐式请求供应商。
    let source = CachedVoiceCatalogSource::new(store.clone());
    let outcome = speech::set_profile(&store, &draft, &source, chrono::Utc::now())
        .map_err(|error| speech_machine::error_response(&error))?;
    serialize_profile_outcome(&outcome)
}

fn speech_profile_reset_json() -> Result<String, MachineError> {
    let store = speech_store().map_err(|error| speech_machine::error_response(&error))?;
    let outcome =
        speech::reset_profile(&store).map_err(|error| speech_machine::error_response(&error))?;
    serialize_profile_outcome(&outcome)
}

fn serialize_profile_outcome(outcome: &ProfileOutcome) -> Result<String, MachineError> {
    serde_json::to_string(&outcome.to_machine_response())
        .map_err(|error| MachineError::protocol_serialization_failed(error.to_string()))
}

fn cmd_speech_profile_show() -> anyhow::Result<()> {
    let outcome =
        speech::show_profile(&speech_store().map_err(speech_error)?).map_err(speech_error)?;
    print_profile_outcome("Voice Profile", &outcome);
    Ok(())
}

fn cmd_speech_profile_set(draft: ProfileDraft) -> anyhow::Result<()> {
    let store = speech_store().map_err(speech_error)?;
    let source = CachedVoiceCatalogSource::new(store.clone());
    let outcome =
        speech::set_profile(&store, &draft, &source, chrono::Utc::now()).map_err(speech_error)?;
    print_profile_outcome("Voice Profile 已保存", &outcome);
    Ok(())
}

async fn speech_voices_json(
    refresh: bool,
    provider_override: Option<&str>,
    credential_override: Option<&str>,
) -> Result<String, MachineError> {
    let outcome = load_speech_voice_catalog(refresh, provider_override, credential_override)
        .await
        .map_err(|error| {
            // 失败信封里的 `details.provider` 必须是实际查询的渠道：目录失败时
            // “到底哪家失败了”就是用户唯一需要的信息。
            speech_machine::with_provider(
                speech_machine::error_response(&error),
                &configured_provider_label(provider_override),
            )
        })?;
    serde_json::to_string(&VoiceCatalogResponse::new(&outcome))
        .map_err(|error| MachineError::protocol_serialization_failed(error.to_string()))
}

/// 当前生效的 provider 名；读不到配置时按首版默认值报告。
///
/// 只用于错误信封里的 `details.provider` 标签。`ProviderError` 刻意不带 provider，
/// 这个标签只能由知道配置的一侧补上，而失败路径上的配置读取只是一次本地读文件。
fn configured_provider_label(provider_override: Option<&str>) -> String {
    if let Some(provider) = provider_override.and_then(speech::SpeechProvider::parse) {
        return provider.as_str().to_string();
    }
    speech_store()
        .ok()
        .and_then(|store| store.load_config().ok())
        .and_then(|config| speech::SpeechProvider::parse(&config.profile.provider))
        .map(|provider| provider.as_str().to_string())
        .unwrap_or_else(|| speech::SENSEAUDIO_PROVIDER.to_string())
}

async fn cmd_speech_voices(
    refresh: bool,
    provider: Option<&str>,
    credential: Option<&str>,
) -> anyhow::Result<()> {
    let outcome = load_speech_voice_catalog(refresh, provider, credential)
        .await
        .map_err(speech_error)?;
    print_voice_catalog(&outcome);
    Ok(())
}

async fn cmd_speech_voice(command: SpeechVoiceCommands) -> anyhow::Result<()> {
    match command {
        SpeechVoiceCommands::List { provider, json } => {
            let result = speech_store().and_then(|store| {
                speech::list_custom_voices(&store, &configured_provider_label(provider.as_deref()))
            });
            report_custom_voices(json, "voice_list", result)
        }
        SpeechVoiceCommands::Remove {
            voice_id,
            provider,
            json,
        } => {
            let result = speech_store().and_then(|store| {
                speech::remove_custom_voice(
                    &store,
                    &configured_provider_label(provider.as_deref()),
                    &voice_id,
                )
            });
            report_custom_voices(json, "voice_remove", result)
        }
        SpeechVoiceCommands::Add {
            voice_id,
            name,
            provider,
            json,
        } => {
            let result = async {
                let (provider_name, adapter) = speech_adapter_for(provider.as_deref())?;
                let store = speech_store()?;
                let outcome = speech::add_custom_voice(
                    &store,
                    &provider_name,
                    &voice_id,
                    name.as_deref(),
                    || adapter.fetch_voice(&voice_id),
                )
                .await?;
                // 自定义条目只有并进目录才能被 `profile set` 与生成看到。这里顺带
                // 保证该渠道有一份目录：从未浏览过目录的机器上，加进来的 ID 会
                // 一直不可用，而错误只会在生成时才出现。
                let _ = speech::load_or_refresh_voice_catalog(
                    &store,
                    &provider_name,
                    chrono::Utc::now(),
                    false,
                    || adapter.fetch_catalog(),
                )
                .await;
                Ok(outcome)
            }
            .await;
            report_custom_voices(json, "voice_add", result)
        }
    }
}

/// 输出自定义音色操作的结果；JSON 模式成功只写 stdout，失败只写 stderr。
fn report_custom_voices(
    json: bool,
    operation: &'static str,
    result: Result<speech::CustomVoiceOutcome, SpeechError>,
) -> anyhow::Result<()> {
    match result {
        Ok(outcome) => {
            if json {
                let payload = speech_machine::CustomVoiceResponse::new(
                    operation,
                    &outcome.provider,
                    &outcome.voices,
                    outcome.voice_id.as_deref(),
                );
                finish_machine(Ok(
                    serde_json::to_string(&payload).expect("serialize custom voice receipt")
                ));
                return Ok(());
            }
            print_custom_voices(&outcome);
            Ok(())
        }
        Err(error) if json => fail_machine(speech_machine::error_response(&error)),
        Err(error) => Err(speech_error(error)),
    }
}

fn print_custom_voices(outcome: &speech::CustomVoiceOutcome) {
    if outcome.voices.is_empty() {
        println!("{} 没有自定义音色。", outcome.provider);
        return;
    }
    println!(
        "{} 的自定义音色（{} 个）：",
        outcome.provider,
        outcome.voices.len()
    );
    for voice in &outcome.voices {
        println!("  {}  {}", voice.voice_id, voice.voice_name);
    }
}

/// 按渠道构造适配器；不提供覆盖时用当前配置的渠道。
fn speech_adapter_for(
    provider_override: Option<&str>,
) -> Result<(String, speech::SpeechAdapter), SpeechError> {
    let store = speech_store()?;
    let mut config = store.load_config().map_err(SpeechError::Storage)?;
    if let Some(raw) = provider_override {
        let provider = speech::SpeechProvider::parse(raw)
            .ok_or_else(|| SpeechError::Profile(speech::ProfileError::unsupported_provider(raw)))?;
        config.profile.provider = provider.as_str().to_string();
        config.credential = provider.default_credential();
        config.api_key_env = provider
            .default_api_key_env_for(config.credential)
            .to_string();
    }
    let adapter = speech::SpeechAdapter::build(&config)?;
    Ok((config.profile.provider, adapter))
}

async fn load_speech_voice_catalog(
    refresh: bool,
    provider_override: Option<&str>,
    credential_override: Option<&str>,
) -> Result<speech::VoiceCatalogOutcome, SpeechError> {
    let store = speech_store()?;
    let mut config = store.load_config().map_err(SpeechError::Storage)?;
    // 只读覆盖：不写回配置，只让这一次查询走另一个 provider 的适配器与默认密钥名。
    if let Some(raw) = provider_override {
        let provider = speech::SpeechProvider::parse(raw).ok_or_else(|| {
            SpeechError::Profile(speech::profile::ProfileError::unsupported_provider(raw))
        })?;
        config.profile.provider = provider.as_str().to_string();
        // 没指定计费方式时按该 provider 的默认值取密钥名；指定了就按指定的取，
        // 否则订阅 Key 会被当成按量 Key 发出去，得到一个指向错误变量名的 401。
        config.credential = match credential_override {
            Some(kind) => speech::profile::resolve_credential(provider.as_str(), kind)
                .map_err(SpeechError::Profile)?,
            None => provider.default_credential(),
        };
        config.api_key_env = provider
            .default_api_key_env_for(config.credential)
            .to_string();
    } else if let Some(kind) = credential_override {
        // 没换渠道却指定了计费方式：按当前 provider 校验，不支持的组合照旧拒绝。
        config.credential = speech::profile::resolve_credential(&config.profile.provider, kind)
            .map_err(SpeechError::Profile)?;
        config.api_key_env = match speech::SpeechProvider::parse(&config.profile.provider) {
            Some(provider) => provider
                .default_api_key_env_for(config.credential)
                .to_string(),
            None => config.credential.default_api_key_env().to_string(),
        };
    }
    let adapter = speech::SpeechAdapter::build(&config)?;
    let provider = adapter.provider().to_string();
    let outcome = speech::load_or_refresh_voice_catalog(
        &store,
        &provider,
        chrono::Utc::now(),
        refresh,
        move || async move { adapter.fetch_catalog().await },
    )
    .await
    .map_err(SpeechError::VoiceCatalog)?;
    Ok(outcome)
}

fn cmd_speech_profile_reset() -> anyhow::Result<()> {
    let outcome =
        speech::reset_profile(&speech_store().map_err(speech_error)?).map_err(speech_error)?;
    print_profile_outcome("Voice Profile 已恢复默认值", &outcome);
    Ok(())
}

fn speech_error(error: SpeechError) -> anyhow::Error {
    match error {
        SpeechError::Storage(SpeechStoreError::Unavailable { path, message }) => anyhow::anyhow!(
            "Speech 状态目录不可用（{}）：{message}",
            path.display()
        ),
        SpeechError::Storage(SpeechStoreError::InvalidConfig(profile_error)) => {
            anyhow::anyhow!("语音配置无效：{}", profile_error.message())
        }
        SpeechError::Storage(SpeechStoreError::UnsupportedSchemaVersion(version)) => {
            anyhow::anyhow!("不支持的语音配置 schema 版本：{version}")
        }
        SpeechError::Profile(profile_error) => anyhow::anyhow!("{}", profile_error.message()),
        SpeechError::VoiceCatalog(error) => anyhow::anyhow!("{error}"),
        SpeechError::VoiceUnavailable { provider, voice_id } => anyhow::anyhow!(
            "voice '{voice_id}' 对 Speech Provider '{provider}' 不可用；请先刷新 Voice Catalog 后重新选择可用音色"
        ),
        SpeechError::VoiceImportUnsupported { provider } => anyhow::anyhow!(
            "Speech Provider '{provider}' 不支持按 ID 查询单个音色；请用 `speech voices` 浏览目录后选择"
        ),
    }
}

/// 人类可读的目录输出：按供应商展示名分组，同时保留每条精确 ID 和供应商标签。
fn print_voice_catalog(outcome: &speech::VoiceCatalogOutcome) {
    use std::collections::BTreeMap;

    let catalog = &outcome.catalog;
    println!(
        "Voice Catalog ({}) — fetched at {}{}",
        catalog.provider,
        catalog.fetched_at.to_rfc3339(),
        if outcome.stale { " [STALE]" } else { "" }
    );
    if catalog.voices.is_empty() {
        println!("账号未返回音色");
    }

    let mut groups: BTreeMap<&str, Vec<&speech::CatalogVoice>> = BTreeMap::new();
    for voice in &catalog.voices {
        groups
            .entry(voice.voice_name.as_str())
            .or_default()
            .push(voice);
    }
    for (voice_name, voices) in groups {
        println!("{voice_name}");
        for voice in voices {
            println!("  - [{}] {}", voice.source_type.as_str(), voice.voice_id);
            if let Some(label) = voice.emotion_label.as_deref() {
                println!("      Emotion: {label}");
            }
            if let Some(label) = voice.style_label.as_deref() {
                println!("      Style: {label}");
            }
            if !voice.description.is_empty() {
                println!("      Provider labels: {}", voice.description.join(", "));
            }
        }
    }
    for warning in &outcome.warnings {
        println!("Warning [{}]: {}", warning.reason, warning.message);
    }
}

/// 人类可读的 Profile 输出。只显示环境变量**名**，永远不显示密钥值。
fn print_profile_outcome(verb: &str, outcome: &ProfileOutcome) {
    let profile = &outcome.config.profile;
    println!("{verb}");
    println!("  Provider: {}", profile.provider);
    println!("  Model: {}", profile.model);
    println!("  Voice ID: {}", profile.voice_id);
    println!(
        "  Emotion: {}",
        profile.emotion_label.as_deref().unwrap_or("-")
    );
    println!("  Style: {}", profile.style_label.as_deref().unwrap_or("-"));
    println!("  Speed: {}", profile.speed);
    println!("  Volume: {}", profile.volume);
    println!("  Pitch: {}", profile.pitch);
    println!(
        "  Audio: {} {}Hz {}bps {}ch",
        profile.audio.format,
        profile.audio.sample_rate,
        profile.audio.bitrate,
        profile.audio.channel
    );
    println!("  Verification: {}", profile.verification.status.as_str());
    if let Some(verified_at) = profile.verification.verified_at.as_deref() {
        println!("  Verified at: {verified_at}");
    }
    // 凭证种类只在真正支持选择的 provider 上才有意义；SenseAudio 只有一个 Bearer 凭证。
    if let Some(provider) = speech::SpeechProvider::parse(&profile.provider) {
        if provider.supports_credential_selection() {
            println!("  Credential: {}", outcome.config.credential.description());
        }
    }
    println!(
        "  API Key: 来自环境变量 {}（不保存密钥）",
        outcome.config.api_key_env
    );
    println!("  Config: {}", outcome.config_path.display());
    for warning in &outcome.warnings {
        println!("  Warning [{}]: {}", warning.reason, warning.message);
    }
}

fn cmd_list_json() -> Result<String, MachineError> {
    let db = DB::open_apple_books().map_err(MachineError::from_database_error)?;
    let books = db
        .list_books()
        .map_err(|error| MachineError::database_unreadable(error.to_string()))?;
    serialize_book_list(&books)
        .map_err(|error| MachineError::protocol_serialization_failed(error.to_string()))
}

fn cmd_list(json: bool) -> anyhow::Result<()> {
    let db = DB::open_apple_books()?;
    let books = db.list_books()?;

    if json {
        println!("{}", serialize_book_list(&books)?);
        return Ok(());
    }

    println!("Apple Books Exporter v{}", env!("CARGO_PKG_VERSION"));
    println!("正在加载书籍列表...\n");

    if books.is_empty() {
        println!("未找到有笔记的书籍。");
        return Ok(());
    }

    // 打印表头
    println!(
        "{:<5} {:<50} {:<20} {:>8}",
        "序号", "书名", "作者", "笔记数"
    );
    println!("{}", "─".repeat(90));

    // 打印书籍列表
    for (i, book) in books.iter().enumerate() {
        let title = truncate_str(&book.title, 48);
        let author = truncate_str(&book.author, 20);
        println!(
            "{:<5} {:<50} {:<20} {:>8}",
            i + 1,
            title,
            author,
            book.note_count
        );
    }

    println!("\n共 {} 本书", books.len());

    Ok(())
}

fn serialize_book_list(books: &[apple_books_exporter::Book]) -> serde_json::Result<String> {
    serde_json::to_string(&BookListResponse::new(books))
}

fn cmd_annotations_json(asset_id: Option<&str>) -> Result<String, MachineError> {
    let asset_id = asset_id.ok_or_else(MachineError::missing_asset_id)?;
    let db = DB::open_apple_books().map_err(MachineError::from_database_error)?;
    let book = db
        .get_book_info(asset_id)
        .map_err(|error| MachineError::database_unreadable(error.to_string()))?
        .ok_or_else(|| MachineError::invalid_asset_id(asset_id))?;
    let annotations = db
        .get_annotations(asset_id)
        .map_err(|error| MachineError::database_unreadable(error.to_string()))?;
    serde_json::to_string(&AnnotationResponse::new(&book, &annotations))
        .map_err(|error| MachineError::protocol_serialization_failed(error.to_string()))
}

fn cmd_annotations(asset_id: &str) -> anyhow::Result<()> {
    let db = DB::open_apple_books()?;
    let book = db
        .get_book_info(asset_id)?
        .ok_or_else(|| anyhow::anyhow!("无效的 asset_id：{asset_id}"))?;
    let annotations = db.get_annotations(asset_id)?;

    println!("{} - {}", book.title, book.author);
    for annotation in annotations {
        if let Some(text) = annotation.selected_text {
            println!("> {text}");
        }
        if let Some(note) = annotation.note {
            println!("笔记：{note}");
        }
        println!();
    }
    Ok(())
}

fn cmd_export_json(
    asset_id: Option<&str>,
    output: Option<PathBuf>,
    format: &str,
    overwrite: bool,
) -> Result<String, MachineError> {
    let asset_id = asset_id.ok_or_else(MachineError::missing_asset_id)?;
    let db = DB::open_apple_books().map_err(MachineError::from_database_error)?;
    let mut book = db
        .get_book_info(asset_id)
        .map_err(|error| MachineError::database_unreadable(error.to_string()))?
        .ok_or_else(|| MachineError::invalid_asset_id(asset_id))?;
    let annotations = db
        .get_annotations(asset_id)
        .map_err(|error| MachineError::database_unreadable(error.to_string()))?;
    book.note_count = annotations.len() as u32;
    let output_dir = output.unwrap_or_else(|| {
        apple_books_exporter::home_dir()
            .unwrap_or_default()
            .join("books-exported")
    });
    let export_format = ExportFormat::parse(format).ok_or_else(|| {
        MachineError::invalid_argument(format!(
            "Unsupported export format '{format}'. Choose obsidian or markdown."
        ))
    })?;
    let llm_results = vec![None; annotations.len()];
    let export_outcome = apple_books_exporter::export_book_checked_with_speech(
        &book,
        &annotations,
        &llm_results,
        &output_dir,
        export_format,
        overwrite,
    )
    .map_err(|error| match error {
        ExportWriteError::OutputFileExists(path) => MachineError::output_file_exists(&path),
        ExportWriteError::Other(error) => MachineError::output_unwritable(error.to_string()),
    })?;
    serde_json::to_string(&ExportResponse::new(
        &book,
        annotations.len(),
        export_format,
        &output_dir,
        &export_outcome.files,
        &export_outcome.speech,
    ))
    .map_err(|error| MachineError::protocol_serialization_failed(error.to_string()))
}

fn cmd_export(index: usize, output: Option<PathBuf>, format: &str) -> anyhow::Result<()> {
    println!("导出命令：书籍 #{}", index);

    let db = DB::open_apple_books()?;
    let books = db.list_books()?;

    if index == 0 || index > books.len() {
        anyhow::bail!("无效的书籍序号：{}", index);
    }

    let book = &books[index - 1];
    println!("书籍：{} - {}", book.title, book.author);
    println!("笔记数：{}", book.note_count);

    // 获取笔记
    let annotations = db.get_annotations(&book.asset_id)?;
    println!("实际笔记数：{}", annotations.len());

    // 确定输出目录
    let output_dir = match output {
        Some(p) => p,
        None => {
            let home = std::env::var("HOME").unwrap_or_default();
            PathBuf::from(format!("{}/books-exported", home))
        }
    };
    std::fs::create_dir_all(&output_dir)?;

    // 解析格式
    let export_format = ExportFormat::parse(format)
        .ok_or_else(|| anyhow::anyhow!("不支持的导出格式：{format}，可选 obsidian 或 markdown"))?;

    // 导出
    let llm_results: Vec<Option<apple_books_exporter::LLMResult>> = vec![None; annotations.len()];
    apple_books_exporter::export_book(
        &book,
        &annotations,
        &llm_results,
        &output_dir,
        export_format,
    )?;

    println!("导出完成！");
    println!("输出目录：{:?}", output_dir);

    Ok(())
}

fn cmd_doctor_json() -> Result<String, MachineError> {
    if std::env::consts::OS != "macos" || !matches!(std::env::consts::ARCH, "aarch64" | "x86_64") {
        return Err(MachineError::binary_incompatible());
    }
    let db = DB::open_apple_books().map_err(MachineError::from_database_error)?;
    db.validate()
        .map_err(|error| MachineError::database_unreadable(error.to_string()))?;
    let (annotation_path, library_path) = db.paths();
    serde_json::to_string(&DoctorResponse::ready(&annotation_path, &library_path))
        .map_err(|error| MachineError::protocol_serialization_failed(error.to_string()))
}

fn cmd_doctor() -> anyhow::Result<()> {
    let db = DB::open_apple_books()?;
    db.validate()?;
    let (annotation_path, library_path) = db.paths();
    println!(
        "Binary: {} {}",
        std::env::consts::OS,
        std::env::consts::ARCH
    );
    println!("Annotation database: {}", annotation_path.display());
    println!("Library database: {}", library_path.display());
    println!("Status: ok");
    Ok(())
}

async fn cmd_enrich(
    config_path: &PathBuf,
    book: usize,
    single_index: Option<usize>,
    all: bool,
    force: bool,
    output: Option<PathBuf>,
    format: &str,
) -> anyhow::Result<()> {
    println!("AI 增强命令：书籍 #{}", book);

    // 加载配置
    let config = load_config(Some(config_path.as_path()))?;
    println!("LLM 配置：{} @ {}", config.llm.model, config.llm.base_url);

    // 打开数据库
    let db = DB::open_apple_books()?;
    let books = db.list_books()?;

    if book == 0 || book > books.len() {
        anyhow::bail!("无效的书籍序号：{}", book);
    }

    let book_info = &books[book - 1];
    println!("书籍：{} - {}", book_info.title, book_info.author);
    println!("笔记数：{}", book_info.note_count);

    // 获取笔记
    let annotations = db.get_annotations(&book_info.asset_id)?;
    println!("实际笔记数：{}", annotations.len());

    // 过滤：只处理有选中文字的笔记
    let mut to_process: Vec<(usize, &apple_books_exporter::Annotation)> = Vec::new();
    for (i, ann) in annotations.iter().enumerate() {
        if let Some(text) = &ann.selected_text {
            if !text.trim().is_empty() {
                to_process.push((i, ann));
            }
        }
    }

    if to_process.is_empty() {
        println!("没有可处理的笔记（需要有选中文字）");
        return Ok(());
    }

    // 如果指定了单条笔记，只处理那一条
    if let Some(idx) = single_index {
        if idx > 0 && idx <= to_process.len() {
            to_process = vec![to_process[idx - 1]];
        } else {
            anyhow::bail!("无效的笔记序号：{}", idx);
        }
    }

    // 如果 all 模式，处理所有；否则默认只处理前 5 条
    if !all && single_index.is_none() {
        let limit = 5.min(to_process.len());
        to_process = to_process.into_iter().take(limit).collect();
        println!("默认只处理前 {} 条笔记（使用 --all 处理全部）", limit);
    }

    println!("将处理 {} 条笔记", to_process.len());

    // 初始化 LLM Provider
    let provider = LLMProvider::new(&config.llm);

    // 初始化缓存
    let cache_path = config_path.with_file_name("llm_cache.json");
    let mut cache = LLMCache::new(&cache_path);
    println!("缓存路径：{:?} (共 {} 条)", cache_path, cache.count());

    // 处理每条笔记
    let mut llm_results: Vec<Option<apple_books_exporter::LLMResult>> =
        vec![None; annotations.len()];
    let mut cached_count = 0;
    let mut processed_count = 0;
    let mut error_count = 0;

    for (idx, ann) in &to_process {
        let ann = *ann;
        let highlight = ann.selected_text.as_ref().unwrap();

        // 检查缓存
        if !force && cache.is_cached(&book_info.asset_id, highlight) {
            if let Some(entry) = cache.get(&book_info.asset_id, highlight) {
                llm_results[*idx] = Some(apple_books_exporter::LLMResult {
                    explanation: entry.explanation.clone(),
                    tags: entry.tags.clone(),
                    question: entry.question.clone(),
                });
                cached_count += 1;
                println!(
                    "[{}/{}] 命中缓存: {}...",
                    idx + 1,
                    to_process.len(),
                    highlight.chars().take(30).collect::<String>()
                );
                continue;
            }
        }

        // 构建提示词
        let prompt = build_enrich_prompt(highlight, ann.note.as_deref());

        println!(
            "[{}/{}] 调用 LLM: {}...",
            idx + 1,
            to_process.len(),
            highlight.chars().take(30).collect::<String>()
        );

        // 调用 LLM
        match provider.complete(&prompt, None).await {
            Ok(response) => {
                match parse_llm_result(&response) {
                    Ok(result) => {
                        let result_clone = result.clone();
                        llm_results[*idx] = Some(result);
                        // 存入缓存
                        let file_name = sanitize_filename(highlight);
                        cache.put(
                            &book_info.asset_id,
                            highlight,
                            &file_name,
                            &book_info.title,
                            &result_clone.explanation,
                            &result_clone.tags,
                            &result_clone.question,
                        )?;
                        processed_count += 1;
                        println!("  ✓ 成功");
                    }
                    Err(e) => {
                        error_count += 1;
                        println!("  ✗ 解析失败: {}", e);
                    }
                }
            }
            Err(e) => {
                error_count += 1;
                println!("  ✗ LLM 调用失败: {}", e);
            }
        }

        // 短暂延迟避免限流
        tokio::time::sleep(tokio::time::Duration::from_millis(500)).await;
    }

    println!("\n处理完成：");
    println!("  命中缓存: {}", cached_count);
    println!("  新处理: {}", processed_count);
    println!("  失败: {}", error_count);

    // 确定输出目录
    let output_dir = match output {
        Some(p) => p,
        None => {
            let home = std::env::var("HOME").unwrap_or_default();
            PathBuf::from(format!("{}/books-exported", home))
        }
    };
    std::fs::create_dir_all(&output_dir)?;

    // 解析格式
    let export_format = ExportFormat::parse(format)
        .ok_or_else(|| anyhow::anyhow!("不支持的导出格式：{format}，可选 obsidian 或 markdown"))?;

    // 导出
    apple_books_exporter::export_book(
        &book_info,
        &annotations,
        &llm_results,
        &output_dir,
        export_format,
    )?;

    println!("导出完成！");
    println!("输出目录：{:?}", output_dir);

    Ok(())
}

fn cmd_card(
    config_path: &PathBuf,
    book: usize,
    single_index: Option<usize>,
    all: bool,
    style: &str,
    output: Option<PathBuf>,
) -> anyhow::Result<()> {
    println!("图片卡片命令：书籍 #{}", book);

    // 加载配置
    let _config = load_config(Some(config_path.as_path()))?;

    // 打开数据库
    let db = DB::open_apple_books()?;
    let books = db.list_books()?;

    if book == 0 || book > books.len() {
        anyhow::bail!("无效的书籍序号：{}", book);
    }

    let book_info = &books[book - 1];
    println!("书籍：{} - {}", book_info.title, book_info.author);

    // 获取笔记
    let mut annotations = db.get_annotations(&book_info.asset_id)?;
    // 只保留有文本的标注（高亮和笔记）
    annotations.retain(|a| a.selected_text.is_some());

    if annotations.is_empty() {
        println!("该书籍没有可生成卡片的笔记/高亮");
        return Ok(());
    }

    println!("笔记数：{}", annotations.len());

    // 确定要处理的笔记
    let to_process: Vec<(usize, &Annotation)> = if let Some(idx) = single_index {
        if idx == 0 || idx > annotations.len() {
            anyhow::bail!("无效的笔记序号：{}", idx);
        }
        vec![(idx - 1, &annotations[idx - 1])]
    } else if all {
        annotations.iter().enumerate().collect()
    } else {
        // 默认只处理第一条
        vec![(0, &annotations[0])]
    };

    // 确定输出目录
    let output_dir = match output {
        Some(p) => p,
        None => {
            let home = std::env::var("HOME").unwrap_or_default();
            PathBuf::from(format!("{}/cards", home))
        }
    };
    std::fs::create_dir_all(&output_dir)?;

    // 解析样式
    let card_style = CardStyle::parse(style)
        .ok_or_else(|| anyhow::anyhow!("不支持的卡片样式：{style}，可选 dark、light 或 minimal"))?;
    println!("样式：{:?}\n", card_style);

    // 加载缓存（获取 LLM 增强结果）
    let cache_path = config_path.with_file_name("llm_cache.json");
    let cache = LLMCache::new(&cache_path);

    // 生成卡片
    let mut success = 0;
    for (idx, ann) in &to_process {
        let highlight = ann.selected_text.as_ref().unwrap();

        // 从缓存获取解释
        let explanation = cache
            .get(&book_info.asset_id, highlight)
            .map(|e| e.explanation.as_str());

        // 生成文件名
        let filename = format!("card_{:02}_{}.png", idx + 1, sanitize_filename(highlight));
        let output_path = output_dir.join(&filename);

        println!(
            "[{}/{}] 生成卡片：{}",
            idx + 1,
            to_process.len(),
            highlight.chars().take(30).collect::<String>()
        );

        match generate_card(
            highlight,
            explanation,
            &book_info.title,
            card_style,
            &output_path,
        ) {
            Ok(()) => {
                println!("  ✓ 已保存：{:?}", output_path);
                success += 1;
            }
            Err(e) => {
                println!("  ✗ 失败：{}", e);
            }
        }
    }

    println!("\n处理完成：成功 {} 张卡片", success);
    println!("输出目录：{:?}", output_dir);

    Ok(())
}

fn cmd_cache(config_path: &PathBuf, book: usize) -> anyhow::Result<()> {
    println!("缓存命令：书籍 #{}", book);

    // 加载配置
    let _config = load_config(Some(config_path.as_path()))?;

    // 打开数据库获取书籍信息
    let db = DB::open_apple_books()?;
    let books = db.list_books()?;

    if book == 0 || book > books.len() {
        anyhow::bail!("无效的书籍序号：{}", book);
    }

    let book_info = &books[book - 1];
    println!("书籍：{} - {}", book_info.title, book_info.author);

    // 加载缓存
    let cache_path = config_path.with_file_name("llm_cache.json");
    let cache = LLMCache::new(&cache_path);

    // 获取该书的缓存条目
    let entries = cache.get_all_for_book(&book_info.asset_id);

    if entries.is_empty() {
        println!("该书籍暂无缓存条目");
        return Ok(());
    }

    println!("缓存条目数：{}", entries.len());
    println!(
        "\n{:<5} {:<40} {:<30} {}",
        "序号", "标签", "更新日期", "问题"
    );
    println!("{}", "─".repeat(120));

    for (i, (_key, entry)) in entries.iter().enumerate() {
        let tags = entry.tags.join(", ");
        let tags_display = truncate_str(&tags, 28);
        let question_display = truncate_str(&entry.question, 35);
        println!(
            "{:<5} {:<40} {:<30} {}",
            i + 1,
            tags_display,
            entry.updated,
            question_display
        );
    }

    Ok(())
}

fn cmd_config(
    config_path: &PathBuf,
    base_url: Option<String>,
    api_key: Option<String>,
    model: Option<String>,
    provider: Option<String>,
) -> anyhow::Result<()> {
    println!("配置命令");

    // 读取现有配置
    let mut config = load_config(Some(config_path.as_path()))?;

    // 只在真的带了参数时才写盘。一个参数都不带的 `config` 语义是「看配置」，
    // 而它此前也会回写：既无必要，又因为结构体少了几个键而静默丢掉它们
    // （见 `ExtraFields`）。没有要改的东西就不落盘 —— 只读命令不该写文件。
    let mut changed = false;
    if let Some(url) = base_url {
        config.llm.base_url = url;
        changed = true;
    }
    if let Some(m) = model {
        config.llm.model = m;
        changed = true;
    }
    if let Some(key) = api_key {
        config.llm.api_key = key;
        changed = true;
    }
    if let Some(p) = provider {
        config.llm.provider = p;
        changed = true;
    }

    if changed {
        save_config(&config, Some(config_path.as_path()))?;
        println!("配置已保存！\n");
    } else {
        println!("未提供任何选项，仅展示当前配置（未写入文件）。\n");
    }

    // 显示当前配置（api_key 隐藏显示）
    println!("当前配置：");
    println!("  Provider: {}", config.llm.provider);
    println!("  Base URL: {}", config.llm.base_url);
    println!("  Model: {}", config.llm.model);
    let api_key_display = if config.llm.api_key.is_empty() {
        "(未设置)".to_string()
    } else if config.llm.api_key == "***" {
        "(已设置，仅在命令行显示 *** 隐藏)".to_string()
    } else {
        format!("{}", "***".repeat(4))
    };
    println!("  API Key: {}", api_key_display);
    println!("  Batch Size: {}", config.llm.batch_size);
    println!("  Max Retries: {}", config.llm.max_retries);
    println!("  Output Format: {}", config.output_format);
    println!("  Card Style: {}", config.card_style);

    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use apple_books_exporter::Book;

    #[test]
    fn serializes_versioned_book_list_json() {
        let books = vec![Book {
            asset_id: "book-1".to_string(),
            title: "纳瓦尔宝典".to_string(),
            author: "Eric Jorgenson".to_string(),
            note_count: 218,
        }];

        let output = serialize_book_list(&books).expect("book list should serialize");
        let value: serde_json::Value =
            serde_json::from_str(&output).expect("book list should be valid JSON");

        assert_eq!(value["schema_version"], 1);
        assert_eq!(value["books"][0]["asset_id"], "book-1");
        assert_eq!(value["books"][0]["title"], "纳瓦尔宝典");
        assert_eq!(value["books"][0]["author"], "Eric Jorgenson");
        assert_eq!(value["books"][0]["note_count"], 218);
    }
}

/// 背景图子命令。
///
/// 与语音一样，密钥只从进程环境读（AppKit 从 Keychain 注入），CLI 从不打印它。
async fn cmd_background(command: BackgroundCommands) -> anyhow::Result<()> {
    use apple_books_exporter::background as image;
    use apple_books_exporter::background::{
        machine as image_machine, ImageMode, ImageProvider, StylePreset,
    };

    let home =
        apple_books_exporter::utils::home_dir().ok_or_else(|| anyhow::anyhow!("无法确定主目录"))?;
    let store = image::BackgroundStore::from_home(&home);

    match command {
        BackgroundCommands::Prompt {
            style,
            mode,
            subject,
            json,
        } => {
            let style =
                StylePreset::parse(&style).ok_or_else(|| anyhow::anyhow!("未知风格: {style}"))?;
            let mode =
                ImageMode::parse(&mode).ok_or_else(|| anyhow::anyhow!("未知模式: {mode}"))?;
            let prompt = image::prompt::compose(mode, style, subject.as_deref());
            if json {
                let response = serde_json::json!({
                    "schema_version": apple_books_exporter::SCHEMA_VERSION,
                    "mode": mode.as_str(),
                    "style": style.as_str(),
                    "prompt": prompt,
                });
                println!("{}", serde_json::to_string(&response)?);
            } else {
                println!("{prompt}");
                warn_if_cjk(&prompt);
            }
            Ok(())
        }
        BackgroundCommands::Generate {
            prompt,
            subject,
            style,
            mode,
            provider,
            title,
            size,
            json,
        } => {
            let provider = match ImageProvider::parse(&provider) {
                Some(provider) => provider,
                None => {
                    return Err(anyhow::anyhow!(
                        "未知通道: {provider}（可选 modelscope / minimax）"
                    ))
                }
            };
            let mode =
                ImageMode::parse(&mode).ok_or_else(|| anyhow::anyhow!("未知模式: {mode}"))?;
            let style =
                StylePreset::parse(&style).ok_or_else(|| anyhow::anyhow!("未知风格: {style}"))?;
            let prompt = prompt
                .filter(|value| !value.trim().is_empty())
                .unwrap_or_else(|| image::prompt::compose(mode, style, subject.as_deref()));

            let result = image::generate(
                &store,
                &image::GenerateOptions {
                    provider,
                    mode,
                    prompt: &prompt,
                    title: title.as_deref(),
                    size: size.as_deref(),
                },
            )
            .await;

            match result {
                Ok(outcome) => {
                    if json {
                        let response = image_machine::generate_response(&outcome, store.root());
                        match serde_json::to_string(&response) {
                            Ok(serialized) => finish_machine(Ok(serialized)),
                            Err(error) => finish_machine(Err(
                                MachineError::protocol_serialization_failed(error.to_string()),
                            )),
                        }
                    } else {
                        let entry = &outcome.entry;
                        let path = store.file_path(entry);
                        println!(
                            "背景已保存：{}（id={}）{}",
                            entry.title,
                            entry.id,
                            if outcome.cached {
                                " · 命中缓存，未请求供应商"
                            } else {
                                ""
                            }
                        );
                        println!("  通道    {} / {}", provider.display_name(), entry.model);
                        println!(
                            "  尺寸    {} → {}×{}",
                            entry.size,
                            image::CANVAS_WIDTH,
                            image::CANVAS_HEIGHT
                        );
                        println!(
                            "  可读性  文字色 {} · 蒙层 {:.2} · 最差对比度 {:.1}{}",
                            entry.text_color,
                            entry.scrim,
                            entry.min_contrast,
                            if entry.meets_contract() {
                                ""
                            } else {
                                "（未达 4.5，建议改用纹理模式）"
                            }
                        );
                        if entry.scrim > image::analyze::HEAVY_SCRIM {
                            println!(
                                "  注意    蒙层 {:.2} 偏重，画面会被明显洗掉；可换一张或改用纹理模式。",
                                entry.scrim
                            );
                        }
                        println!("  文件    {}", path.display());
                    }
                    Ok(())
                }
                Err(error) => {
                    if json {
                        finish_machine(Err(image_machine::error_response(&error)));
                        Ok(())
                    } else {
                        Err(anyhow::anyhow!(error.to_string()))
                    }
                }
            }
        }
        BackgroundCommands::List { json } => {
            let entries = store
                .load()
                .map_err(|error| anyhow::anyhow!(error.to_string()))?;
            if json {
                let backgrounds: Vec<_> = entries
                    .iter()
                    .map(|entry| image_machine::BackgroundDto::new(entry, store.file_path(entry)))
                    .collect();
                let response = image_machine::BackgroundListResponse {
                    schema_version: apple_books_exporter::SCHEMA_VERSION,
                    backgrounds,
                    store_root: store.root().display().to_string(),
                };
                println!("{}", serde_json::to_string(&response)?);
            } else if entries.is_empty() {
                println!("还没有自定义背景。运行 `apple-books-exporter background generate` 生成第一张。");
            } else {
                println!("自定义背景（{} 条）", entries.len());
                for entry in &entries {
                    println!(
                        "  {}  {}  [{} · {} · 对比度 {:.1}]",
                        entry.id,
                        entry.title,
                        entry.provider,
                        entry.mode.as_str(),
                        entry.min_contrast
                    );
                }
                println!("目录：{}", store.root().display());
            }
            Ok(())
        }
        BackgroundCommands::Rename { id, title, json } => match store.rename(&id, &title) {
            Ok(entry) => {
                if json {
                    let response = image_machine::BackgroundEntryResponse::new(
                        "background_rename",
                        &entry,
                        store.file_path(&entry),
                    );
                    println!("{}", serde_json::to_string(&response)?);
                } else {
                    println!("已改名：{} → {}", entry.id, entry.title);
                }
                Ok(())
            }
            Err(error) => background_error(json, image::ImageError::Storage(error)),
        },
        BackgroundCommands::Delete { id, json } => match store.delete(&id) {
            Ok(entry) => {
                if json {
                    // 删除后 PNG 已经不在了，路径仍然原样给出：调用方要的是「删掉了哪一条」。
                    let response = image_machine::BackgroundEntryResponse::new(
                        "background_delete",
                        &entry,
                        store.file_path(&entry),
                    );
                    println!("{}", serde_json::to_string(&response)?);
                } else {
                    println!("已删除：{}（{}）", entry.title, entry.id);
                }
                Ok(())
            }
            Err(error) => background_error(json, image::ImageError::Storage(error)),
        },
        BackgroundCommands::Reanalyze { id, json } => {
            let entry = match store.get(&id) {
                Ok(Some(entry)) => entry,
                Ok(None) => {
                    return background_error(
                        json,
                        image::ImageError::Storage(image::CatalogError::NotFound { id }),
                    )
                }
                Err(error) => return background_error(json, image::ImageError::Storage(error)),
            };
            let path = store.file_path(&entry);
            let bytes = match std::fs::read(&path) {
                Ok(bytes) => bytes,
                Err(error) => {
                    return background_error(
                        json,
                        image::ImageError::Storage(image::CatalogError::Unavailable {
                            path: path.display().to_string(),
                            message: error.to_string(),
                        }),
                    )
                }
            };
            let analysis = match image::analyze_png(&bytes) {
                Ok(analysis) => analysis,
                Err(error) => return background_error(json, error),
            };
            let updated = match store.apply_analysis(&id, &analysis) {
                Ok(updated) => updated,
                Err(error) => return background_error(json, image::ImageError::Storage(error)),
            };
            if json {
                let response = image_machine::BackgroundEntryResponse::new(
                    "background_reanalyze",
                    &updated,
                    path,
                );
                println!("{}", serde_json::to_string(&response)?);
            } else {
                println!(
                    "已重算：{}（{}）文字色 {} · 蒙层 {:.2} · 最差对比度 {:.1}",
                    updated.title,
                    updated.id,
                    updated.text_color,
                    updated.scrim,
                    updated.min_contrast
                );
                if analysis.is_heavy_scrim() {
                    println!("注意：需要 {:.2} 的蒙层才能达标，画面会被明显洗掉，建议换一张或改用纹理模式。", analysis.scrim);
                }
            }
            Ok(())
        }
        BackgroundCommands::Analyze { path, json } => {
            let bytes = std::fs::read(&path)
                .map_err(|error| anyhow::anyhow!("无法读取 {}: {error}", path.display()))?;
            let analysis =
                image::analyze_png(&bytes).map_err(|error| anyhow::anyhow!(error.to_string()))?;
            if json {
                let response = image_machine::BackgroundAnalyzeResponse {
                    schema_version: apple_books_exporter::SCHEMA_VERSION,
                    text_color: image::catalog::hex_color(analysis.text_color),
                    scrim: analysis.scrim,
                    min_contrast: analysis.min_contrast,
                    meets_contract: analysis.meets_contract(),
                    regions: analysis
                        .regions
                        .iter()
                        .map(|region| image_machine::RegionDto {
                            name: region.name.to_string(),
                            min_contrast: region.min_contrast,
                        })
                        .collect(),
                };
                println!("{}", serde_json::to_string(&response)?);
            } else {
                println!(
                    "文字色 {} · 蒙层 {:.2}",
                    image::catalog::hex_color(analysis.text_color),
                    analysis.scrim
                );
                for region in &analysis.regions {
                    println!("  {}  最差对比度 {:.2}", region.name, region.min_contrast);
                }
                println!(
                    "结论：{}",
                    if analysis.meets_contract() {
                        "达到 4.5 阈值"
                    } else {
                        "未达 4.5 阈值，正文会不好读"
                    }
                );
            }
            Ok(())
        }
    }
}

/// 提示整句中文会把模型带进「卡片样机」模式（实测过）。
fn warn_if_cjk(prompt: &str) {
    use apple_books_exporter::background::prompt::contains_cjk;
    if contains_cjk(prompt) {
        eprintln!(
            "提示：提示词含中文。实测整句中文会让模型画出假汉字与卡片边框，建议改成英文描述。"
        );
    }
}

/// 背景命令失败出口：`--json` 走 Machine JSON（stderr），否则交给 anyhow（`Error: …`）。
fn background_error(
    json: bool,
    error: apple_books_exporter::background::ImageError,
) -> anyhow::Result<()> {
    if json {
        finish_machine(Err(
            apple_books_exporter::background::machine::error_response(&error),
        ));
        Ok(())
    } else {
        Err(anyhow::anyhow!(error.to_string()))
    }
}
