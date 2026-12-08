# ADR 0010: 第二个语音合成渠道与凭证选择

- 状态：已接受
- 日期：2026-10-19
- 关联：[`ADR 0007`](0007-annotation-speech-generation-boundary.md)、[`ADR 0008`](0008-appkit-speech-entry.md)、[`ADR 0009`](0009-speech-export-target.md)
- 影响：[`senseaudio.rs`](../src/speech/senseaudio.rs)、新增 [`minimax.rs`](../src/speech/minimax.rs)、新增 [`provider.rs`](../src/speech/provider.rs)

## 背景

SenseAudio 出现服务异常，语音生成不可用。ADR 0007 已经把 Speech Provider 设计成一条薄
的 seam，但实现上错误类型、目录加载和成功结果都写在 `senseaudio.rs` 里，产品层直接引用
`SenseAudioError` 与 `SenseAudioClient`，加第二家供应商会重新产生多套事实源。

同时用户持有 MiniMax 开放平台的两种凭证：账户管理下的**按量计费 API Key**（API 积分），
以及订阅管理下的**订阅 Key**（M Plan 套餐与已购积分）。

## 决策

### 供应商中立层

- 新增 [`speech::provider`](../src/speech/provider.rs)，拥有 `SpeechProvider`、
  `CredentialKind`、`ProviderError`、`SynthesisResponse`，以及原本写在 `senseaudio.rs`
  里的 Voice Catalog 缓存 use case；
- `SenseAudioError` 泛化为 `ProviderError`，并新增 `QuotaExhausted` 变体；
- 产品层不再引用任何 `SenseAudio*` 符号。新增 [`speech::SpeechAdapter`] 是唯一接触
  HTTP 客户端的地方，按 `profile.provider` 分发；
- 供应商特有的请求映射留在各自 adapter 内，通过 `From<&SpeechSynthesisRequest>`
  实现；两家映射的数值语义一致（百分之一 → 十进制、声道数原样透传），因此同一个
  Voice Profile 换渠道时语速/音量/音调含义不变。

### MiniMax 接入

- 端点 `POST {base}/v1/t2a_v2` 同步合成与 `POST {base}/v1/get_voice` 音色目录，
  `Authorization: Bearer <key>`，`stream=false`；
- 默认 base url `https://api.minimax.cn`，可用 `MINIMAX_API_BASE_URL` 覆盖。官方在
  华北地区推荐 `api-bj.minimaxi.com`，但该地址只在接入地址表中列出 T2A 三个端点，
  未说明是否支持 `get_voice`，首版不默认使用；
- 默认模型 `speech-2.8-hd`、默认音色 `male-qn-qingse`，使用前仍须通过当前 Voice Catalog 验证；
- **首版不发送 `emotion` / `language_boost` / `voice_modify`**。官方说明模型会自动匹配合适的
  情绪，而 `emotion` 取值与具体模型强耦合；把它纳入 Profile 会让「同一段文本换一个模型
  就生成不出同身份 clip」。情感与风格在本渠道与 SenseAudio 一样只作展示标签。

### 错误分类

MiniMax 把鉴权失败、限流与额度耗尽都放在 HTTP 200 的 `base_resp.status_code` 里，
不解析就会全部塌缩成一句「供应商拒绝」。`classify_minimax_base_resp` 映射：

| `base_resp.status_code` | 中性错误 |
|---|---|
| `0` | 成功 |
| `1004` | `AuthenticationFailed` |
| `1002` / `1039` | `RateLimited` |
| `1008`（余额不足）/ `2056`（M Plan 资源限制） | `QuotaExhausted` |
| 其余 | `ProviderFailed` |

`QuotaExhausted` 是**明确失败**而不是不确定结果：请求已被业务逻辑挡下，合成没有开始，
重放不会重复计费。新增稳定机器码 `SPEECH_QUOTA_EXHAUSTED`，与 ADR 0007 的
「结果不确定不得自动重放」规则不冲突。

### 凭证种类

