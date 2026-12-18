---
name: engicloud-deploy
description: Prepare, verify or activate an EngiCloud UI or runtime release and diagnose rollback. Use for release work on the site host or for inspecting release artifacts.
---

# EngiCloud releases

Work from the repo root. Read [deployment](../../../docs/DEPLOYMENT.md) for the affected component. Identify the target environment and requested source SHA. Load operator settings outside Git. Validate the trusted release remote. A build or readiness check ends before activation unless deployment was requested.

1. Confirm the relevant Actions jobs succeeded for that SHA. For the panel, fetch the generated branch with `git fetch --no-tags origin refs/heads/site` and compare `git show FETCH_HEAD:revision.txt` with the source SHA. For runtime compare the extracted `revision.txt` and checkout HEAD to the requested SHA. Check that the release files in `deploy/` have no staged or unstaged changes and that the SHA-256 digests of both agent binaries match their architecture entries in `downloads/install.sh`. Stop on a mismatch.
2. Before a runtime switch check active SSH jobs and confirm data recovery, including a current SQLite backup for migrations. Keep existing accounts, node IDs, history and the private directory. For a linked rollout, install the compatible runtime first with `pnpm deploy:runtime <artifact-directory>`. The installer in the archive is a template. Verify the configured installer domain after activation. Verify Core session status, installer and SSH worker readiness before the panel.
3. For authorized UI activation use `pnpm deploy:site --expect-revision <source-sha>`. Check the printed revision. Run the public Playwright smoke test from the deployment guide. Check the host release links and fresh metrics when monitoring was affected.
4. On failure verify which revision is actually live before further action. Automatic recovery may already have restored the previous release. `pnpm rollback:site` swaps the two UI releases. Use it only for an intended rollback. Runtime rollback leaves database writes and installed agents unchanged.

Report expected and active revisions, observed checks and any outstanding recovery work. Redact secrets and exclude artifact contents from reports.
