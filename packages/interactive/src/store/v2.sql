ALTER TABLE rules ADD COLUMN last_error TEXT;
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
ALTER TABLE items ADD COLUMN checks INTEGER NOT NULL DEFAULT 0;
ALTER TABLE items ADD COLUMN retry_at INTEGER NOT NULL DEFAULT 0;
ALTER TABLE items ADD COLUMN copy_before TEXT;
CREATE INDEX items_recent ON items(account,tracking) WHERE state IN ('done','cancelled');
CREATE INDEX items_active ON items(account,tracking,job,priority) WHERE state NOT IN ('done','cancelled');
CREATE INDEX items_problems ON items(account,job,tracking) WHERE state IN ('failed','unknown','blocked','skipped');
CREATE INDEX jobs_priority ON jobs(account,priority);
CREATE INDEX items_holds ON items(account) WHERE state IN ('unknown','running','checking','recheck');
PRAGMA user_version = 2;
