# QQ 官方机器人接入指南（1.0.4 ~ 1.0.6）

## 一、工作原理

1.0.4 使用 **QQ 官方机器人接口**（q.qq.com），合规、不封号。与 1.0.2 的非官方 NapCat 方案不同，不需要在电脑上安装协议端，也不需要公网回调地址。

```
QQ 群 @机器人 ──► QQ 官方网关 ──WebSocket──► 手机 MC Node App（机器人引擎）
                                                    │
                                                    └──► 大模型 API（OpenAI 兼容）──► 官方发消息接口 ──► QQ 群
```

- 手机 App 主动连接官方 WebSocket 网关，因此在 NAT / 局域网内也能工作。
- 机器人引擎**运行在手机 App 内**；浏览器面板只提供创建与入群引导（见面板「QQ 机器人」页）。
- 配置（AppID / AppSecret / 大模型 Key）只保存在手机本机，不上传节点。

## 二、创建机器人（1.0.6 真扫码绑定 / 手动）

### A. 扫码绑定（推荐，1.0.6 起）

1. App 底部「QQ」页 →「创建机器人」→ 保持「扫码一键创建」→ 点「获取二维码」。
2. App 调用腾讯官方接口创建绑定任务，生成**动态二维码**（每次任务不同）；用手机 QQ 扫码即可进入官方「连接到 QQ Bot」绑定界面。
3. 在手机上选一个机器人点「连接」，App 每 2 秒轮询一次；绑定成功后自动解密并回填 **AppID / AppSecret**，无需手填。
4. 点「保存」→ 回「QQ」页「启动机器人」。二维码过期或想换一个，点「刷新二维码」重新生成。

> 绑定走 q.qq.com 官方 `create_bind_task` / `poll_bind_result` 接口；凭证用本次任务随机生成的 32 字节密钥经 AES-256-GCM 解密，密钥只留在本机内存。浏览器面板不参与绑定（机器人引擎只在 App 内）。

### B. 手动创建（备用）

