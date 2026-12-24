CREATE TABLE service_settings (
    id INTEGER PRIMARY KEY CHECK (id = 1),
    parallelism INTEGER NOT NULL DEFAULT 5 CHECK (parallelism BETWEEN 1 AND 16),
    revision INTEGER NOT NULL DEFAULT 0
);
INSERT INTO service_settings (id) VALUES (1);
CREATE TABLE jobs (
    account TEXT NOT NULL,
    id TEXT NOT NULL,
    rule TEXT,
    conflict_item TEXT,
    priority INTEGER NOT NULL,
    control TEXT NOT NULL DEFAULT 'run',
    revision INTEGER NOT NULL DEFAULT 0,
    created INTEGER NOT NULL,
    finished INTEGER,
    PRIMARY KEY (account, id)
);
CREATE TABLE requests (
    account TEXT NOT NULL,
    id TEXT NOT NULL,
    fingerprint TEXT NOT NULL,
    plan TEXT,
    job TEXT NOT NULL,
    PRIMARY KEY (account, id),
    UNIQUE (account, plan)
);
CREATE TABLE items (
    account TEXT NOT NULL,
    job TEXT NOT NULL,
    id TEXT NOT NULL,
    ordinal INTEGER NOT NULL,
    priority INTEGER NOT NULL,
    parent TEXT,
    step TEXT NOT NULL,
    state TEXT NOT NULL,
    control TEXT NOT NULL DEFAULT 'run',
    tracking INTEGER NOT NULL DEFAULT 1,
    revision INTEGER NOT NULL DEFAULT 0,
    attempt INTEGER NOT NULL DEFAULT 0,
    detail TEXT,
    actual TEXT,
    PRIMARY KEY (account, job, id),
    FOREIGN KEY (account, job) REFERENCES jobs(account, id) ON DELETE CASCADE,
    FOREIGN KEY (account, job, parent) REFERENCES items(account, job, id)
);
CREATE INDEX items_state ON items(account, state, job, ordinal);
CREATE TABLE effects (
    account TEXT NOT NULL,
    job TEXT NOT NULL,
    item TEXT NOT NULL,
    attempt INTEGER NOT NULL,
    sequence INTEGER NOT NULL,
    intent TEXT NOT NULL,
    receipt TEXT,
    PRIMARY KEY (account, job, item, attempt, sequence),
    FOREIGN KEY (account, job, item) REFERENCES items(account, job, id) ON DELETE CASCADE
);
CREATE TABLE rules (
    account TEXT NOT NULL,
    id TEXT NOT NULL,
    version INTEGER NOT NULL,
    definition TEXT NOT NULL,
    revision INTEGER NOT NULL DEFAULT 0,
    local_id TEXT,
    cloud_id TEXT,
    enabled INTEGER NOT NULL DEFAULT 1,
    next_run INTEGER NOT NULL,
    last_attempt INTEGER,
    last_success INTEGER,
    active_job TEXT,
    pending INTEGER NOT NULL DEFAULT 0,
    PRIMARY KEY (account, id)
);
CREATE TABLE baselines (
    account TEXT NOT NULL,
    rule TEXT NOT NULL,
    version INTEGER NOT NULL,
    path TEXT NOT NULL,
    source TEXT NOT NULL,
    destination TEXT NOT NULL,
    confirmed INTEGER NOT NULL,
    PRIMARY KEY (account, rule, version, path),
    FOREIGN KEY (account, rule) REFERENCES rules(account, id) ON DELETE CASCADE
);
PRAGMA user_version = 1;
