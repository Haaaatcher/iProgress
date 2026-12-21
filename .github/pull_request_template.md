## Summary

<!-- What changed and why? Link related issues. -->

## Checks

- [ ] `./scripts/acceptance.ps1` passed (add `-IncludeViewer` if viewer behavior changed)
- [ ] If `skills/iprogress/` sources changed: refreshed with `./scripts/package-skill.ps1` and reinstalled with `npx skills add .\skills\iprogress --skill iprogress -a opencode -y`
- [ ] If contract fields/semantics changed: updated schema, fixtures, Rust core, and both SDKs
