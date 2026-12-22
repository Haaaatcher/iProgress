<p align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="../brand/masters/iprogress-horizontal-dark.svg">
    <img src="../brand/masters/iprogress-horizontal.svg" alt="iProgress" width="360">
  </picture>
</p>

# iProgress MVP 技术方案（V1）

> **用途：**供团队评审 MVP 范围和架构。实现细节以代码和协议 schema 为准。

## 目标与范围

AI 生成的程序通过 SDK 上报运行进度；MVP 在独立 UI 窗口显示。Agent Skill 在编码阶段约束批量程序使用 SDK 包装并确保服务运行，`iprogress` 负责启动服务和只读校验。MVP 不引入 MCP 层。

| 模块 | MVP 决策 |
|---|---|
| SDK | TypeScript（Node.js 22+）、Python 3.11+ |
| 进度服务 | Rust `iprogressd`（Tokio/Axum）；唯一状态所有者 |
| CLI | Rust crate `iprogress-cli`，可执行文件 `iprogress`；只读查询、按需启动进度服务 |
| Agent Skill | `skills/iprogress/SKILL.md`；约束批量程序使用 SDK 包装、上报进度并启动服务 |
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
  Agent["Agent<br/>OpenCode / Claude Code"] --> Skill["iProgress Skill<br/>编码期接入约束"]
  Skill -->|"shell"| CLI["iprogress"]
  CLI -->|"HTTP：查询 / 启动服务"| Service
  Service -->|"SSE：实时状态"| Viewer["iprogress-viewer<br/>独立 UI 主显示"]
  Host["未来宿主插件"] -.->|"snapshot + UI lease"| Service
```

`iprogress` 启动时确保 `iprogressd` 已运行；它退出不会关闭服务。Skill 在编码阶段识别批量任务，要求生成的程序使用 SDK 包装并逐项上报，执行前通过 `iprogress ensure` 启动服务；Skill 不持有 token，也不直接调用 HTTP。`iprogressd` 在有活动任务且没有有效宿主 UI lease 时启动 viewer。

### UI 接管规则

| 状态 | 显示行为 |
|---|---|
| MVP（没有宿主插件） | 独立 viewer 显示进度 |
| 未来插件实际绘制进度并续租 lease | 关闭独立 viewer，由宿主 UI 显示 |
| lease 过期且仍有活动任务 | 重新启动独立 viewer |
| 所有任务结束 | viewer 继续显示，直到用户关闭（或被宿主 lease 接管） |

Viewer 是置顶、可拖动的紧凑窗口，展示最多 3 个活动任务及进度条，支持标题栏深/浅主题切换并持久化选择。Viewer 没有生存计时器：任务结束后保持在 `Finished` / `No active tasks` 状态，直到用户关闭；服务暂时不可达时保持重连，不自动退出。未来插件须携带 `host` 与 `client_id`，仅在实际绘制进度时每秒续租；lease 3 秒过期。仅检测到宿主已安装或运行不算接管，避免插件未加载时丢失进度显示。

## 关键接口

服务仅绑定 `127.0.0.1:43127`，所有 HTTP 请求都要求 bearer token。

| 接口 | 用途 |
|---|---|
| `POST /v1/events` | SDK 上报一个进度事件 |
| `GET /v1/stream` | viewer 订阅状态更新 |
| `GET /v1/runs`、`GET /v1/runs/{id}` | 查询运行状态 |
| `GET /v1/runs/{id}/events` | 查询事件历史 |
| `GET /v1/ui-snapshot` | 后续宿主插件读取 UI 快照 |
| `POST /v1/ui-clients/lease` | 后续宿主插件声明正在显示进度 |

## CLI 与 Skill

Skill 的主要职责是**编码约束**，不是事后查询：批量/长任务必须使用 `withRun` / `with_run`（或 `ProgressRun`）包装，按项上报进度，并在执行前运行 `ensure`。`iprogress` 是执行期辅助工具，命令均为只读：

| 命令 | 用途 |
|---|---|
| `iprogress ensure` | 需要时启动服务 |
| `iprogress runs [--status] [--limit] --json` | 列出 run |
| `iprogress run <id> --json` | 查询单个 run |
| `iprogress events <id> [--since-seq] [--limit] [--all] --json` | 查询事件历史 |
| `iprogress snapshot --json` | active run 数与 UI lease 快照 |

`--json` 时 stdout 只包含数据，诊断写 stderr；`events` 默认返回最新 100 条并标记 `truncated`。Skill 负责在写代码时判断是否属于批量任务、选择 SDK 包装、启动服务并做一次结果校验；查询命令只用于验证，不是 Skill 的主能力。最终产物是完整目录 `skills/iprogress/`：`SKILL.md`、`bin/win-x64/`、bundled SDK、`contracts/v1/` 和 `manifest.json`。不提供安装脚本；用户通过 `npx skills add Haaaatcher/iProgress --skill iprogress` 从 GitHub 安装，或把整个目录复制到 agent 的 skills 根目录。

## 事件与运行约束

- 事件类型：`run.started`、`progress.updated`、`log`、`run.completed`、`run.failed`。
- 每个事件包含版本、`event_id`、`run_id`、时间戳和消息；进度可附带 `current/total/unit`。
- 服务端为每个 run 分配递增序号；重复事件按 `event_id` 幂等处理。
- 每个 run 必须以 `run.started` 开始，完成或失败后不再接受新事件。
- 有 `total` 时显示百分比进度条；无 `total` 时显示不确定进度。

## 可靠性与边界

- SDK 使用 256 项有界队列；网络错误和 5xx 最多重试 3 次，进程被强制终止时未发送事件允许丢失。
- 服务不可用时 SDK 默认不影响业务程序，只警告并丢弃事件；`iprogress` / Skill 负责启动服务。
- 内存最多保留 500 个 run、每个 run 1,000 条事件；全局历史上限为 50,000 条或 64 MiB。已结束 run 保留 24 小时。
- 数据目录仅当前 OS 用户可访问；HTTP 只监听 loopback。MVP 不支持多 OS 用户并行共享同一服务。

## 实现顺序与验收

1. 固化事件 schema 和跨语言契约测试。
2. 实现 `iprogressd`、`iprogress`、Skill 及服务生命周期。
3. 实现独立 viewer；验证实时更新、重连、多任务、持久显示和用户关闭行为。
4. 实现 TypeScript、Python SDK；验证程序上报后 viewer 能显示进度。
5. 后续再实现宿主插件及 UI lease；插件未实际显示时 viewer 必须继续工作。

## 实现状态

本仓库已按上述方案落地 Rust 工作区、TypeScript/Python SDK、独立 viewer、`iprogress`、完整 Skill 产物及契约 fixture。开发、打包和验收命令见根目录 `README.md`；一键验收入口为：

```powershell
.\scripts\acceptance.ps1
.\scripts\acceptance.ps1 -IncludeViewer
```

## 后续插件参考

- [Claude Code Plugins](https://code.claude.com/docs/en/plugins/overview)
- [Claude Code Mods UI](https://code.claude.com/docs/en/plugins/mods/interface)
- [Claude Code Mods API](https://code.claude.com/docs/en/plugins/mods/api)