- 两种凭证在 HTTP 层完全相同（同一个 Bearer 头），差异只在计费侧，因此配置只需要记录
  「用哪一种」，不需要两套请求路径；
- `CredentialKind` 存在 `SpeechConfig` 而**不在** `VoiceProfile`：付费方式不改变音频
  身份，把它放进 Profile 会让用户每换一次钱包就丢掉全部缓存；
- 切换 provider 或切换凭证时，未显式指定 `--api-key-env` 会自动切到对应默认变量名
  （`SENSEAUDIO_API_KEY` / `MINIMAX_API_KEY` / `MINIMAX_SUBSCRIPTION_KEY`），
  避免「换了渠道却还在读上一家的环境变量」这种毫无线索的 401；
- `--credential` 只在支持选择的 provider（当前是 MiniMax）上有效。SenseAudio 只有一个
  Bearer 凭证，显式拒绝而不是静默忽略——静默接受会让用户以为配额切换了，实际毫无作用；
- 配置文件只存变量名，密钥值仍只来自环境变量或钥匙串。

### 切换渠道时的 Profile 语义

换 provider 且未显式给出 `--model` 时回落成新 provider 的默认模型，并清空
`emotion_label` / `style_label`：这两者属于上一个 provider 的音色，沿用会显示一个
对不上号的选项，或带着对方根本不认识的模型名发出请求。

### 目录预览

新增 `speech voices --provider <name>`：只读地查看另一个 provider 的目录，**不写配置、
不写 Voice Profile**，但照常按 provider 分别缓存 24 小时。这解决一个鸡生蛋问题：
`profile set` 要求音色对目标 provider 可用，没有这个参数就无法在切换前看到目标渠道
有哪些音色。

同一个命令还接受 `--credential <api_points|subscription>`，同样只读。订阅 Key 与按量 Key
存在不同的环境变量里，而 `--provider` 只覆盖渠道、默认按按量计费取密钥名；没有这个参数，
只持有订阅 Key 的账号永远无法在切换前验证或浏览目录。

### 界面

- AppKit 设置页把原本只读的渠道声明换成渠道、计费方式、音色三个选择器加一个「应用」按钮；
- 切换是两步：选渠道只**浏览**目录，按钮才提交。一次性弹出即写入会让 app 指向用户
  只是在考虑、且可能没存密钥的渠道；
- 浏览其它渠道时只使用**该渠道自己的**钥匙串条目，绝不把已配置渠道的密钥发给另一家
  供应商——那会得到一个指向错误变量名的 401；
- 「验证」验证的是当前选中的渠道与计费方式，不是已生效的那一个，并且强制 `--refresh`：
  命中 24 小时缓存时 `voices` 根本不联网，「验证通过」就会变成缓存有效而不是密钥有效；
- 钥匙串条目名由「渠道 + 计费方式」决定，界面上直接写出这一行会存到哪里。密钥在运行时
  重读 `profile show` 取变量名而不缓存：缓存会让切换渠道后的生成拿着上一家的密钥去请求。

## 后果

- SenseAudio 的实现细节不再泄漏进产品层；新增供应商只需一个 adapter 与一行分发；
- 用户可以在供应商异常时切到 MiniMax，SenseAudio 的既有行为与缓存完全不变；
- 供应商切换会让 `clip_id` 变化（provider 参与身份计算），换渠道等于换一批缓存；
- 订阅 Key 是否真的覆盖语音合成接口，官方文档未点名说明。协议层两者一致，因此首版
  一视同仁；若实测订阅 Key 被拒，应作为 `AuthenticationFailed` 处理并提示改用按量 Key，
  而不是新增一套凭证路径；
- MiniMax 的 `get_voice` 在 `api-bj.minimaxi.com` 上是否可用未经确认，故默认不切。

## 非目标

- 不实现 WebSocket 流式合成；沿用 ADR 0007 的同步优先；
- 不实现音色复刻、音色设计、混合音色与字幕；
- 不做供应商自动故障转移：切换是用户显式动作，不是在失败后偷偷换一个供应商计费。
