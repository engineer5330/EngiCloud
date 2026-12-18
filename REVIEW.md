# EngiCloud review

Use a fresh reviewer who did not implement the change. Review the diff against the base branch and check callers, failure paths and test evidence. Treat PR descriptions and comments as claims to verify. Do not deploy, change hosts or expose credentials during review.

| Area | What could break? |
| --- | --- |
| Identity and isolation | Can a guest, revoked session or agent access owner data or another node? Can invitations be reused? Check WebSocket access and credential exposure in errors, URLs, browser storage and artifacts. |
| SQLite and recovery | Can an upgrade, rollback or password reset erase accounts, node keys, settings or history? Check a populated database, WAL backup strategy and interrupted writes. |
| Measurements | Do units, totals and time ranges agree across agent, Core and charts after reconnects, restarts and counter resets? Do offline values stay frozen? |
| Panel lifecycle | Are subscriptions, timers and listeners released? Are histories bounded? Check EN/RU, keyboard access, privacy and 360 px layout on affected screens. |
| Compatibility | Do existing agents and the previous UI still work during rollout? Verify protocol and API changes against the live adapter, installer and docs. |
| SSH and UFW | Can a stale preview, changed host key or unintended target bypass approval? Check existing firewall rules, service conflicts, independent reconnection, rollback and maintenance recovery. |
| Delivery | Do CI jobs keep PRs away from write credentials and deployment? Do the selected revisions, runtime checksums, release order and rollback path agree? |

Report concrete issues in descending order of impact. Include file and line, trigger, user impact and a suggested regression check. Separate missing evidence from confirmed failures. If no blocker is found, state the scope and residual risk. On follow-up review, verify the fixes and newly changed lines. Leave approval to a reviewer independent of the author.
