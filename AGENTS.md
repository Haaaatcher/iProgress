# Project direction

- Build multilingual progress-reporting SDKs, a local progress service, a read-only CLI, an Agent Skill, and a standalone UI process as the MVP's primary display. Do not add an MCP server.
- The standalone viewer remains active unless a host plugin registers a valid UI lease; the optional OpenCode host plugin lives under `plugins/opencode/` and supports both OpenCode V2 and V1 TUI loaders. DeepSeek Harness remains a future integration; neither is an MVP dependency.
- `AGENTS.md` is AI-facing project guidance. Human-facing design documents belong under `docs/`; see `docs/MVP-TECHNICAL-DESIGN.md` for the reviewed MVP direction.
- The MVP is implemented: Rust workspace under `crates/` (`iprogress-core`, `iprogressd`, `iprogress-cli` with binary `iprogress`, `iprogress-viewer`), TypeScript SDK under `sdk/typescript/`, Python SDK under `sdk/python/`, Skill under `skills/iprogress/`, optional OpenCode plugin under `plugins/opencode/`, and shared contract fixtures under `contracts/v1/`.
- The Skill is the coding-time integration: when a generated program processes a batch, it must use the SDK wrappers (`withRun` / `with_run`), report progress, and ensure the service with `iprogress ensure`. The CLI is only for starting the service and read-only verification; the Skill must not read tokens, call HTTP directly, or use MCP.
- The deliverable is the complete Skill directory `skills/iprogress/` (SKILL.md, Windows x64 binaries, bundled TypeScript/Python SDKs, manifest). Do not add an installer; use `./scripts/package-skill.ps1` only to refresh that directory. Use `./scripts/acceptance.ps1` for the full automated check and `-IncludeViewer` for the on-screen viewer/UI-lease check. Do not invent alternative commands.
- After modifying `skills/iprogress/` (including `SKILL.md`, README, manifest, binaries, bundled SDKs, or contracts) or any source that feeds it, immediately reinstall the Skill into OpenCode from the repo root with `npx skills add .\skills\iprogress --skill iprogress -a opencode -y`. If the change affects bundled binaries or SDK content, refresh `skills/iprogress/` with `./scripts/package-skill.ps1` first, then run the same `npx skills add` command. Do not leave the OpenCode-installed copy stale.
- The wire contract is versioned in `contracts/v1/`. Changes to event fields or semantics must update the schema, fixtures, Rust core, and both SDKs together.
- When network operations such as `git push` fail or time out, retry through the local proxy before giving up: set `$env:HTTP_PROXY="http://127.0.0.1:7897"` and `$env:HTTPS_PROXY="http://127.0.0.1:7897"` in PowerShell, then retry the command.

# Development workflow

- Work goes through short-lived branches, never directly on `main`. Before editing, create `<type>/<short-name>` from up-to-date `main` (`feat/`, `fix/`, `docs/`, `chore/`, `refactor/`). Keep each branch scoped to one change and merge it back within a day or two.
- Parallel sessions or agents must use their own `git worktree` under `.worktrees/<name>` (already gitignored) instead of sharing a checkout or switching branches in another active session.
- Keep commits small and prefixed with the Conventional Commit type (`feat:`, `fix:`, `docs:`, `chore:`, `refactor:`). `main` must stay releasable at every commit.
- Before merging, run the relevant checks. Run `./scripts/acceptance.ps1` for the full automated check, and add `-IncludeViewer` when viewer behavior changes. CI runs the same `acceptance` workflow on pull requests, and that check must be green before merge.
- Open a pull request to `main` (`gh pr create --fill`), review your own diff, squash merge, and delete the branch afterward.
- Because `skills/iprogress/` holds generated binaries and bundled SDK copies, avoid parallel branches that both regenerate it. Rebase onto latest `main` before merging, regenerate with `./scripts/package-skill.ps1` if its sources changed, and reinstall the Skill as required above.
- `main` is protected: no direct pushes, no force pushes, and no deletion. Releases are marked with annotated tags `vX.Y.Z` on `main`.
