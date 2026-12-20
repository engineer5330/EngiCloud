-- Schema 40. Old incidents have no trustworthy acknowledgement time.
ALTER TABLE events ADD COLUMN source TEXT NOT NULL DEFAULT 'server';
ALTER TABLE events ADD COLUMN monitor TEXT;
ALTER TABLE events ADD COLUMN label TEXT;
ALTER TABLE events ADD COLUMN acknowledged_at INTEGER;
ALTER TABLE events ADD COLUMN recovered_value REAL;
CREATE UNIQUE INDEX open_monitor ON events(monitor,type,resource) WHERE monitor IS NOT NULL AND ended IS NULL;
CREATE UNIQUE INDEX open_platform ON events(source,type,resource) WHERE server IS NULL AND monitor IS NULL AND ended IS NULL;
CREATE INDEX monitor_events ON events(monitor,started);
CREATE TABLE instance_key(fingerprint TEXT PRIMARY KEY);
CREATE TABLE timeline(
  event INTEGER NOT NULL REFERENCES events ON DELETE CASCADE,
  time INTEGER NOT NULL, kind TEXT NOT NULL, detail TEXT NOT NULL DEFAULT ''
);
CREATE INDEX event_timeline ON timeline(event,time);
INSERT INTO timeline(event,time,kind) SELECT id,started,'opened' FROM events;
INSERT INTO timeline(event,time,kind) SELECT id,ended,'resolved' FROM events WHERE ended IS NOT NULL AND ended>started;

-- The inbox doubles as an atomic outbox. Never replay pre-upgrade openings.
CREATE TABLE notices(
  id INTEGER PRIMARY KEY AUTOINCREMENT, event INTEGER NOT NULL REFERENCES events ON DELETE CASCADE,
  time INTEGER NOT NULL, phase TEXT NOT NULL, severity TEXT NOT NULL,
  read INTEGER NOT NULL DEFAULT 0, routed INTEGER NOT NULL DEFAULT 0,
  UNIQUE(event,phase)
);
CREATE INDEX unrouted ON notices(id) WHERE routed=0;
CREATE TRIGGER incident_start AFTER INSERT ON events BEGIN
  INSERT INTO timeline(event,time,kind) VALUES(NEW.id,NEW.started,'opened');
  INSERT INTO notices(event,time,phase,severity)
    SELECT NEW.id,CAST(unixepoch('subsec')*1000 AS INTEGER),'opened',NEW.severity WHERE NEW.type<>'online';
END;
CREATE TRIGGER incident_escalation AFTER UPDATE OF severity ON events WHEN NEW.severity='critical' AND OLD.severity<>'critical' BEGIN
  INSERT INTO timeline(event,time,kind) VALUES(NEW.id,CAST(unixepoch('subsec')*1000 AS INTEGER),'escalated');
  INSERT OR IGNORE INTO notices(event,time,phase,severity) VALUES(NEW.id,CAST(unixepoch('subsec')*1000 AS INTEGER),'escalated',NEW.severity);
END;
CREATE TRIGGER incident_ack AFTER UPDATE OF acknowledged ON events WHEN NEW.acknowledged AND NOT OLD.acknowledged BEGIN
  UPDATE events SET acknowledged_at=CAST(unixepoch('subsec')*1000 AS INTEGER) WHERE id=NEW.id;
  INSERT INTO timeline(event,time,kind) VALUES(NEW.id,CAST(unixepoch('subsec')*1000 AS INTEGER),'acknowledged');
END;
CREATE TRIGGER incident_end AFTER UPDATE OF ended ON events WHEN OLD.ended IS NULL AND NEW.ended IS NOT NULL BEGIN
  INSERT INTO timeline(event,time,kind) VALUES(NEW.id,NEW.ended,'resolved');
  INSERT INTO notices(event,time,phase,severity) VALUES(NEW.id,CAST(unixepoch('subsec')*1000 AS INTEGER),'resolved',NEW.severity);
END;

