<p align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="brand/masters/iprogress-horizontal-dark.svg">
    <img src="brand/masters/iprogress-horizontal.svg" alt="iProgress" width="320">
  </picture>
</p>

# iProgress Skill

This directory is the complete, self-contained iProgress Skill for Windows x64.

```text
iprogress/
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
  brand/masters/
    iprogress-horizontal.svg
    iprogress-horizontal-dark.svg
```

The Skill instructs coding agents to wrap batch programs with the bundled SDK,
report progress, and start the bundled service with `iprogress ensure`.
All paths are resolved relative to this directory; no separate installer is
required.

## Use

Install directly from GitHub with the `skills` CLI (Node.js 22.20+), no clone or build required:

```powershell
npx skills add Haaaatcher/iProgress --skill iprogress -a opencode -y
```

Use `-a claude-code` for Claude Code, or add `-g` for a global install. During development, install from this local directory instead:

```powershell
npx skills add . --skill iprogress -a opencode -y
```

Or copy this directory into an agent skills root:

```text
%USERPROFILE%\.config\opencode\skills\iprogress
```

For Claude Code:

```text
%USERPROFILE%\.claude\skills\iprogress
```

Reload the agent and ask it to write a batch program with progress.

## Manual CLI check

```powershell
$skill = (Resolve-Path .).Path
& "$skill\bin\win-x64\iprogress.exe" ensure
& "$skill\bin\win-x64\iprogress.exe" runs --json
```

The service and token use `%LOCALAPPDATA%\iProgress` by default. The viewer
starts automatically with an active run, supports dark/light theme switching
from the title bar, and stays open until you close it.
