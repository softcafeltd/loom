PRAGMA application_id = 0x4C4F4F4D;

CREATE TABLE collections (
    id TEXT PRIMARY KEY,
    name TEXT NOT NULL,
    created_at INTEGER NOT NULL,
    variables_json TEXT NOT NULL DEFAULT '[]',
    passthrough_json TEXT NOT NULL DEFAULT '{}',
    auth_json TEXT NOT NULL DEFAULT '',
    baseline_rules_json TEXT NOT NULL DEFAULT '{}'
);

CREATE TABLE groups (
    id TEXT PRIMARY KEY,
    parent_id TEXT NOT NULL,
    parent_is_collection INTEGER NOT NULL,
    name TEXT NOT NULL,
    sort_order INTEGER NOT NULL DEFAULT 0,
    auth_json TEXT NOT NULL DEFAULT ''
);

CREATE TABLE requests (
    id TEXT PRIMARY KEY,
    collection_id TEXT NOT NULL,
    data TEXT NOT NULL DEFAULT '{}',
    group_id TEXT,
    sort_order INTEGER NOT NULL DEFAULT 0
);

CREATE TABLE environments (
    id TEXT PRIMARY KEY,
    name TEXT NOT NULL,
    variables TEXT NOT NULL DEFAULT '{}',
    is_active INTEGER NOT NULL DEFAULT 0,
    variable_flags TEXT NOT NULL DEFAULT '{}',
    protected INTEGER NOT NULL DEFAULT 0,
    color TEXT,
    allowed_hosts TEXT NOT NULL DEFAULT ''
);

CREATE TABLE globals (
    id INTEGER PRIMARY KEY CHECK (id = 1),
    variables_json TEXT NOT NULL DEFAULT '[]'
);

CREATE TABLE history (
    id TEXT PRIMARY KEY,
    timestamp INTEGER NOT NULL,
    method TEXT NOT NULL,
    url TEXT NOT NULL,
    status INTEGER NOT NULL DEFAULT 0,
    duration INTEGER NOT NULL DEFAULT 0,
    request_json TEXT NOT NULL DEFAULT '{}'
);
CREATE INDEX history_by_time ON history (timestamp DESC);

CREATE TABLE session (
    key TEXT PRIMARY KEY DEFAULT 'current',
    data TEXT NOT NULL DEFAULT '{}',
    saved_at INTEGER NOT NULL DEFAULT 0
);

CREATE TABLE api_specs (
    id TEXT PRIMARY KEY,
    collection_id TEXT NOT NULL REFERENCES collections(id) ON DELETE CASCADE,
    name TEXT NOT NULL,
    format TEXT NOT NULL CHECK (format IN ('openapi3', 'swagger2')),
    source TEXT NOT NULL,
    imported_at INTEGER NOT NULL
);
CREATE INDEX api_specs_by_collection ON api_specs (collection_id);

CREATE TABLE baselines (
    request_id TEXT NOT NULL REFERENCES requests(id) ON DELETE CASCADE,
    env_id TEXT NOT NULL DEFAULT '',
    recorded_at INTEGER NOT NULL,
    snapshot_json TEXT NOT NULL,
    PRIMARY KEY (request_id, env_id)
);

CREATE TABLE runs (
    id TEXT PRIMARY KEY,
    collection_id TEXT NOT NULL REFERENCES collections(id) ON DELETE CASCADE,
    env_id TEXT NOT NULL DEFAULT '',
    started_at INTEGER NOT NULL,
    finished_at INTEGER NOT NULL,
    summary_json TEXT NOT NULL
);
CREATE INDEX runs_by_collection ON runs (collection_id, started_at DESC);

CREATE TABLE run_items (
    run_id TEXT NOT NULL REFERENCES runs(id) ON DELETE CASCADE,
    seq INTEGER NOT NULL,
    request_id TEXT NOT NULL,
    iteration INTEGER,
    outcome_json TEXT NOT NULL,
    PRIMARY KEY (run_id, seq)
);

CREATE TABLE load_runs (
    id TEXT PRIMARY KEY,
    collection_id TEXT NOT NULL REFERENCES collections(id) ON DELETE CASCADE,
    started_at INTEGER NOT NULL,
    plan_json TEXT NOT NULL,
    summary_json TEXT NOT NULL,
    series_json TEXT NOT NULL
);
CREATE INDEX load_runs_by_collection ON load_runs (collection_id, started_at DESC);

CREATE TABLE flows (
    id TEXT PRIMARY KEY,
    collection_id TEXT NOT NULL REFERENCES collections(id) ON DELETE CASCADE,
    name TEXT NOT NULL,
    flow_json TEXT NOT NULL,
    sort_order INTEGER NOT NULL
);
CREATE INDEX flows_by_collection ON flows (collection_id, sort_order);

CREATE TABLE vault_meta (
    key TEXT PRIMARY KEY,
    value TEXT NOT NULL
);

CREATE TABLE mocks (
    id TEXT PRIMARY KEY,
    collection_id TEXT NOT NULL UNIQUE REFERENCES collections(id) ON DELETE CASCADE,
    port INTEGER,
    options_json TEXT NOT NULL,
    auto_start INTEGER NOT NULL DEFAULT 0
);

CREATE TABLE proxy_ca (
    id INTEGER PRIMARY KEY CHECK (id = 1),
    name TEXT NOT NULL,
    cert_pem TEXT NOT NULL,
    key_sealed TEXT NOT NULL,
    created_at INTEGER NOT NULL
);

CREATE TABLE proxy_rules (
    id TEXT PRIMARY KEY,
    position INTEGER NOT NULL,
    enabled INTEGER NOT NULL,
    rule_json TEXT NOT NULL
);
