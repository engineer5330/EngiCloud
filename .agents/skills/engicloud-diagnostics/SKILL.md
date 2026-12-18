---
name: engicloud-diagnostics
description: Diagnose EngiCloud panel, Core, SSH worker or agent availability, stale metrics and release mismatches using public and host evidence. Use for incident triage and post-repair verification.
---

# EngiCloud incident checks

Identify the affected URL or node, time window and last known good state. Start with observations. Do not rotate credentials, reinstall or remove a node as a diagnostic step.

- Panel or API outage. Check HTTPS at the affected prefix, a deep link, the referenced JavaScript and the unauthenticated session response. The public prefix is `/projects/engicloud/` and Caddy strips it before Core sees `/api/v1`. A protected state request from a guest should return 401. Distinguish a local DNS or sandbox failure from a remote outage.
- Host symptoms. With access to the target, compare container health, active releases and recent timestamped errors for the affected services. Compare artifact revisions with [deployment](../../../docs/DEPLOYMENT.md). Check the SSH worker socket separately from connectivity to the requested node.
- Stale metrics. Compare the most recent Core sample and panel time with the agent service state, host clock and outbound HTTPS. Check a short journal window locally, redacting sensitive data. Distinguish a revoked key from a transport error. Inspect maintenance status before interpreting missing alerts.
- After an authorized fix repeat the failing check. For a node verify new samples with advancing timestamps. Report current health, historical evidence and unverified parts separately.
