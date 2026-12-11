# iProgress MVP 技术方案（V1）

> **用途：**供团队评审 MVP 范围和架构。实现细节以代码和协议 schema 为准。

## 目标与范围

AI 生成的程序通过 SDK 上报运行进度；MVP 默认在独立 UI 窗口显示，并通过 MCP 提供查询能力。

| 模块 | MVP 决策 |
|---|---|
| SDK | TypeScript（Node.js 22+）、Python 3.11+ |
| 进度服务 | Rust `iprogressd`（Tokio/Axum）；唯一状态所有者 |
| MCP | Rust stdio 适配器（`rmcp`）；转发查询、按需启动进度服务 |
| 进度显示 | Rust `iprogress-viewer`（`eframe/egui`）独立进程，是 MVP 主显示 |
| viewer 平台 | Windows 10/11 |
| 状态存储 | 内存；服务重启后清空 |
| 通信 | 本机 HTTP；不依赖云端或数据库 |
| 宿主插件 | Claude Code Desktop、OpenCode、DeepSeek Harness 等后续适配，不是 MVP 依赖 |

## 架构

```mermaid
flowchart LR
  App["生成程序"] --> SDK["TS / Python SDK"]
  SDK -->|"HTTP：上报事件"| Service["iprogressd<br/>状态与 HTTP API"]
  MCPClient["MCP 客户端"] -->|"stdio"| Adapter["iprogress-mcp"]
  Adapter -->|"HTTP：查询 / 启动服务"| Service
  Service -->|"SSE：实时状态"| Viewer["iprogress-viewer<br/>独立 UI 主显示"]
  Host["未来宿主插件"] -.->|"snapshot + UI lease"| Service
```

`iprogress-mcp` 启动时确保 `iprogressd` 已运行。MCP 适配器退出不会关闭进度服务；没有 MCP 客户端时可用 CLI 手动启动。`iprogressd` 在有活动任务且没有有效宿主 UI lease 时启动 viewer。

### UI 接管规则

| 状态 | 显示行为 |
|---|---|
| MVP（没有宿主插件） | 独立 viewer 显示进度 |
| 未来插件实际绘制进度并续租 lease | 关闭独立 viewer，由宿主 UI 显示 |
| lease 过期且仍有活动任务 | 重新启动独立 viewer |
| 所有任务结束 | viewer 保留 5 秒后退出 |

Viewer 是置顶、可拖动的紧凑窗口，展示最多 3 个活动任务及进度条。未来插件须携带 `host` 与 `client_id`，仅在实际绘制进度时每秒续租；lease 3 秒过期。仅检测到宿主已安装或运行不算接管，避免插件未加载时丢失进度显示。

## 关键接口

服务仅绑定 `127.0.0.1:43127`，所有 HTTP 请求都要求 bearer token。

| 接口 | 用途 |
|---|---|
| `POST /v1/events` | SDK 上报一个进度事件 |
| `GET /v1/stream` | viewer / MCP 订阅状态更新 |
| `GET /v1/runs`、`GET /v1/runs/{id}` | 查询运行状态 |
| `GET /v1/runs/{id}/events` | 查询事件历史 |
| `GET /v1/ui-snapshot` | 后续宿主插件读取 UI 快照 |
| `POST /v1/ui-clients/lease` | 后续宿主插件声明正在显示进度 |

MCP 提供 `list_runs`、`get_run`、`get_run_events` 工具，以及 run 列表和单个 run 的只读资源。

## 事件与运行约束

- 事件类型：`run.started`、`progress.updated`、`log`、`run.completed`、`run.failed`。
- 每个事件包含版本、`event_id`、`run_id`、时间戳和消息；进度可附带 `current/total/unit`。
- 服务端为每个 run 分配递增序号；重复事件按 `event_id` 幂等处理。
- 每个 run 必须以 `run.started` 开始，完成或失败后不再接受新事件。
- 有 `total` 时显示百分比进度条；无 `total` 时显示不确定进度。

## 可靠性与边界

- SDK 使用 256 项有界队列；网络错误和 5xx 最多重试 3 次，进程被强制终止时未发送事件允许丢失。
- 服务不可用时 SDK 默认不影响业务程序，只警告并丢弃事件；MCP 适配器负责启动服务。
- 内存最多保留 500 个 run、每个 run 1,000 条事件；全局历史上限为 50,000 条或 64 MiB。已结束 run 保留 24 小时。
- 数据目录仅当前 OS 用户可访问；HTTP 只监听 loopback。MVP 不支持多 OS 用户并行共享同一服务。

## 实现顺序与验收

1. 固化事件 schema 和跨语言契约测试。
2. 实现 `iprogressd`、MCP 适配器及服务生命周期。
3. 实现独立 viewer；验证实时更新、重连、多任务和关闭行为。
4. 实现 TypeScript、Python SDK；验证程序上报后 viewer 能显示进度。
5. 后续再实现宿主插件及 UI lease；插件未实际显示时 viewer 必须继续工作。

当前仓库尚无代码、依赖清单或测试脚本，因此暂不定义开发命令。

## 后续插件参考

- [Claude Code Plugins](https://code.claude.com/docs/en/plugins/overview)
- [Claude Code Mods UI](https://code.claude.com/docs/en/plugins/mods/interface)
- [Claude Code Mods API](https://code.claude.com/docs/en/plugins/mods/api)
