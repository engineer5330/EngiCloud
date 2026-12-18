# EngiCloud deployment

- Use [the release procedure](../docs/DEPLOYMENT.md) and [deployment skill](../.agents/skills/engicloud-deploy/SKILL.md). Verify the source SHA in each artifact. The `site` branch carries generated output and its branch tip is a different commit from the source revision.
- Keep publication separate from activation. Preserve archive validation, atomic switches and automatic rollback. A failed health check must leave the previous release usable.
- Wait for active SSH jobs to finish before replacing Core and the worker. Keep their socket private. Preserve the data directory and confirm a recovery path before changing persistent state.
- Cover deploy scripts with offline tests, including rejected input and recovery. Never use a public deployment as a test fixture.
