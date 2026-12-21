<p align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="../../brand/masters/iprogress-horizontal-dark.svg">
    <img src="../../brand/masters/iprogress-horizontal.svg" alt="iProgress" width="320">
  </picture>
</p>

# @iprogress/sdk

TypeScript SDK for [iProgress](../../README.md), Node.js 22+.

```ts
import { withRun } from "@iprogress/sdk";

await withRun({ title: "Index repository", total: 10, unit: "files" }, async (run) => {
  for (let i = 1; i <= 10; i += 1) {
    run.progress(i, 10, "files", `Indexed ${i} files`);
  }
});
```

Explicit control:

```ts
import { ProgressRun } from "@iprogress/sdk";

const run = ProgressRun.start({ title: "Build docs", total: 3, unit: "pages" });
run.progress(1, 3, "pages");
run.log("Checking links");
await run.complete("Build finished");
```

## Configuration

| Environment variable | Default |
|---|---|
| `IPROGRESS_URL` | `http://127.0.0.1:43127` |
| `IPROGRESS_PORT` | `43127` |
| `IPROGRESS_TOKEN` | `<data dir>/token` |
| `IPROGRESS_DATA_DIR` | `%LOCALAPPDATA%\iProgress` / `$XDG_DATA_HOME/iprogress` |

`createClient({ baseUrl, token, dataDir, enabled, warn, fetchImpl })` creates an
isolated client, mainly for tests.

## Delivery semantics

- 256-entry bounded queue, FIFO per run.
- Network errors, 401, 429 and 5xx: up to 3 retries with backoff.
- Other 4xx are dropped with one warning per 30 seconds; 409 is silent.
- Queue overflow evicts intermediate progress/log events, never `run.started`
  or the terminal event.
- An unavailable service never throws into the caller. `flush(timeoutMs)` and
  `complete()` wait only briefly.

```powershell
npm install
npm test
npm run demo
```
