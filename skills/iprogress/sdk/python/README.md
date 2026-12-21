<p align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="../../brand/masters/iprogress-horizontal-dark.svg">
    <img src="../../brand/masters/iprogress-horizontal.svg" alt="iProgress" width="320">
  </picture>
</p>

# iprogress-sdk

Python SDK for [iProgress](../../README.md), Python 3.11+, standard library only.

```python
from iprogress import with_run

with with_run("Index repository", total=10, unit="files") as run:
    for i in range(1, 11):
        run.progress(i, 10, "files", f"Indexed {i} files")
```

Explicit control:

```python
from iprogress import ProgressRun

run = ProgressRun.start("Build docs", total=3, unit="pages")
run.progress(1, 3, "pages")
run.log("Checking links")
run.complete("Build finished")
```

## Configuration

| Environment variable | Default |
|---|---|
| `IPROGRESS_URL` | `http://127.0.0.1:43127` |
| `IPROGRESS_PORT` | `43127` |
| `IPROGRESS_TOKEN` | `<data dir>/token` |
| `IPROGRESS_DATA_DIR` | `%LOCALAPPDATA%\iProgress` / `$XDG_DATA_HOME/iprogress` |

```python
from iprogress import ProgressClient

client = ProgressClient(base_url="http://127.0.0.1:43127", enabled=True)
run = client.start("Custom client", total=5)
```

## Delivery semantics

- Bounded 256-entry queue, FIFO per run, daemon sender thread.
- Network errors, 401, 429 and 5xx: up to 3 retries with backoff.
- Other 4xx are dropped with one warning per 30 seconds; 409 is silent.
- Queue overflow evicts intermediate progress/log events, never `run.started`
  or the terminal event.
- An unavailable service never raises into the caller. `complete()` and
  `fail()` wait only briefly for delivery.

```powershell
$env:PYTHONPATH = (Get-Location).Path
python -m unittest discover -s tests -v
python examples/demo.py
```
