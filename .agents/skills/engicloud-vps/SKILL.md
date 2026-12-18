---
name: engicloud-vps
description: Plan or verify EngiCloud VPS enrollment, SSH provisioning and UFW changes, including maintenance and access recovery. Use for a specific authorized node or a simulated provisioning test.
---

# EngiCloud VPS access

Read [VPS provisioning](../../../docs/VPS-PROVISIONING.md) before applying a plan. Distinguish enrollment only, SSH setup, firewall edits and simulation. For tests use the demo or the designated disposable environment.

- Confirm target identity, administrative scope and a separate recovery console. Verify the SHA-256 host fingerprint independently before login. Stop on an unexplained mismatch. Keep one-time credentials in the secure input flow and out of the chat, logs and profiles.
- After a reinstall, verify the new host key in the provider console before requesting a preview, which can update the stored fingerprint. The agent key is separate. For an existing node, stop on a missing or conflicting agent identity and preserve the original card and history.
- Inspect the current SSH port, administrator access, services, provider firewall, Docker exposure and IPv4/IPv6 rules. Preserve skips firewall edits, including requested new ports. Use Merge for compatible additions to existing rules. Replace removes existing user rules and allows SSH from any source at the UFW layer. Require the corresponding explicit approval for replacement, removals and access restrictions. Refresh stale previews before applying.
- Preserve the rollback timer and initial session through the second connection check. Confirm the same host key, login, privileges and effective firewall rules before disarming recovery. If verification fails, follow the recovery section of the guide and keep the snapshot.
- Verify job history, manual maintenance preference, fresh metrics and access after completion. Distinguish a later enrollment failure from a network rollback. Do not delete a node to retry registration, because deletion erases its history.
