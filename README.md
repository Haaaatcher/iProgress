<p align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="brand/masters/iprogress-horizontal-dark.svg">
    <img src="brand/masters/iprogress-horizontal.svg" alt="iProgress" width="480">
  </picture>
</p>

# iProgress

[![Rust](https://img.shields.io/badge/Rust-2024-black?logo=rust)](https://www.rust-lang.org/)
[![Node.js](https://img.shields.io/badge/Node.js-22%2B-5FA04E?logo=nodedotjs&logoColor=white)](https://nodejs.org/)
[![Python](https://img.shields.io/badge/Python-3.11%2B-3776AB?logo=python&logoColor=white)](https://www.python.org/)
[![Platform](https://img.shields.io/badge/platform-Windows%2010%2F11-0078D6?logo=windows)](https://github.com/Haaaatcher/iProgress)
[![License: MITNC-1.0](https://img.shields.io/badge/License-MITNC--1.0-red.svg)](LICENSE)

> 为 AI 生成的批量程序提供本机实时进度显示、Agent Skill 约束与只读校验。

AI 生成的程序通过 SDK 上报进度，`iprogressd` 在内存中维护运行状态，独立顶层窗口 `iprogress-viewer` 实时显示。Agent Skill 在编码阶段确保批量程序使用 SDK 包装、上报进度并启动本地服务；`iprogress` 负责启动服务和只读校验。可选的 OpenCode 插件可在终端界面中显示进度并接管 UI lease；MVP 不引入 MCP 层。

> [!NOTE]
> 这是 MVP 的可运行实现，范围对齐 [`docs/MVP-TECHNICAL-DESIGN.md`](docs/MVP-TECHNICAL-DESIGN.md)。

## 特性

- **本机运行**：服务只监听 `127.0.0.1:43127`，不依赖云端或数据库。
- **零依赖 SDK**：TypeScript SDK（Node.js 22+）零运行时依赖；Python SDK（Python 3.11+）仅使用标准库。
- **独立进度窗口**：Windows 10/11 置顶悬浮卡片，支持深/浅主题切换并记住选择；最多同时显示 3 个活动任务，无 `total` 时显示不确定进度。
- **OpenCode 插件**：TUI 侧边栏与底部紧凑进度条实时显示活动任务；仅在实际绘制进度时续租 UI lease，自动接管/让出独立 viewer。
- **Agent 友好**：Skill 负责编码期接入约束，`iprogress` CLI 负责启动服务与只读校验；不提供 MCP server。
- **可靠上报**：256 项有界队列、失败重试、按 `event_id` 幂等，服务不可用时不向业务程序抛错。

## 架构

```mermaid
flowchart LR
  App["生成程序"] --> SDK["TS / Python SDK"]
  SDK -->|"HTTP：上报事件"| Service["iprogressd<br/>状态与 HTTP API"]
  Agent["Agent<br/>OpenCode"] --> Skill["iProgress Skill<br/>编码期接入约束"]
  Skill -->|"shell"| CLI["iprogress"]
  CLI -->|"HTTP：查询 / 启动服务"| Service
  Service -->|"SSE：实时状态"| Viewer["iprogress-viewer<br/>独立 UI 主显示"]
  Host["OpenCode 插件（可选）"] -->|"SSE + UI lease"| Service
  Service -->|"snapshot / run / removed"| Host
```

## 组件

| 路径 | 说明 |
|---|---|
| `crates/iprogress-core` | 事件 schema、校验、数据目录/token 路径等共享逻辑 |
| `crates/iprogressd` | Rust/Axum HTTP 服务，`127.0.0.1:43127`，唯一状态所有者 |
| `crates/iprogress-viewer` | `eframe/egui` 独立置顶窗口，订阅 SSE |
| `crates/iprogress-cli` | 只读 CLI，按需启动服务并校验 run |
| `skills/iprogress` | 完整 Skill 产物：`SKILL.md` + Windows exe + TS/Python SDK |
| `plugins/opencode` | 可选 OpenCode TUI 宿主插件：显示活动任务、续租 UI lease |
| `sdk/typescript` | Node.js 22+ SDK，零运行时依赖 |
| `sdk/python` | Python 3.11+ SDK，仅标准库 |
| `contracts/v1` | JSON Schema 与跨语言契约 fixture |
| `scripts` | Skill 打包、CLI/SSE smoke 与端到端验收脚本 |

## 快速开始

前置要求：Rust 工具链、Node.js 22+、Python 3.11+（可选），以及 Windows 10/11（用于独立 viewer）。

```powershell
# 1. 构建
cargo build --workspace
cd sdk/typescript; npm install; cd ../..

# 2. 启动服务（会在有活动任务时自动拉起 viewer）
.\target\debug\iprogressd.exe

# 3. 另开终端，运行任一 SDK demo
cd sdk/typescript
node examples/demo.mjs

cd ../python
$env:PYTHONPATH = (Get-Location).Path
python examples/demo.py
```

默认数据目录为 `%LOCALAPPDATA%\iProgress`，bearer token 位于其中的 `token` 文件。SDK、viewer 和 CLI/Skill 都从同一目录读取。

## SDK

### TypeScript

```ts
import { withRun } from "@iprogress/sdk";

await withRun({ title: "Index repository", total: 10, unit: "files" }, async (run) => {
  for (let i = 1; i <= 10; i += 1) {
    run.progress(i, 10, "files", `Indexed ${i} files`);
  }
});
```

也可使用 `ProgressRun.start({...})`、`run.progress()`、`run.log()`、`run.complete()` / `run.fail()`。事件进入 256 项有界队列，按顺序后台发送；网络错误和 5xx 最多重试 3 次，服务不可用时只告警并丢弃，不向业务程序抛错。

```powershell
cd sdk/typescript
npm test      # 编译 + 单元测试 + 契约 fixture
npm run demo
```

更多细节见 [`sdk/typescript/README.md`](sdk/typescript/README.md)。

### Python

```python
from iprogress import with_run

with with_run("Index repository", total=10, unit="files") as run:
    for i in range(1, 11):
        run.progress(i, 10, "files", f"Indexed {i} files")
```

```powershell
cd sdk/python
$env:PYTHONPATH = (Get-Location).Path
python -m unittest discover -s tests -v
python examples/demo.py
```

更多细节见 [`sdk/python/README.md`](sdk/python/README.md)。

> [!IMPORTANT]
> SDK 不启动服务；请先运行 `iprogressd`，或使用 `iprogress`（它会自动启动服务）。

## HTTP API

所有请求要求 `Authorization: Bearer <token>`，服务只监听 loopback。

| 接口 | 用途 |
|---|---|
| `POST /v1/events` | 上报事件；重复 `event_id` 幂等，新事件返回 `202` |
| `GET /v1/stream` | SSE；连接时发 `snapshot`，随后发 `run` / `removed` |
| `GET /v1/runs` | 运行列表，支持 `?status=running&limit=50` |
| `GET /v1/runs/{id}` | 单个运行摘要 |
| `GET /v1/runs/{id}/events` | 事件历史，支持 `?since_seq=` |
| `GET /v1/ui-snapshot` | UI 快照（运行列表 + 有效 host lease） |
| `POST /v1/ui-clients/lease` | 宿主插件续租，`{host, client_id, ttl_seconds}`，TTL 1–10 秒 |

事件类型：`run.started`、`progress.updated`、`log`、`run.completed`、`run.failed`。每个 run 必须以 `run.started` 开始；结束后拒绝新事件。契约见 [`contracts/v1/event.schema.json`](contracts/v1/event.schema.json)。

## CLI 与 Skill

MVP 的 agent 接入方式是 **Skill + `iprogress`**，不提供 MCP server：

- **Skill 是编码期约束**：识别批量/长任务，要求生成的代码使用 `withRun` / `with_run` 包装、逐项上报进度，并在执行前确保服务已启动。
- **`iprogress` 是执行期工具**：`ensure` 启动服务，`runs` / `run` / `events` 用于校验结果。
- Skill 不直接访问 HTTP，也不会接触 bearer token；stdout 只输出数据，诊断写 stderr。
- CLI 默认自动启动 `iprogressd`；不需要用户手动拉起服务，也不允许 Skill 直接 start/kill 进程。

### CLI

```powershell
$skill = "C:\path\to\skills\iprogress"
$cli = Join-Path $skill "bin\win-x64\iprogress.exe"

& $cli runs --json
& $cli runs --json --status running --limit 20
& $cli run <run_id> --json
& $cli events <run_id> --json --limit 30
& $cli events <run_id> --json --since-seq 42
& $cli events <run_id> --json --all
& $cli snapshot --json
& $cli ensure
```

| 命令 | 用途 |
|---|---|
| `ensure` | 需要时启动 `iprogressd` |
| `runs` | 列出 run，可过滤状态和数量 |
| `run <id>` | 查询单个 run |
| `events <id>` | 事件历史，默认只取最新 100 条 |
| `snapshot` | active run 数与 UI lease 快照 |

`events` 的 JSON 输出包含 `total` 和 `truncated`，agent 可以判断是否截断。`--no-start` 用于诊断“服务未启动”的情况。

### Skill 产物与安装

`skills/iprogress` 本身就是完整产物，不需要安装脚本：

```text
skills/iprogress/
  SKILL.md
  README.md
  manifest.json
  bin/win-x64/
    iprogressd.exe
    iprogress.exe
    iprogress-viewer.exe
  sdk/typescript/
  sdk/python/
  contracts/v1/
```

需要刷新产物时运行打包脚本（不是安装器）：

```powershell
.\scripts\package-skill.ps1
```

从 GitHub 直接安装（需要 Node.js 22.20+，无需克隆仓库或本地构建）：

```powershell
# OpenCode，项目级安装
npx skills add Haaaatcher/iProgress --skill iprogress -a opencode -y

# 全局安装
npx skills add Haaaatcher/iProgress --skill iprogress -a opencode -g -y
```

开发时也可以从本地仓库目录安装，或手动复制整个目录到 agent 的 skills 根目录：

```powershell
npx skills add .\skills\iprogress --skill iprogress -a opencode -y

# 手动复制（OpenCode）
$dest = "$env:USERPROFILE\.config\opencode\skills\iprogress"
Remove-Item -Recurse -Force $dest -ErrorAction SilentlyContinue
Copy-Item -Recurse ".\skills\iprogress" $dest
```

`npx skills` 会写入 `.agents/skills/iprogress`（或全局目录），并把 `bin/win-x64`、SDK 和契约一起复制；消费项目会生成 `skills-lock.json`。不需要管理员权限，也不需要把 exe 加入 PATH。

生成程序安装 bundled SDK：

```powershell
$skill = "C:\path\to\skills\iprogress"
npm install "$skill\sdk\typescript"          # TypeScript
pip install -e "$skill\sdk\python"           # Python
```

### 使用

安装并重载 agent 后，让它写或改一个批量程序，例如：

> “写一个脚本，把 data 目录下所有 CSV 导入数据库，并显示进度。”
>
> “这个批量爬取脚本运行很久，加上进度显示。”

Skill 的预期行为：

1. 识别这是批量任务。
2. 要求代码使用 `withRun` / `with_run`，而不是手写 HTTP 或 token。
3. 在执行前运行 `iprogress ensure`，服务不存在时自动启动。
4. 逐项上报 `current/total/unit`，成功 `complete`、异常 `fail`。
5. 运行一次并用 `runs` / `events` 校验，确认 run 不是卡在 `running`。

自定义 `IPROGRESS_DATA_DIR` / `IPROGRESS_PORT` 时，CLI 从当前 shell 继承，不需要在 Skill 里写死。无桌面环境可设置 `IPROGRESS_DISABLE_VIEWER=1`，只影响 viewer，不影响 CLI/SDK。服务日志在 `%LOCALAPPDATA%\iProgress\daemon.log`。

## OpenCode 插件

`plugins/opencode` 是可选的 OpenCode TUI 宿主插件：在侧边栏和底部显示活动任务，通过 `/v1/stream` 实时更新，并仅在槽位实际渲染活动进度时续租 UI lease。未安装、未启用或未实际绘制时，独立 viewer 继续工作。

```powershell
cd plugins\opencode
npm install
npm run build
npm test
```

构建后把插件目录加入 OpenCode 配置：

```jsonc
// OpenCode V2: opencode.json(c)
{
  "$schema": "https://opencode.ai/config.json",
  "plugins": ["./plugins/opencode"]
}
```

```jsonc
// OpenCode V1: tui.json
{
  "$schema": "https://opencode.ai/tui.json",
  "plugin": ["./plugins/opencode"]
}
```

配置项、V1/V2 差异与行为细节见 [`plugins/opencode/README.md`](plugins/opencode/README.md)。

## 显示与 UI 接管

- viewer 是置顶、可拖动的圆角悬浮卡片：卡片轮廓与外描边均由 egui 以同一圆角半径抗锯齿绘制，并关闭 Windows DWM 自带圆角、默认边框与未装饰窗口阴影，避免出现内外两套圆弧或矩形外框；卡片内部完全不透明，无蒙版/阴影层，无任务栏图标，最多显示 3 个活动任务；无 `total` 时显示不确定进度。整个标题栏左侧区域都可拖动窗口。标题栏右侧的太阳/月亮按钮可切换深色/浅色主题，选择保存在数据目录的 `viewer-theme` 文件中，下次启动继续生效。
- viewer 没有生存计时器：任务结束后继续停留在 `Finished` 或 `No active tasks` 状态，直到用户点击关闭；服务不可达时也只显示重连状态，不自动退出。
- 存在有效 host lease 时 `iprogressd` 会关闭独立 viewer；lease 过期且仍有活动任务时重新拉起。用户手动关闭 viewer 后，同一批任务内不会被强行重新拉起。
- OpenCode 插件以 `host: "opencode"` 和每个 TUI 实例的 `client_id` 每秒续租 3 秒 lease，但只在 TUI 槽位实际绘制活动任务时续租；没有活动任务、插件卸载或槽位未渲染时停止续租，lease 自然过期。
- viewer 按服务端点使用命名互斥量防止同一服务出现重复窗口；服务重启后旧 viewer 会重连。

## 验收

一键执行构建、Rust/TS/Python 测试、OpenCode 插件测试、HTTP 端到端、SSE、完整 Skill 产物和 bundled SDK 检查：

```powershell
.\scripts\acceptance.ps1
```

包含真实窗口的显示验收（验证启动、lease 接管/恢复、任务结束后不自动退出、模拟用户关闭窗口）：

```powershell
.\scripts\acceptance.ps1 -IncludeViewer
```

`-IncludeViewer` 会在任务完成后继续观察 viewer **15 秒**，确认它仍然保持打开，然后发送窗口关闭请求；可以调整观察时长：

```powershell
.\scripts\acceptance.ps1 -IncludeViewer -ViewerObserveSeconds 30
```

手工运行 `node examples/demo.mjs` 或 `python examples/demo.py` 默认约 10 秒的活动进度；结束后 viewer 会一直停留在 `Finished` 状态，直到点击右上角关闭按钮。

手工验收步骤：

1. 运行 `.\skills\iprogress\bin\win-x64\iprogress.exe ensure`，再运行 TS 或 Python demo，确认 viewer 出现并实时更新。
2. 同时启动多个 run，确认最多显示 3 个卡片和 “+N more running”。
3. 任务结束后确认 viewer 继续显示 `Finished`，不会自动消失；点击关闭按钮后才退出。
4. 将 `skills/iprogress` 复制到 `%USERPROFILE%\.config\opencode\skills\iprogress`，重载 agent（OpenCode 可用 `/reload`），让它写一个批量处理脚本；确认代码使用 `withRun` / `with_run`，执行前调用 `iprogress ensure`，并能在 viewer 中看到进度。
5. 调用两次相同 `event_id` 的 `POST /v1/events`，确认第二次返回 `duplicate: true` 且不重复计数。

## 边界与限制

> [!WARNING]
> 状态仅保存在内存中，服务重启后运行记录会丢失；已结束的 run 也会在 24 小时后清理。

- 数据目录 token 受当前 OS 用户目录权限保护。
- 最多 500 个 run、每 run 1,000 条事件、全局 50,000 条或 64 MiB；结束的 run 保留 24 小时。
- 事件 `message` 最多 4,096 个字符；未知字段按契约拒绝。
- 有界队列满时优先丢弃中间进度/日志，保留 `run.started` 和终止事件。
- 本仓库 MVP 以 Windows 10/11 的独立 viewer 为主显示；OpenCode 插件位于 `plugins/opencode`，是可选的 TUI 宿主集成，不影响 viewer 工作；DeepSeek Harness 等其它宿主仍为后续适配。

## 文档

- [MVP 技术方案](docs/MVP-TECHNICAL-DESIGN.md)
- [线协议契约（v1）](contracts/README.md)
- [TypeScript SDK](sdk/typescript/README.md)
- [Python SDK](sdk/python/README.md)
- [iProgress Skill](skills/iprogress/README.md)
- [OpenCode 插件](plugins/opencode/README.md)
- [品牌与 Logo 指南](brand/GUIDELINES.md)

## 协议

本项目采用 [MIT + NO CLAUDE License (MITNC-1.0)](LICENSE) 授权。
