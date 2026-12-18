# EngiCloud panel

- Keep workflows in `src/features`, reusable controls, charts and layout in the corresponding `src/components` folders. Use existing controls, CSS variables, Geist and Lucide. Route visible text through both typed English and Russian catalogs.
- Define service contracts in `src/services/api`. Select the adapter at the composition boundary. UI uses hooks or actions, with no direct mock imports. Keep server state in TanStack Query, preferences behind SettingsService and shared UI state in Zustand.
- Reuse the single metrics subscription and release timers and observers. Bound chart series, compute totals and filters outside JSX, reconcile graphs with history and freeze offline readings.
- Use disposable mock credentials, documentation IP ranges and clearly labeled inert install examples. Never persist mock passwords, tokens, webhook secrets or enrollment commands.
- Keep strict TypeScript without silent suppressions or unnecessary dependencies. Run `pnpm format:check`, `pnpm lint`, `pnpm test` and `pnpm build` from the root. Build includes type checking. Use `pnpm typecheck` for a standalone check. Format only the files being edited.
- UI changes require `pnpm test:e2e` and visual review at desktop, tablet and 360 px. Check both languages, dark/light/system, compact, keyboard, reduced motion and privacy for affected states. Investigate new console warnings. Follow [UI testing](../.agents/skills/engicloud-ui-testing/SKILL.md) for live flows and screenshots.
