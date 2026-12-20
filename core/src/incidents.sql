-- Runs once inside the schema migration transaction. Keep event IDs and
-- acknowledgements intact, including the old aggregate disk incidents.
ALTER TABLE events ADD COLUMN resource TEXT NOT NULL DEFAULT '';
ALTER TABLE events ADD COLUMN peak REAL;
ALTER TABLE events ADD COLUMN threshold REAL;
UPDATE events SET peak=value WHERE value IS NOT NULL AND type<>'offline';
DROP INDEX IF EXISTS open_events;
CREATE UNIQUE INDEX open_events ON events(server,type,resource) WHERE ended IS NULL;
CREATE INDEX server_events ON events(server,started);

-- A pending alarm, escalation or recovery is not a public incident yet.
CREATE TABLE alert_timers (
    server TEXT NOT NULL REFERENCES servers(id) ON DELETE CASCADE,
    type TEXT NOT NULL, resource TEXT NOT NULL,
    warning INTEGER, critical INTEGER, recovery INTEGER, peak REAL,
    PRIMARY KEY(server,type,resource)
) WITHOUT ROWID;

-- Independent intervals may overlap. At read time maintenance takes
-- precedence over a loss of contact. Manual and setup are independent.
CREATE TABLE availability_intervals (
    server TEXT NOT NULL REFERENCES servers(id) ON DELETE CASCADE,
    kind TEXT NOT NULL CHECK(kind IN ('offline','manual','setup')),
    started INTEGER NOT NULL, ended INTEGER
);
CREATE UNIQUE INDEX open_intervals ON availability_intervals(server,kind) WHERE ended IS NULL;
CREATE INDEX interval_history ON availability_intervals(server,started);

-- Legacy Core stored the last report in offline, rather than the timeout.
UPDATE servers SET offline=updated+30000 WHERE offline=updated AND updated>0;

-- Use all surviving evidence from the pre-upgrade database, exactly once.
INSERT INTO availability_intervals
    SELECT server,'offline',started,ended FROM events
    WHERE type='offline' AND ended IS NOT NULL;
INSERT INTO availability_intervals
    SELECT id,'offline',offline,NULL FROM servers WHERE offline IS NOT NULL;
INSERT INTO availability_intervals
    SELECT s.id,'setup',max(s.since,j.started),CASE WHEN NOT j.active THEN j.updated END
    FROM setup_jobs j JOIN servers s ON s.id=coalesce(j.server,j.id);
INSERT INTO availability_intervals
    SELECT id,'manual',CAST(unixepoch('subsec')*1000 AS INTEGER),NULL
    FROM servers WHERE json_extract(config,'$.maintenance');

CREATE TRIGGER after_offline AFTER UPDATE OF offline ON servers
WHEN OLD.offline IS NULL AND NEW.offline IS NOT NULL
BEGIN
    INSERT INTO availability_intervals VALUES (NEW.id,'offline',NEW.offline,NULL);
    DELETE FROM alert_timers WHERE server=NEW.id;
END;
CREATE TRIGGER after_online AFTER UPDATE OF offline ON servers
WHEN OLD.offline IS NOT NULL AND NEW.offline IS NULL
BEGIN
    UPDATE availability_intervals SET ended=NEW.updated
    WHERE server=NEW.id AND kind='offline' AND ended IS NULL;
END;

-- A live report may arrive before the first sweep following a Core restart.
-- Only a live report changes servers.updated. Backfills never reach here.
CREATE TRIGGER missed_sweep AFTER UPDATE OF updated ON servers
WHEN OLD.offline IS NULL AND OLD.updated>0 AND NEW.updated>OLD.updated+30000
BEGIN
    INSERT INTO availability_intervals VALUES (NEW.id,'offline',OLD.updated+30000,NEW.updated);
END;

-- A missing sample breaks continuity even before the offline timeout.
CREATE TRIGGER alarm_gap AFTER UPDATE OF updated ON servers
WHEN NEW.updated>OLD.updated+8000
BEGIN
    DELETE FROM alert_timers WHERE server=NEW.id;
END;

CREATE TRIGGER manual_change AFTER UPDATE OF config ON servers
WHEN json_extract(NEW.config,'$.maintenance') IS NOT json_extract(OLD.config,'$.maintenance')
BEGIN
    UPDATE availability_intervals SET ended=CAST(unixepoch('subsec')*1000 AS INTEGER)
    WHERE server=NEW.id AND kind='manual' AND ended IS NULL;
    INSERT INTO availability_intervals
    SELECT NEW.id,'manual',CAST(unixepoch('subsec')*1000 AS INTEGER),NULL
    WHERE json_extract(NEW.config,'$.maintenance');
END;

-- Fresh setup uses the job ID as the server ID. The job may predate
-- enrollment and only receives its explicit server reference afterwards.
CREATE TRIGGER enrolled_maintenance AFTER INSERT ON servers
BEGIN
    INSERT INTO availability_intervals SELECT NEW.id,'manual',NEW.since,NULL
        WHERE json_extract(NEW.config,'$.maintenance');
    INSERT INTO availability_intervals SELECT NEW.id,'setup',NEW.since,NULL
        WHERE NEW.id IN (SELECT server FROM setup_maintenance);
    INSERT INTO availability_intervals SELECT NEW.id,'offline',NEW.offline,NULL
        WHERE NEW.offline IS NOT NULL;
END;
CREATE TRIGGER setup_start AFTER INSERT ON setup_jobs WHEN NEW.active
BEGIN
    INSERT INTO availability_intervals SELECT id,'setup',NEW.started,NULL
        FROM servers WHERE id=coalesce(NEW.server,NEW.id);
END;
CREATE TRIGGER setup_change AFTER UPDATE OF active ON setup_jobs WHEN NEW.active<>OLD.active
BEGIN
    UPDATE availability_intervals SET ended=NEW.updated
    WHERE server=coalesce(OLD.server,OLD.id) AND kind='setup' AND ended IS NULL;
    INSERT INTO availability_intervals SELECT id,'setup',NEW.updated,NULL
        FROM servers WHERE NEW.active AND id=coalesce(NEW.server,NEW.id);
END;

-- A duration under an old rule must not count towards a new threshold.
CREATE TRIGGER override_change AFTER UPDATE OF config ON servers
BEGIN
    DELETE FROM alert_timers WHERE server=NEW.id AND
        json_extract(NEW.config,'$.thresholds.' || type) IS NOT
        json_extract(OLD.config,'$.thresholds.' || type);
END;
CREATE TRIGGER global_threshold_change AFTER UPDATE OF settings ON owner
BEGIN
    DELETE FROM alert_timers WHERE
        json_extract(NEW.settings,'$.thresholds.' || type) IS NOT
        json_extract(OLD.settings,'$.thresholds.' || type)
        AND NOT EXISTS (SELECT 1 FROM servers WHERE id=alert_timers.server
            AND json_extract(config,'$.thresholds.' || type) IS NOT NULL);
END;
