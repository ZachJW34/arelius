CREATE TABLE identity (agent_id TEXT PRIMARY KEY NOT NULL);
CREATE TABLE devices (
    id TEXT PRIMARY KEY NOT NULL,
    settings TEXT NOT NULL CHECK (json_valid(settings))
);
CREATE TABLE environments (
    agent_id TEXT PRIMARY KEY NOT NULL,
    device_id TEXT NOT NULL REFERENCES devices(id) ON DELETE CASCADE,
    url TEXT NOT NULL,
    credential BLOB NOT NULL,
    environment TEXT NOT NULL,
    last_seen INTEGER
);
CREATE INDEX environments_by_device ON environments(device_id);
PRAGMA user_version=1;
