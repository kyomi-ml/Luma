PRAGMA user_version=1;
CREATE TABLE IF NOT EXISTS profile_values(
    key TEXT PRIMARY KEY, value TEXT NOT NULL CHECK(json_valid(value))
);
CREATE TABLE IF NOT EXISTS file_locations(
    file_key TEXT PRIMARY KEY, path TEXT NOT NULL, source_id TEXT, owner_id TEXT
);
CREATE INDEX IF NOT EXISTS locations_by_path ON file_locations(path);
CREATE TABLE IF NOT EXISTS tracks(
    id INTEGER PRIMARY KEY, source_key TEXT NOT NULL, payload TEXT NOT NULL CHECK(json_valid(payload))
);
CREATE INDEX IF NOT EXISTS track_source ON tracks(source_key);
CREATE TABLE IF NOT EXISTS collections(
    name TEXT PRIMARY KEY, metadata TEXT NOT NULL CHECK(json_valid(metadata)), owner_id TEXT
);
CREATE TABLE IF NOT EXISTS entries(
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    collection TEXT NOT NULL REFERENCES collections(name) ON DELETE CASCADE,
    slot INTEGER NOT NULL CHECK(slot>=0),
    track INTEGER NOT NULL REFERENCES tracks(id),
    UNIQUE(collection,slot)
);
CREATE INDEX IF NOT EXISTS track_references ON entries(track);
CREATE TABLE IF NOT EXISTS playback(
    singleton INTEGER PRIMARY KEY CHECK(singleton=1),
    current_id INTEGER REFERENCES entries(id) ON DELETE SET NULL,
    resume TEXT CHECK(json_valid(resume))
);
CREATE TABLE IF NOT EXISTS migrations(
    version INTEGER PRIMARY KEY, completed_at TEXT NOT NULL DEFAULT CURRENT_TIMESTAMP
);
CREATE TABLE IF NOT EXISTS play_events(
    id TEXT PRIMARY KEY, owner_id TEXT, track_key TEXT NOT NULL, source TEXT NOT NULL, started_ms INTEGER NOT NULL
);
CREATE INDEX IF NOT EXISTS plays_by_time ON play_events(owner_id,started_ms);
CREATE TABLE IF NOT EXISTS listen_intervals(
    id TEXT PRIMARY KEY, event_id TEXT NOT NULL REFERENCES play_events(id) ON DELETE CASCADE,
    started_ms INTEGER NOT NULL, played_ms INTEGER NOT NULL CHECK(played_ms>=0)
);
CREATE INDEX IF NOT EXISTS intervals_by_event ON listen_intervals(event_id);
