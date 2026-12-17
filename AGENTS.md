# Working on EngiCloud

## Scope

- Check the current branch, working tree and user request before editing. Preserve unrelated local changes. Use focused commits and never force-push over user work.
- v0.1 Monitor is a browser-only demonstration. Keep the default app usable without credentials, a network connection to any agent, Core, or third-party assets.
- Keep mock credentials disposable. Do not store passwords, tokens, webhook secrets or enrollment commands. Use only documentation ranges for sample public IPs. Installation examples must be inert and clearly labeled.
- Do not add real backend or agent processes as a side effect of UI work. Update the proposal in docs/API.md when a contract changes.

## v0.2 production mode

- Keep the offline demo as the local default. Production uses VITE_DATA_SOURCE=api and the authenticated adapter in web/src/services/api.
- Rust sources live in core/, agent/ and protocol/. Run cargo fmt --all --check, cargo test --workspace --locked and the deployment unit tests. Use the disposable local Core test in docs/DEPLOYMENT.md for live UI changes.
- Never commit secrets, generated installers or runtime artifacts. Keep enrollment tokens out of logs and URLs. Treat first-run activation as an owner action.

## Structure

- Work in web/src. Use features for workflows, components/ui for shared controls, components/charts for graphs and components/layout for navigation.
- Keep typed interfaces in services/api. Instantiate adapters at the composition boundary. Components use these services through hooks or actions. Never import mock data into UI files.
- Keep server state in TanStack Query and persistent preferences behind SettingsService. Use Zustand for shared UI state. Reuse the single metrics subscription. Unsubscribe observers and timers on cleanup.
- Compute totals and filters outside JSX. Bound series sizes. Keep historical totals and chart values consistent. Freeze readings for offline nodes.

## Style and verification

- Use pnpm, the checked-in lockfile, TypeScript strict, English identifiers and English comments. Avoid any, silent type suppressions and unnecessary dependencies.
- Put all interface text through the typed English/Russian catalog. Use CSS variables, Geist, Lucide and existing controls. Check dark, light, system, compact, keyboard, reduced motion and privacy modes.
- Run pnpm format, pnpm typecheck, pnpm lint, pnpm test and pnpm build. For UI changes run pnpm test:e2e and review screenshots at desktop, tablet and mobile widths, including 360 px.
- Add regression tests for calculation or interaction changes. Avoid new browser warnings. Never commit node_modules, builds, test artifacts or local environment files.
- Update README.md and docs/ for user-facing or architectural changes. Report actual checks, known limits and commands to reproduce the result.
