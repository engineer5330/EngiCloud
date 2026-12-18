---
name: engicloud-ui-testing
description: Verify EngiCloud UI changes with mock Playwright, disposable local Core and deployment smoke tests. Use for dashboard, responsive, enrollment, authentication and API integration regressions.
---

# EngiCloud UI verification

Use the repository root and the locked dependencies. Install Playwright Chromium with `pnpm --dir web exec playwright install chromium` if needed, or prefix browser commands with `PW_CHANNEL=chrome` for installed Chrome.

- Demo. Unset `ENGICLOUD_URL` and `ENGICLOUD_TEST_DATA`. Run `pnpm test:e2e` with port 5173 free or a known mock server. Review relevant screenshots in `web/test-results`, especially 1440, 768 and 360 px. Check both languages, keyboard focus, overflow, privacy and relevant appearance modes. Inspect errors and warnings. Keep screenshots local.
- Live adapter or API. Run `pnpm test:core` separately. It needs Rust, Python and free loopback ports 18081 and 15173. Confirm the Core case ran and passed, including activation, enrollment replay rejection, detail reload and password change. A passing mock suite alone leaves these untested.
- Deployment. Use the public smoke command in [the deployment guide](../../../docs/DEPLOYMENT.md) only for the intended deployed URL. It checks the login redirect, deep link and protected API response without credentials.

Report the tested modes and widths, skipped coverage and exact failing scenario. A later Playwright run can replace its output directory, so review evidence before rerunning.