1. 打开 [QQ 开放平台](https://q.qq.com/)，用 QQ **扫码登录**，进入「我的机器人」→ 创建机器人，填昵称与简介。
2. 记下 **AppID** 与 **AppSecret**（AppSecret 只在创建时完整展示，立即保存）。
3. 在机器人后台开通「群聊」能力，并在事件订阅里勾选：
   - `GROUP_AT_MESSAGE_CREATE`（群内 @机器人消息）
   - `C2C_MESSAGE_CREATE`（私聊消息）
4. 把机器人加进群，二选一：
   - **在 QQ 里**：群设置 → 群机器人 → 搜索机器人名称 → 添加（需群管理权限）。
   - **在机器人后台**：用「添加到群」二维码，让群主扫码授权入群。
5. 建议使用测试群先验证，确认回复正常后再用于正式群。

## 三、在 MC Node App 里配置

打开手机 App 底部「QQ」页，点「创建机器人」会弹出与 LangBot 同款布局的向导：

- **① 消息平台类别**：QQ 官方机器人（Websocket，推荐）。
- **选择创建方式**：扫码一键创建（动态二维码，手机 QQ 扫码进入官方「连接到 QQ Bot」绑定界面，凭证自动回填）/ 手动创建。
- **机器人 ID**：默认 `default`。
- **配置文件（可选）**：可一并填大模型参数。

> 说明：1.0.6 起「扫码一键创建」用的是真扫码绑定（见第二节 A），扫码后凭证自动回填，不再需要手动复制；「手动创建」仍可自行填写 AppID / AppSecret。

配置要点：

1. **QQ 机器人凭证**：填 AppID、AppSecret。
2. **大模型**：从厂商下拉选择后会自动填好 API 地址与默认模型，再填 API Key 即可。
   - 支持 OpenAI / DeepSeek / Kimi / 智谱 GLM / 通义千问 / MiniMax / Groq / 硅基流动 / Ollama / Google Gemini / Anthropic Claude / 自定义。
   - 后端自动按协议适配：OpenAI 兼容走 `/chat/completions`，Gemini 走 `generateContent`，Claude 走 `/v1/messages`（含 `anthropic-version` 头）。
   - 选「自定义」可手填任意 OpenAI 兼容地址（若已是完整 `/chat/completions` 地址直接填也可以）。
   - Ollama 等本地服务可填 `http://局域网IP:11434/v1`，Key 填任意非空字符串。
3. **触发规则**：官方机器人天然只收到群内 @它的消息；私聊可开关。
4. 点「保存配置」，再点「启动机器人」。状态显示「● 已连接」即成功。
5. 在群里 @机器人 说话，或在 QQ 里私聊它，即可收到大模型回复。

内置指令：`/help` 查看帮助，`/clear` 清除当前会话记忆。

## 四、技术细节（供二次开发）

- **扫码绑定协议（1.0.6，参考 `@tencent-connect/qqbot-connector` v1.2.0）**：
  - `POST https://q.qq.com/lite/create_bind_task`，body `{"key": "<32 字节随机 Base64>"}` → `data.task_id`（同时返回 `retcode=0`）。
  - 二维码内容：`https://q.qq.com/qqbot/openclaw/connect.html?task_id=<urlencoded>&source=mcnode&_wv=2`。
  - `POST https://q.qq.com/lite/poll_bind_result`，body `{"task_id":...}` → `data.status`（1 等待扫码 / 2 完成 / 3 过期）与 `bot_appid`、`bot_encrypt_secret`、`user_openid`。
  - `bot_encrypt_secret` = Base64(nonce 12 + ciphertext + tag 16)，以 create 时的 key 做 **AES-256-GCM** 解密得到 AppSecret（Java：`AES/GCM/NoPadding`，密文与 tag 拼接传入 `doFinal`）。
  - 二维码由 App 内置编码器生成（byte 模式 / 纠错等级 M / version 1-10，含校准图形、版本信息与 BCH 格式信息；已与 `python-qrcode` 在 version 2/5/7/8 上逐模块比对一致）。
- **Token**：`POST https://bots.qq.com/app/getAppAccessToken`，请求体 `{"appId":..., "clientSecret":...}`，返回 `access_token`（约 7200s，提前 60s 刷新）。鉴权头 `Authorization: QQBot <token>` + `X-Union-Appid: <appId>`。
- **网关**：`GET https://api.sgroup.qq.com/gateway/bot`（带上述鉴权头）返回 `url`，连接该 wss。
- **WebSocket 协议**（参考官方 botpy）：
  - `op=10` Hello → 发送 `op=2` Identify：`{"shard":[0,1],"token":"QQBot <token>","intents":33554432}`（intents = `1<<25`，群与私聊事件）。
  - `op=1` 心跳：`{"op":1,"d":<last_seq>}`，间隔取 Hello 的 `heartbeat_interval`。
  - `op=0` Dispatch：群事件 `t=GROUP_AT_MESSAGE_CREATE`，私聊 `t=C2C_MESSAGE_CREATE`，消息在 `d.content` / `d.id` / `d.group_openid` / `d.user_openid`。
  - `op=7` 重连、`op=9` 会话失效、`op=10` 时若有 session_id 则发 `op=6` Resume。
- **回复消息**：
  - 群：`POST https://api.sgroup.qq.com/v2/groups/{group_openid}/messages`，body `{"content":..., "msg_id":...}`（被动回复不占主动消息额度）。
  - 私聊：`POST https://api.sgroup.qq.com/v2/users/{user_openid}/messages`，同上。
- 断线 3~30 秒指数退避自动重连；App 持唤醒锁防息屏断线；状态与最近 100 条日志在 App「QQ」页可见。

## 五、常见问题

| 现象 | 排查 |
|---|---|
| 状态一直「连接中」/「异常」 | 检查 AppID / AppSecret 是否正确；手机网络能否访问 `api.sgroup.qq.com`；查看运行日志里的 HTTP 错误码。 |
| 连上了但群里没反应 | 确认机器人已加入该群；官方机器人只接收群内 @它的消息；后台已订阅群消息事件。 |
| 收到消息但 AI 不回复 | 检查大模型 API 地址 / Key / 模型名；日志里会显示 AI HTTP 错误码。 |
| 群里回复两次 | 只在一台手机 App 上启动机器人，或关闭其他机器人实例。 |
| 提示无权限发消息 | 确认已开通群聊能力；被动回复需在有效时间窗内用收到的 `msg_id` 回复。 |
| 息屏后断连 | App 会持唤醒锁；若系统仍杀后台，请关闭电池优化、把 App 加入后台白名单。 |

## 六、安全与合规

- 走官方接口，符合 QQ 用户协议；但机器人仅在你有管理权限的群生效。
- AppSecret 泄露后他人可完全控制机器人，切勿外传或截图分享。
- 群发频率受官方限制，避免高频刷屏；主动消息有每日额度，被动回复不受限。
- 面向大量用户的正式产品，请在 QQ 开放平台完成相应资质认证。
