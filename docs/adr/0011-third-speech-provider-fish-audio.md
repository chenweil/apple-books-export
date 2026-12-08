# ADR 0011: 第三个语音渠道 Fish Audio

- 状态：已接受
- 日期：2026-12-06
- 关联：[`ADR 0007`](0007-annotation-speech-generation-boundary.md)、[`ADR 0010`](0010-second-speech-provider-and-credential-selection.md)
- 影响：新增 [`fishaudio.rs`](../src/speech/fishaudio.rs)、[`provider.rs`](../src/speech/provider.rs)、[`profile.rs`](../src/speech/profile.rs)

## 背景

ADR 0010 把供应商做成一条薄 seam 之后，第二家（MiniMax）只加了一个 adapter 与一行分发。
Fish Audio 是第三家，但它的 API 形状与另外两家**同时**在三处不同：

- 模型名走 HTTP 头 `model:`，不在请求体里；
- 成功响应直接是**音频二进制**，不是 JSON envelope 里的 hex；
- 目录是 `GET /model`（分页 JSON），不是 `POST` 一个 `get_voice`。

同时它缺了另外两家都有的两样东西：**没有 pitch 参数**，以及**没有系统音色目录**。

## 决策

### 请求与响应

- `POST https://api.fish.audio/v1/tts`，`Authorization: Bearer <key>`，
  `Content-Type: application/json`，模型名放在 `model` 头里；
- 请求体固定 `format`、`sample_rate`、`mp3_bitrate`、`normalize=true` 与
  `prosody{speed, volume}`。**不发** `latency`：默认的 `balanced` 就是我们要的，
  而 `low` 在 `s3-pro-free` 上不受支持；
- 成功响应是原始 MP3 字节。适配器因此**不做** `decode_audio_hex`，也拿不到供应商声明的
  采样率、时长与用量——`SynthesisResponse` 的这些字段一律留 `None`。真实规格由产品层
  按本地 MP3 帧头校验（`validate_audio`），而不是替供应商声明一个它没说过的值；
- 「成功」必须同时满足两件事：状态码 2xx，且响应体不是 JSON。后者不是多疑：错误形状
  是 JSON，把一段 JSON 当 MP3 存下来，用户会得到一份打不开的音频，而账单已经产生了。

### 错误分类

Fish Audio 用标准状态码，不像 MiniMax 那样把业务失败塞进 HTTP 200：

| HTTP | 中性错误 | 理由 |
|---|---|---|
| `401` / `403` | `AuthenticationFailed` | 密钥或账号权限 |
| `402` | `QuotaExhausted` | 没有额度，合成没开始，重放不会重复计费 |
| `429` | `RateLimited` | 明确失败 |
| 其它非 2xx | `ProviderFailed` | 含 `400`（音色或参数不对） |

`QuotaExhausted` 的 `reason_code` 一并补成 `quota_exhausted`：它原先会塌缩成
`provider_failed`，而「充值或换钱包」是用户能直接采取行动的唯一线索。

### 默认模型

默认 `s3-pro-free`，与 `s3-pro` 是同一个模型，差别只在计费与公平使用限制。取免费档是
为了「没有充值也能真的跑通一次」；要生产质量时用 `--model s3-pro` 覆盖。

### 音频规格是渠道属性

Fish Audio 的 MP3 固定为**单声道**，另外两家是双声道。`validate_audio` 会逐字段比对
供应商真实产出的帧头，所以：

- `AudioSettings` 从「全局固定 v1」变成 `AudioSettings::for_provider(provider)`；
- `VoiceProfile::validate` 按渠道校验规格；
- `profile set` 切渠道时同时换规格。

不这么做的后果很具体：请求成功、已经计费、音频也拿到了，但本地校验判定「规格不合规」，
用户拿不到任何东西，账单却是真的。

### 没有声调

Fish Audio 的 TTS 合同没有 `pitch`。选择是**显式拒绝**而不是静默忽略：

- `profile set --provider fishaudio --pitch <非 0>` 返回 `SPEECH_PROFILE_INVALID`
  （`details.reason: unsupported_parameter`），不联网、不落盘；
- AppKit 切换渠道时替用户传 `--pitch 0` 并在状态行说明，面板里的声调滑杆同时禁用
  （滑杆能动却什么也不做，就是一个渠道不兑现的承诺）。

