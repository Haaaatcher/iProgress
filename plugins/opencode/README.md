# iProgress OpenCode 插件

`@iprogress/opencode-plugin` 是 iProgress 的 OpenCode TUI 宿主插件。它在 OpenCode 终端界面中显示正在运行的 iProgress 任务，并在**实际绘制进度时**向本机 `iprogressd` 续租 UI lease，从而暂时接管独立 `iprogress-viewer` 窗口。

- 侧边栏显示最多 3 个活动任务：标题、百分比/不确定进度、进度条、计数、耗时和消息。
- 首页/输入区底部显示紧凑进度条与当前任务摘要。
- 通过 `/v1/stream` SSE 实时接收 `snapshot` / `run` / `removed` 事件，断线自动重连。
- 仅当 TUI 槽位实际渲染活动任务时，才每秒调用 `POST /v1/ui-clients/lease`（`host: "opencode"`，TTL 3 秒）。
- 没有活动任务、插件被禁用或槽位未渲染时不续租；lease 过期后，只要仍有活动任务，`iprogressd` 会重新拉起独立 viewer。
- 插件不启动 `iprogressd`，也不修改生成的程序；服务仍由 Skill / `iprogress ensure` 启动。

## 构建与测试

```powershell
cd plugins\opencode
npm install
npm run build
npm test
```

`dist/` 是构建产物，不提交到仓库；本地配置插件前需要先运行 `npm run build`。

## 安装

插件同时支持 OpenCode V2 和 V1 的 TUI 插件加载方式。

### OpenCode V2

包导出了服务器占位入口 `.` 和 TUI 入口 `./tui`。在项目或全局 `opencode.json(c)` 中加入插件目录（相对路径指向包含 `package.json` 的目录）：

```jsonc
{
  "$schema": "https://opencode.ai/config.json",
  "plugins": [
    {
      "package": "./plugins/opencode",
      "options": {
        "enabled": true
      }
    }
  ]
}
```

配置保存后 OpenCode 会热重载插件，不需要重启。

### OpenCode V1

V1 的 TUI 插件配置在 `tui.json` 的 `plugin` 数组中：

```jsonc
{
  "$schema": "https://opencode.ai/tui.json",
  "plugin": ["./plugins/opencode"]
}
```

也可以运行 `opencode plugin ./plugins/opencode`，让 OpenCode 识别 `exports["./tui"]` 并更新配置。使用 npm 包时把路径替换为包名即可。

## 配置项

通过插件 `options` 传入（均为可选）：

| 选项 | 默认值 | 说明 |
|---|---|---|
| `enabled` | `true` | 设为 `false` 时不连接服务、不注册槽位、不续租 |
| `url` | `IPROGRESS_URL` 或 `http://127.0.0.1:43127` | iProgress 服务地址 |
| `dataDir` | `IPROGRESS_DATA_DIR` 或 `%LOCALAPPDATA%\iProgress` | 读取 `token` 的数据目录 |
| `host` | `opencode` | lease 的 `host` 字段 |
| `clientId` | 每个 TUI 实例随机生成 | lease 的 `client_id` |
| `leaseTtlSeconds` | `3` | lease TTL，限制在 1–10 秒 |
| `maxVisibleRuns` | `3` | 侧边栏最多显示的任务数 |

服务地址、端口、数据目录和 token 也遵循现有环境变量：`IPROGRESS_URL`、`IPROGRESS_PORT`、`IPROGRESS_DATA_DIR`、`IPROGRESS_TOKEN`。插件与 SDK、viewer、CLI 读取同一个 `token` 文件；`token` 不存在时会安静重试，直到服务启动并创建它。

## 行为细节

- 启动时连接 `/v1/stream`；服务未启动或 token 尚未生成时按约 800ms 重连。
- SSE 断开后显示 `reconnecting` / `!` 提示，但保留最近一次快照。
- `markRendered()` 只在 `ProgressSidebar` / `ProgressCompact` 的活动任务渲染路径中调用。租约续期还要求最近一次渲染发生在 1.5 秒内，避免槽位未挂载或界面不可见时误占显示。
- 所有任务结束后停止续租；插件卸载/禁用时中止 SSE 和定时器，不主动撤销 lease，让其按 TTL 自然过期。
- 插件失败或服务不可达不影响独立 viewer；插件不实际绘制时不会注册有效 lease。

## 验收

`scripts/acceptance.ps1` 会构建并运行本插件单元测试，并在真实 `iprogressd` 上运行 `scripts/plugin-smoke.mjs`，验证：

1. SSE 快照和活动任务实时更新；
2. 槽位未渲染前不会发送 lease；
3. 渲染后 lease 的 `host` / `client_id` 正确续期；
4. 任务结束后停止续租；
5. 插件停止后 lease 按 TTL 过期。
