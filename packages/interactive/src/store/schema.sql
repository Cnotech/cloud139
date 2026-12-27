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
    -- 0 为传输或同步，1 为后台操作，2 为已移除的后台记录。
    background INTEGER NOT NULL DEFAULT 0 CHECK (background IN (0,1,2)),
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
    checks INTEGER NOT NULL DEFAULT 0,
    retry_at INTEGER NOT NULL DEFAULT 0,
    copy_before TEXT,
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
    last_error TEXT,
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

CREATE INDEX items_page ON items(account,tracking,state,job);
CREATE INDEX items_job_priority ON items(account,job,priority);
CREATE INDEX jobs_history ON jobs(account,finished);
CREATE INDEX jobs_rules ON jobs(account,rule);
CREATE INDEX items_task ON items(account,id);
CREATE TABLE changes (
    account TEXT PRIMARY KEY,
    files INTEGER NOT NULL,
    trash INTEGER NOT NULL
);
CREATE TRIGGER task_completed AFTER UPDATE OF state ON items
WHEN NEW.state='done' AND OLD.state!='done' AND NOT json_extract(NEW.step,'$.verified')
BEGIN
    INSERT INTO changes(account,files,trash)
    VALUES(NEW.account, json_extract(NEW.step,'$.op') NOT IN ('Download','Purge'),
           json_extract(NEW.step,'$.op') IN ('Remove','Restore','Purge'))
    ON CONFLICT(account) DO UPDATE SET files=files+excluded.files, trash=trash+excluded.trash;
END;
CREATE INDEX items_recent ON items(account,tracking) WHERE state IN ('done','cancelled');
CREATE INDEX items_active ON items(account,tracking,job,priority) WHERE state NOT IN ('done','cancelled');
CREATE INDEX items_problems ON items(account,job,tracking) WHERE state IN ('failed','unknown','blocked','skipped');
CREATE INDEX jobs_priority ON jobs(account,priority);
CREATE INDEX items_holds ON items(account) WHERE state IN ('unknown','running','checking','recheck');

CREATE INDEX items_job_ordinal ON items(account, job, ordinal);
CREATE INDEX jobs_background ON jobs(account, background, created);

-- 仅索引同账号已完成的删除，倒序读取最新一次删除的原路径。
CREATE INDEX completed_removals ON items(account,json_extract(step,'$.source.id'))
WHERE state='done' AND json_extract(step,'$.op')='Remove';

-- 依照批次优先级按需读取待派发步骤，跳过历史和暂停记录。
CREATE INDEX items_waiting ON items(account,job,priority) WHERE state='waiting' AND control='run';

-- 与完成计数同事务更新。仅保存云端路径，落点不明确的还原使全部视图失效。
CREATE TABLE last_file_change (
    account TEXT PRIMARY KEY,
    source TEXT,
    target TEXT
);
CREATE TRIGGER record_file_change AFTER UPDATE OF state ON items
WHEN NEW.state='done' AND OLD.state!='done' AND NOT json_extract(NEW.step,'$.verified')
    AND json_extract(NEW.step,'$.op') NOT IN ('Download','Purge')
BEGIN
    INSERT OR REPLACE INTO last_file_change(account,source,target)
    VALUES(NEW.account,
        CASE WHEN json_extract(NEW.step,'$.op') IN ('Rename','Move','Remove')
             THEN json_extract(NEW.step,'$.source.path') END,
        CASE WHEN json_extract(NEW.step,'$.op') IN ('Rename','Move','Copy','Upload','Mkdir')
             THEN json_extract(NEW.step,'$.target') END);
END;