静默忽略会让同一个 Voice Profile 在两个渠道上给出不同的声音，而用户看不到任何区别。

### 音量单位

`prosody.volume` 是**分贝**，0 = 不变；本地 Profile 存的是倍率。映射为
`20·log10(倍率)`，因此 1.00 倍恰好是 0 dB，与另外两家在 1.00 倍时不变是同一件事。
结果夹在 ±20 dB 内：官方没给范围，把一个 0.01 倍（−40 dB）的极端值直接推给供应商只会
换回一个 400。

### 目录：自有 + 公共库第一页

Fish Audio 没有「系统音色」：`self=true` 在新账号上返回空列表。只拉自有那一页的话，
第一次用这个渠道的人会看到一个空的下拉框，而 `profile set` 又要求音色对目标渠道可用，
功能等于不可用。因此目录是两段：

- `GET /model?self=true&page_size=100`，最多翻 5 页 → `source_type: cloned`；
- `GET /model?page_size=100`（公共音色库，按官方默认排序）一页 → `source_type: system`。

自有音色是必需的（失败即失败），公共库只是「有更好」：它失败时返回已经拿到的自有音色，
而不是让整次刷新失败。训练中、训练失败、被下架与非 `tts` 类型的模型会被过滤——它们
无法合成。

### 密钥变量

`FISH_API_KEY`。凭证种类只有一个，`--credential` 在该渠道上显式拒绝。

### 自定义音色（本机维护）

公共音色库有上千条，目录只取一页；`self=true` 在没克隆过音色的账号上又是空的。
用户知道某个模型 ID 时，`speech voices` 帮不上忙。新增 `speech voice add/list/remove`：

- `add` 先 `GET /model/{id}` 核实这个 ID，存在且状态为 `trained` 才保存；
- 条目存在 `voices/<provider>.custom.json`（与目录缓存分开），在每次读目录时并入，
  标为 `source_type: "custom"`；刷新目录**不会**抹掉它们；同一个 ID 两边都有时用户条目
  优先（就地替换）：用户给了名字，两个命令就必须显示同一个名字；
- 名字由用户给定（未给时用供应商标题），因此下拉框里可以是一个自己认得出的标签；
- 只有能按 ID 查询单个音色的渠道才能加入（目前只有 Fish Audio）。核不出来的渠道直接
  拒绝，否则一个拼错的 ID 会一路通过本地校验，直到生成时才被供应商拒绝——而那时请求
  已经发出。

## 顺带修掉的两个缺陷

这两个都是「加第三家」时才暴露出来的，且都与 provider 和钱包两个维度混用有关：

- `set_profile` 换渠道时用 `credential.default_api_key_env()` 取变量名，而这个值恒为
  `MINIMAX_API_KEY`。于是切到 SenseAudio 或 Fish Audio 后，配置里写着新渠道、却仍然
  读 MiniMax 的变量名，得到一个指向错误变量的 401。改为
  `provider.default_api_key_env_for(credential)`：支持凭证选择的渠道由钱包决定变量名，
  其余渠道由渠道决定；
- 错误信封里的 `details.provider` 写死 `senseaudio`。接入第二家之后，一次 MiniMax 鉴权
  失败会告诉机器消费者是 SenseAudio 失败了。`ProviderError` 刻意不带 provider，因此
  改由知道配置的调用方补上（`speech_machine::with_provider`）。

## 后果

- 新增供应商仍然只需要一个 adapter 与一行分发；产品层没有因为响应形状不同而长分支；
- 三个渠道共用同一个 Voice Profile 结构，但音频规格与 pitch 支持是渠道属性；
- 同一个 profile 在 Fish Audio 上的 `clip_id` 与另外两家不同（provider 参与身份计算），
  换渠道等于换一批缓存；
- 公共音色库条目会让目录比另外两家大很多（100 条量级），这是为了让新账号可用；
  若将来要收窄，应该加显式的目录范围参数，而不是把公共库悄悄去掉。

## 非目标

- 不实现 MessagePack 请求体（JSON 足够，且不涉及零样本克隆的二进制参考音频）；
- 不实现流式合成、词级时间戳与多说话人对话；
- 不实现音色克隆与音色创建：这些是平台侧动作，CLI 只消费已存在的模型 ID；
- 不做供应商自动故障转移。
