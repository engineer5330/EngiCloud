CREATE TABLE IF NOT EXISTS monitors (
    id TEXT PRIMARY KEY, config TEXT NOT NULL, revision INTEGER NOT NULL DEFAULT 1,
    secret_hash TEXT, status TEXT NOT NULL DEFAULT 'unknown', due INTEGER, requested INTEGER,
    last_check INTEGER, last_success INTEGER, failures INTEGER NOT NULL DEFAULT 0,
    successes INTEGER NOT NULL DEFAULT 0, slow_count INTEGER NOT NULL DEFAULT 0,
    fast_count INTEGER NOT NULL DEFAULT 0, error TEXT, response INTEGER, code INTEGER,
    cert TEXT, records TEXT, active INTEGER NOT NULL DEFAULT 0,
    suppress INTEGER NOT NULL DEFAULT 0, excluded INTEGER NOT NULL DEFAULT 0
);
CREATE INDEX IF NOT EXISTS due_monitors ON monitors(due) WHERE due IS NOT NULL;
CREATE TABLE IF NOT EXISTS monitor_checks (
    monitor TEXT NOT NULL REFERENCES monitors(id) ON DELETE CASCADE, time INTEGER NOT NULL,
    status TEXT NOT NULL, response INTEGER, code INTEGER, error TEXT, records TEXT, changed INTEGER NOT NULL,
    PRIMARY KEY(monitor,time)
) WITHOUT ROWID;
CREATE INDEX IF NOT EXISTS monitor_check_age ON monitor_checks(time);

-- Bounded sample tuples for nearest-rank percentiles. No DNS data or other payloads.
CREATE TABLE IF NOT EXISTS monitor_hours (
    monitor TEXT NOT NULL REFERENCES monitors(id) ON DELETE CASCADE, time INTEGER NOT NULL,
    count INTEGER NOT NULL, failures INTEGER NOT NULL, minimum INTEGER, maximum INTEGER,
    total INTEGER, points TEXT, PRIMARY KEY(monitor,time)
) WITHOUT ROWID;
CREATE INDEX IF NOT EXISTS monitor_hour_age ON monitor_hours(time);
-- Finite half-open intervals. Gaps and paused monitors contribute no observation.
CREATE TABLE IF NOT EXISTS monitor_spans (
    monitor TEXT NOT NULL REFERENCES monitors(id) ON DELETE CASCADE,
    start INTEGER NOT NULL, end INTEGER NOT NULL, state TEXT NOT NULL,
    maintenance INTEGER NOT NULL, excluded INTEGER NOT NULL,
    PRIMARY KEY(monitor,start)
) WITHOUT ROWID;
CREATE INDEX IF NOT EXISTS monitor_span_age ON monitor_spans(end);
CREATE TRIGGER IF NOT EXISTS monitor_unlink AFTER DELETE ON servers BEGIN
    UPDATE monitors SET config=json_remove(config,'$.serverId')
    WHERE json_extract(config,'$.serverId')=OLD.id;
END;
