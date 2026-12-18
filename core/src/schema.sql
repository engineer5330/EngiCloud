CREATE TABLE IF NOT EXISTS owner (
    id INTEGER PRIMARY KEY CHECK(id=1),
    email TEXT NOT NULL, password TEXT NOT NULL, settings TEXT NOT NULL DEFAULT '{}'
);
CREATE TABLE IF NOT EXISTS sessions (digest TEXT PRIMARY KEY, expires INTEGER NOT NULL);
CREATE TABLE IF NOT EXISTS invitations (
    digest TEXT PRIMARY KEY, id TEXT UNIQUE NOT NULL, config TEXT NOT NULL, expires INTEGER NOT NULL
);
CREATE TABLE IF NOT EXISTS servers (
    id TEXT PRIMARY KEY, name TEXT NOT NULL COLLATE NOCASE UNIQUE, digest TEXT UNIQUE NOT NULL,
    config TEXT NOT NULL, report TEXT NOT NULL, since INTEGER NOT NULL, updated INTEGER NOT NULL,
    offline INTEGER, previous_cpu REAL NOT NULL
);
CREATE TABLE IF NOT EXISTS samples (
    server TEXT REFERENCES servers(id) ON DELETE CASCADE, time INTEGER NOT NULL,
    cpu REAL, memory REAL, disk REAL, rx REAL, tx REAL, read REAL, write REAL, load REAL, swap REAL,
    PRIMARY KEY(server,time)
) WITHOUT ROWID;
CREATE TABLE IF NOT EXISTS traffic (
    server TEXT REFERENCES servers(id) ON DELETE CASCADE, time INTEGER NOT NULL, rx REAL, tx REAL,
    PRIMARY KEY(server,time)
) WITHOUT ROWID;
CREATE TABLE IF NOT EXISTS events (
    id INTEGER PRIMARY KEY, server TEXT REFERENCES servers(id) ON DELETE CASCADE,
    type TEXT NOT NULL, severity TEXT NOT NULL, started INTEGER NOT NULL, ended INTEGER,
    value REAL, acknowledged INTEGER NOT NULL DEFAULT 0
);
CREATE UNIQUE INDEX IF NOT EXISTS open_events ON events(server,type) WHERE ended IS NULL;
CREATE INDEX IF NOT EXISTS recent_events ON events(started);

CREATE TABLE IF NOT EXISTS ssh_hosts (
    address TEXT PRIMARY KEY, fingerprint TEXT NOT NULL
);
CREATE TABLE IF NOT EXISTS setup_jobs (
    id TEXT PRIMARY KEY, address TEXT NOT NULL, name TEXT NOT NULL COLLATE NOCASE,
    server TEXT, active INTEGER NOT NULL, started INTEGER NOT NULL, updated INTEGER NOT NULL,
    report TEXT NOT NULL
);
CREATE UNIQUE INDEX IF NOT EXISTS busy_address ON setup_jobs(address) WHERE active=1;
CREATE UNIQUE INDEX IF NOT EXISTS busy_name ON setup_jobs(name) WHERE active=1;
CREATE UNIQUE INDEX IF NOT EXISTS busy_server ON setup_jobs(server) WHERE active=1;
CREATE UNIQUE INDEX IF NOT EXISTS busy_host ON setup_jobs(json_extract(report,'$.plan.fingerprint')) WHERE active=1;
CREATE INDEX IF NOT EXISTS setup_recent ON setup_jobs(started);

-- A new agent enrolls with the job ID before the worker returns its server ID.
CREATE VIEW IF NOT EXISTS setup_maintenance AS
    SELECT COALESCE(server,id) AS server FROM setup_jobs WHERE active=1;