CREATE TABLE windows(id TEXT PRIMARY KEY, config TEXT NOT NULL);
CREATE TABLE planned(
  window TEXT NOT NULL, scope TEXT NOT NULL, target TEXT NOT NULL, unit TEXT NOT NULL,
  start INTEGER NOT NULL, end INTEGER, suppress INTEGER NOT NULL, exclude INTEGER NOT NULL
);
CREATE UNIQUE INDEX current_window ON planned(window,scope,target,unit) WHERE end IS NULL;
CREATE INDEX current_target ON planned(scope,target) WHERE end IS NULL;
CREATE INDEX planned_history ON planned(target,start);

CREATE TABLE channels(id TEXT PRIMARY KEY, config TEXT NOT NULL, sealed BLOB NOT NULL,
  bot TEXT, last_success INTEGER, error TEXT, errors INTEGER NOT NULL DEFAULT 0,
  cooldown INTEGER NOT NULL DEFAULT 0, revision INTEGER NOT NULL DEFAULT 1, offset INTEGER NOT NULL DEFAULT 0);
CREATE TABLE recipients(id TEXT PRIMARY KEY, channel TEXT NOT NULL REFERENCES channels ON DELETE CASCADE,
  chat INTEGER NOT NULL, actor INTEGER NOT NULL, name TEXT NOT NULL, approved INTEGER NOT NULL DEFAULT 0,
  locale TEXT NOT NULL, events TEXT NOT NULL DEFAULT '[]', severities TEXT NOT NULL DEFAULT '[]',
  muted_until INTEGER NOT NULL DEFAULT 0, expires INTEGER NOT NULL,
  UNIQUE(channel,chat));
CREATE TABLE pair_codes(digest TEXT PRIMARY KEY, channel TEXT UNIQUE REFERENCES channels ON DELETE CASCADE, expires INTEGER NOT NULL);
CREATE TABLE notification_rules(id TEXT PRIMARY KEY, config TEXT NOT NULL);
CREATE TABLE quiet(id INTEGER PRIMARY KEY CHECK(id=1),config TEXT NOT NULL);
CREATE TABLE reports(period TEXT PRIMARY KEY,config TEXT NOT NULL,last TEXT);
CREATE TABLE deliveries(
  id TEXT PRIMARY KEY, dedup TEXT NOT NULL UNIQUE,
  event INTEGER REFERENCES events ON DELETE CASCADE, phase TEXT NOT NULL, channel TEXT NOT NULL,
  revision INTEGER NOT NULL, recipient TEXT NOT NULL, time INTEGER NOT NULL, due INTEGER NOT NULL, eligible INTEGER,
  status TEXT NOT NULL, attempts INTEGER NOT NULL DEFAULT 0, error TEXT, payload TEXT NOT NULL,
  finished INTEGER, grouped TEXT, summarized INTEGER NOT NULL DEFAULT 0
);
CREATE INDEX delivery_due ON deliveries(status,due);
CREATE INDEX delivery_history ON deliveries(time DESC);
CREATE INDEX delivery_incident ON deliveries(event);
CREATE INDEX delivery_channel ON deliveries(channel,time);
CREATE INDEX delivery_busy ON deliveries(channel) WHERE status='sending';
CREATE INDEX delivery_cooldown ON deliveries(channel,finished) WHERE status IN ('delivered','failed');
CREATE INDEX delivery_group ON deliveries(grouped) WHERE grouped IS NOT NULL;
CREATE TRIGGER cancel_repeats AFTER UPDATE OF acknowledged,ended ON events WHEN NEW.acknowledged OR NEW.ended IS NOT NULL BEGIN
  UPDATE deliveries SET status='cancelled',finished=CAST(unixepoch('subsec')*1000 AS INTEGER)
    WHERE event=NEW.id AND phase='reminder' AND status IN ('pending','retrying');
END;
CREATE TRIGGER setup_error AFTER UPDATE OF active ON setup_jobs
WHEN OLD.active AND NOT NEW.active AND json_extract(NEW.report,'$.status')='failed' BEGIN
  INSERT INTO events(source,type,resource,label,severity,started,ended)
    VALUES('core','setup',NEW.id,NEW.name,'critical',NEW.updated,NEW.updated);
END;
