# ADR 0012: 朗读控制标记（Delivery Cue）

- 状态：已接受
- 日期：2026-12-08
- 关联：[`ADR 0007`](0007-annotation-speech-generation-boundary.md)、[`ADR 0011`](0011-third-speech-provider-fish-audio.md)
- 影响：[`CONTEXT.md`](../../CONTEXT.md)、[`text.rs`](../../src/speech/text.rs)、[`clip.rs`](../../src/speech/clip.rs)、[`fishaudio.rs`](../../src/speech/fishaudio.rs)、[`store.rs`](../../src/speech/store.rs)、[`machine.rs`](../../src/speech/machine.rs)、[`main.rs`](../../src/main.rs)、[`SpeechPanelViewController.swift`](../../appkit/Sources/BooksExporter/SpeechPanelViewController.swift)

## 背景

Fish Audio 的情绪控制不是请求参数，而是写在 `text` 字段里的方括号标记：`[sad]`、
`[angry][shouting]`、`[slightly sad]`，也可以是自由描述 `[warm, reassuring voice]`。
`/v1/tts` 的 `TTSRequest` 里没有任何 emotion 字段，`s3-pro-free` 与 `s3-pro` 是同一个模型，
标记一样生效。官方语义是句级的：标记从出现处生效到句末或下一个标记，建议一句一个主要
情绪。另有 7 个词级 scoped tag（`<whisper>`、`<emphasis>`、`<soft>`、`<fast>`、`<slow>`、
`<stress>`、`<forceful>`），只改变被包住的词。

ADR 0007 已经写定「Annotation 内容始终作为普通文本处理，provider 控制语法必须转义，
只有产品明确创建的控制标记可以生效」。这句话为本次改动留了位置：要做的是**产品创建**
标记，而不是让原文里的语法生效。

但当前的转义实现两边都不对，且已构成一个静默缺陷：

- `escape_provider_control_markup` 只在每个 ASCII `<` 后插 U+200B，`[` 一个都没挡。
  官方文档明说 `[text](/path)` 里的 `[text]` 会被当成 direction，**里面的词不会被读出来**。
  标注里带 `[1]`、`[注]`、Markdown 链接的，音频里那截词会静默消失，而请求已发出、已计费；
- 反过来，`<whisper>` 这类能精确到词的标签被彻底挡死。

也就是说，现在的策略分不清「原文里的控制语法」与「产品自己加的控制标记」。本次改动顺带
把这个区分建立起来。

## 决策

### 产品模型：cue 不在 Speech Text 里

新增两个词（已写入 `CONTEXT.md`）：

- **Delivery Cue**：附着在 Speech Text 某一位置上的、产品创建的朗读指令；
- **Rendered Speech Text**：Speech Text 加 cue 之后、真正发给 provider 的文本。

`Speech Text` 的定义一个字都不改：它仍是原文，不含 cue，不被改写。用户加、改、删 cue
都不触碰 Annotation 内容，导出的 Markdown 也不含 cue。这与 ADR 0011 里 `pitch` 的处理
同源：能力属于渠道，产品要么兑现、要么明确拒绝，不静默改写用户的东西。

### 作用域：先只做句级

词级 scoped tag 需要放宽 `<` 的转义，而且只有 7 个固定标签、没有情绪。句级 `[cue]` 天然
对齐官方「一句一个主要情绪」的建议，UI 上也能诚实表达范围。

不用任意字符区间做「情绪覆盖」：`[cue]` 没有闭合标签，选中的三个字实际会读到句末，UI
若承诺精确范围就是承诺供应商不提供的东西。

### 定位：原文里的字符偏移

cue 记「插在 Speech Text 的第几个字符之前」，不记「第几句话」。Fish 服务端还会按
`chunk_length` / `min_chunk_length` 自己再切分块，本地切句规则不可能与它逐句对齐；用句序
的话，任何一次切句差异都会让 cue 落到错误的位置，且不会报错。字符偏移只依赖我们自己的
原文快照。

偏移必须落在字符边界上；越界或落在多字节字符中间是稳定错误，不是 panic。

### 身份：结构化 cue + 渲染器版本

`FingerprintPayload` 新增 `delivery_cues`（规范排序后的结构化列表）与
`cue_render_version`，**不**把渲染后的字符串塞进 `normalized_speech_text`。

理由：渲染格式烧进身份的话，改一个空格、或将来把 `[sad]` 换成正字标签，全库 clip 一起
失效，而且无法回答「这条 clip 是按哪组 cue 生成的」。结构化列表让 cue 成为独立维度，
换渲染器时升 `cue_render_version` 即可 —— 与既有的 `speech_text_policy_version` 同一个
手法，只是各管一件事。

