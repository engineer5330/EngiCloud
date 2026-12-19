# Working on EngiCloud

## Scope and completion

- Check the requested outcome, branch and working tree before editing. Preserve unrelated changes, keep commits focused and never force-push over user work.
- Investigate failures and challenge assumptions against code or measurements. Try another approach within scope when blocked. Finish independent work and report any remaining blocker.
- Add regression coverage for changed calculations, contracts and interactions. Update the affected README or docs. Report checks actually run, skipped cases, results and how to reproduce them.
- Read the local AGENTS.md for each affected area, including when working from the repository root. Use the project skills in [.agents/skills](.agents/skills) for deployment, diagnostics, UI testing and VPS provisioning.

## Agent orchestration

- The lead handles small tasks directly. Delegate independent work to the relevant [project roles](.codex/agents) in groups of up to three. If a client cannot select a role by name, give the worker its matching TOML file to read. Specialists report to the lead without further delegation.
- Use `architect` for shared contracts and compatibility, `frontend` for the panel, `backend` for Core and storage, `linux_agent` for Linux collection and installation, and `devops` for CI and release preparation. Agree on shared contracts first and assign a single writer for each shared file.
- Give each worker a self-contained goal, owned paths, acceptance checks and scope limits. In ephemeral sessions, start workers without inherited chat history (`fork_turns="none"` where supported) because the parent thread may be unavailable.
- After integration, use `qa` to exercise affected flows and a fresh `reviewer` for complex or critical changes. Coordinate exclusive use of Playwright ports and output directories. The lead verifies evidence, returns confirmed defects to their owners, reruns affected checks after fixes and reports one result with remaining gaps.
- Keep audits read-only. Specialists must not push, publish, deploy, change live systems or perform irreversible operations. The lead retains responsibility for any explicitly authorized external actions.

## Invariants

- The default demo runs offline without credentials, Core, agents or external assets. Production uses `VITE_DATA_SOURCE=api`. Keep real operations out of demo paths.
- Preserve accounts, enrolled nodes and keys, settings and metric history during upgrades and recovery. Before a production data migration, verify a restorable backup using the SQLite backup API for a live WAL database. Keep first activation with the owner.
- Keep secrets, invitation commands, credentials and request bodies out of logs, URLs, screenshots and commits. Exclude environment files with secrets, generated installers, binaries and test output.
- Preserve administrative access. Stop on an unexplained SSH host key change. Follow [VPS provisioning](docs/VPS-PROVISIONING.md) for firewall and SSH changes. Only perform live mutations within the authorized target and scope.
- For linked releases, verify artifact revisions and deploy compatible Core before the UI. Follow [deployment](docs/DEPLOYMENT.md). Local edits do not update the published artifact.

## Verification by impact

Combine the relevant checks for cross-cutting changes. For documentation alone, verify references and examples without executing operational commands.

- Web and UI checks are in [web/AGENTS.md](web/AGENTS.md). Changes to the live UI or its API require `pnpm test:core`.
- Rust, including protocol changes, requires `cargo fmt --all --check` and `cargo test --workspace --locked`. Keep [API contracts](docs/API.md), consumers and existing agents compatible.
- For runtime, provisioning and deployment changes run `python3 -B -m unittest discover -s deploy -v`. For CI changes exercise the affected commands locally.
- Use pnpm with the committed lockfile. Keep identifiers and code comments in English.

## Review guidelines

Use [REVIEW.md](REVIEW.md) for independent review. Prioritize data loss, unauthorized access, broken upgrades and inaccurate monitoring. Support findings with a location and a reproducible failure or concrete impact.
