# EngiCloud Linux agent

- Preserve outbound HTTPS, least-privilege systemd execution and protected key loading. Registration exchanges a single-use invitation for a node key. Keep secrets out of process output and example commands.
- Preserve existing service credentials on reinstall. Keep the installer checksum checks and both x86_64 and aarch64 releases in sync with the runtime build.
- Match [the API](../docs/API.md) for units, cumulative byte counters and sampling. Cover restarts, counter resets and missing devices when changing collectors. Keep transient retry behavior distinct from revoked credentials.
- Verify compatibility with Core and previously installed agents. Runtime publication only updates downloads. Test install changes on a disposable target without replacing an active service.