`SPEECH_TEXT_POLICY_VERSION` 与 `FINGERPRINT_VERSION` 各升一级：前者因为 `[` 的转义规则
变了（同一段文字会得到不同请求），后者因为 payload 多了字段。

### 计费口径分开算

cue 的字数**计入**发往 provider 的字符（`s3-pro` 按 UTF-8 字节计费，标记确实占字节），
但 `MAX_SPEECH_TEXT_CHARS` 的 10000 上限只约束 Speech Text 原文。界面上写两个数：
原文 N 字 + 情绪标记 M 字，不糊成一个。

### 词汇：英文 canonical，中文显示

存英文标签（`sad`、`whispering`、`emphasis` 等），界面显示中文名（悲伤、低语、强调），
自由输入原样存。Fish 支持用任意语言写标记，但官方 well-tested 的是英文那一批。

界面上是短名单下拉（8–12 个真正会用的）加自由输入兜底，不是 64 项全量下拉。

### 渠道范围：只有 fishaudio

SenseAudio 与 MiniMax 的 emotion 是**音色的属性**（`emotion_label`），不是一段文字的
语气，映射不过去。其它渠道上 cue 区域只读并写明「当前渠道不支持情绪标记」，生成时
请求里不带 cue。cue 存在 sidecar 里、与渠道无关，切回 Fish 立刻恢复可编辑。

非 fishaudio 渠道收到 cue 是显式错误码，不是静默忽略。

### 存储：speech store 下的 sidecar

Apple Books 库只读，cue 必须落本地。位置在既有 speech store 根下，key 是
`asset_id + annotation_id + content_kind`，原子写，与 `voices/<provider>.custom.json`
同一层。cue 属于这段文本，不属于某个 Voice Profile。

Speech Clip 记录里同时保存生成当时的 cue 快照与渲染器版本，这样列表能区分「这条音频是
按当前 cue 生成的」和「cue 已改，重生成才生效」——这是唯一能让人不重复付费试错的判据。

### 原文的控制语法一律中和

`[` 与 `<` 同样处理（插 U+200B），产品 cue 走独立路径不加守卫。这是修 bug，不是为功能
开口子。

### 入口

- CLI：`speech cue list` / `set` / `clear`（按 `asset_id + annotation_id + content_kind`
  定位）；`speech generate` 加 `--no-cues` 逃生阀；
- Machine JSON：生成结果带结构化的 `cues` 与 `rendered_text_sha256`，文本本身照旧不外泄；
- AppKit：把预览从 4 行只读 label 换成按句切分、每行左端挂情绪菜单的可滚动列表。空着
  表示不干预，与句级作用域一一对应。

### 自动化只留数据形状

cue 列表的形状允许外部生成，但本次不接 LLM。将来的形态是「自动出建议、界面上确认后才
生成」：cue 的位置直接决定效果，插错位置等于花了钱还要重来；自动改写文本还会让 clip
身份与缓存一次性全部失效，不可复现。

## 交付顺序

分两刀，因为第二刀没法自动回归：

1. 修 `[` 中和的 bug、Delivery Cue 数据模型与渲染、`cue_render_version`、sidecar、
   `speech cue` 三个端点、Machine JSON 字段、本 ADR 的测试门禁；
2. AppKit 面板的句行编辑。

## 测试门禁

缺一条都算没做完：

1. 原文含 `[1]`、`[注]`、`[text](/path)` 时，渲染结果里 `[` 被中和，词不会被吞；
2. 改任一 cue → `clip_id` 变；
3. 只升 `cue_render_version` → `clip_id` 也变；
4. 非 fishaudio 渠道收到 cue → 显式错误码，不静默忽略；
5. cue 偏移越界或落在多字节字符中间 → 稳定错误，不 panic。

## 后果

- 版本升级会让已有 clip 的 `clip_id` 全部变化，现有缓存与已导出音频的身份对不上。这是
  修 `[` 吞字 bug 的必要代价，只在这一次发生；
- Fish 之外的两个渠道上，情绪仍只能在音色目录里选，面板会显式说明；
- 渲染器与 cue 模型解耦之后，换成 scoped tag 或别的渠道的标记语法只需要一个新渲染器，
  身份不受影响。

## 非目标

- 不做词级 scoped tag（`<whisper>` 等），本次仍被中和；
- 不做自动情绪识别与 LLM 建议，只留数据形状；
- 不做「整段一个情绪」的快捷写法，句级已经够；
- 不把 cue 写进导出的 Markdown 或 Annotation。