# Project direction

- Build multilingual progress-reporting SDKs, a local progress service, an MCP stdio adapter, and a standalone UI process as the MVP's primary display.
- The standalone viewer remains active unless a future host plugin registers a valid UI lease; Claude Code Desktop, OpenCode, and DeepSeek Harness adapters are future integrations, not MVP dependencies.
- `AGENTS.md` is AI-facing project guidance. Human-facing design documents belong under `docs/`; see `docs/MVP-TECHNICAL-DESIGN.md` for the reviewed MVP direction.
- The repository currently has no source code, manifests, or verification scripts. Follow `docs/MVP-TECHNICAL-DESIGN.md` for the chosen stack; do not invent developer commands until the corresponding scripts/configs exist.
