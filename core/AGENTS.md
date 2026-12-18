# EngiCloud Core

- Protect owner routes and WebSocket access. Keep agent credentials scoped to their node, one-time invitations single-use and session invalidation covered by tests. Avoid exposing sensitive values in errors or diagnostics.
- Test schema upgrades on a disposable populated database. Check existing identifiers, credentials, history and settings survive. A binary rollback does not reverse database writes.
- Keep report validation, units, retention and counter resets consistent with [the protocol](../docs/API.md). Check older agents and the panel on contract changes.
- Preserve SSH worker isolation, address restrictions, independent host key verification and the link between the authenticated session, preview and approved operation. Verify state again before writing. Keep the rollback timer armed until a second connection confirms access and effective rules.
- Exercise failures, cancellation, recovery and maintenance state as relevant. The ignored disposable Ubuntu test changes real packages and firewall rules. Use it only on an explicitly designated disposable guest.
