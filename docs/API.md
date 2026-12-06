# MC Node 控制 API（供 AI / 脚本调用）

1.0.1 起节点支持可选 **API Key**。1.0.3 起鉴权范围调整为：**只约束外部 AI / 脚本调用**，浏览器面板与手机 App 访问永远免密钥，未设置密钥时所有请求都免鉴权。

## 1. 获取 Base URL

打开面板「设置 → 节点地址」，复制形如 `http://192.168.1.8:8081` 的地址。同一 WiFi 下的设备都能访问。

## 2. 设置 API Key

在手机 App「设置 → API Key（AI 控制）」或浏览器面板「设置 → API Key（AI 控制）」里点「生成」，然后点「复制」。
也可以调用接口：

```bash
# 首次设置（当前没有密钥时）
curl -X POST http://192.168.1.8:8081/api/auth/key \
  -H 'Content-Type: application/json' \
  -d '{}'

# 返回：{"ok":true,"key":"mcn_xxxxxxxx…","hint":"mcn_x…abcd"}
```

密钥保存在节点目录的 `node.toml` 的 `api_key` 字段；面板/App 把它保存在本机，不回显完整值。**修改或清除密钥必须带当前密钥。** 设置页只有「生成 / 复制 / 清除」三个按钮：输入框留空点「生成」会自动生成，填入自定义值点「生成」则设为该值。

> 1.0.3 起，浏览器面板与手机 App 本身访问节点**不需要密钥**：面板请求带 `X-MCNode-UI: 1` 头、文件下载带 `?ui=1`、首次打开面板后端会种下 `mcn_ui` Cookie，同源请求自动免鉴权。下面的密钥只给外部脚本 / AI 使用。

## 3. 调用接口

支持三种传密钥方式，任选其一：

```bash
# 推荐：请求头
curl -H 'X-API-Key: mcn_xxx…' http://192.168.1.8:8081/api/status

# 标准 Bearer
curl -H 'Authorization: Bearer mcn_xxx…' http://192.168.1.8:8081/api/status

# 查询参数（方便浏览器直接打开，注意会留在访问日志里）
curl 'http://192.168.1.8:8081/api/status?api_key=mcn_xxx…'
```

密钥错误或缺失时返回 `401` 和 JSON `{"error":"API Key 无效或缺失…"}`。`GET /health`、面板静态资源，以及带 `X-MCNode-UI: 1` / `?ui=1` / `mcn_ui` Cookie 的本机请求不需要密钥。

## 4. 常用端点

| 方法 | 路径 | 说明 |
|---|---|---|
| GET | `/health` | 存活探测，返回版本号 |
| GET | `/api/auth/status` | 是否已启用密钥、`hint` 脱敏摘要 |
| GET | `/api/status` | 节点概览：实例列表、版本、运行状态 |
| GET | `/api/instances` | 实例清单（用 POST 新建） |
| GET | `/api/instances/<id>` | 单实例状态 |
| POST | `/api/instances/<id>/start` | 启动 |
| POST | `/api/instances/<id>/stop` | 停止 |
| POST | `/api/instances/<id>/restart` | 重启 |
| DELETE | `/api/instances/<id>` | 删除实例 |
| GET | `/api/instances/<id>/logs?limit=300` | 服务端日志 |
| GET | `/api/instances/<id>/console?since=0` | 控制台增量输出 |
| POST | `/api/instances/<id>/console` | 向控制台发命令，body `{"line":"list"}` |
| GET | `/api/metrics` | 手机资源：内存 / 存储 / 进程占用 |
| GET | `/api/net` | 节点监听地址与局域网 URL |
| GET | `/api/tunnel` | 樱花内网穿透状态与隧道列表 |
| POST | `/api/tunnel/start` / `/api/tunnel/stop` | 启动 / 停止穿透 |
| GET | `/api/tunnel/log?since=0` | 穿透日志 |
| GET | `/api/mod-download/search?q=xxx` | 搜索 Modrinth 模组 |
| GET | `/api/engines` / `/api/runtime` | 引擎与 JRE 运行时 |

完整接口以 `mc-node/src/api.rs` 的路由表为准。

## 5. AI 调用建议

- 先 `GET /api/status` 拿实例 id 和运行状态，再决定启停。
- 停止 / 重启 / 删除属于破坏性操作，执行前先向用户确认。
- 控制台命令用 `POST /api/instances/<id>/console`，body 是 `{"line":"……"}`。
- 日志轮询用 `since` 游标（`GET /api/instances/<id>/console?since=<上次游标>`），不要每次拉全量。
- 密钥等价于完整控制权：不要写进公开仓库、截图或日志；用隧道对外暴露时也要保留密钥校验。

## 6. 密钥管理

```bash
# 重新生成（返回新 key，旧 key 立即失效）
curl -X POST -H 'X-API-Key: 当前密钥' http://192.168.1.8:8081/api/auth/key/regenerate

# 清除，恢复免鉴权
curl -X DELETE -H 'X-API-Key: 当前密钥' http://192.168.1.8:8081/api/auth/key

# 自定义密钥（至少 12 字符）
curl -X POST -H 'X-API-Key: 当前密钥' -H 'Content-Type: application/json' \
  -d '{"key":"my-custom-secret-key"}' http://192.168.1.8:8081/api/auth/key
```

清除后本机面板/App 保存的密钥也应点「清除」，否则后续请求会带着失效密钥（未启用时服务端不校验，仍可正常使用）。
