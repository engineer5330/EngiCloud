CREATE TABLE service_units (
    server TEXT NOT NULL REFERENCES servers(id) ON DELETE CASCADE,
    unit TEXT NOT NULL, expect_enabled INTEGER NOT NULL, since INTEGER NOT NULL,
    PRIMARY KEY (server,unit)
) WITHOUT ROWID;

-- A run of consecutive, identical states ends at the last live observation.
-- A restart begins a new interval even if the state remains active.
CREATE TABLE service_history (
    server TEXT NOT NULL REFERENCES servers(id) ON DELETE CASCADE,
    unit TEXT NOT NULL, started INTEGER NOT NULL, ended INTEGER NOT NULL,
    state TEXT NOT NULL, excluded INTEGER NOT NULL, suppressed INTEGER NOT NULL,
    failure INTEGER NOT NULL, restarts INTEGER NOT NULL,
    PRIMARY KEY (server,unit,started)
) WITHOUT ROWID;
CREATE INDEX service_expiry ON service_history(ended);
CREATE INDEX service_restarts ON service_history(server,unit,started) WHERE restarts>0;
