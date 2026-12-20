-- No request bodies or chat history. Forget callback targets on revoke and
-- incident expiry. Only the original alert is edited on state changes.
CREATE TABLE IF NOT EXISTS telegram_messages (
    recipient TEXT NOT NULL REFERENCES recipients(id) ON DELETE CASCADE,
    event INTEGER NOT NULL REFERENCES events(id) ON DELETE CASCADE,
    message INTEGER NOT NULL, original INTEGER NOT NULL,
    acknowledged INTEGER NOT NULL DEFAULT 0,
    PRIMARY KEY (recipient,message)
) WITHOUT ROWID;
CREATE UNIQUE INDEX IF NOT EXISTS telegram_original ON telegram_messages(recipient,event) WHERE original;
CREATE INDEX IF NOT EXISTS telegram_event ON telegram_messages(event);
