-- 0 为传输或同步，1 为后台操作，2 为已从后台操作列表移除的记录。
ALTER TABLE jobs ADD COLUMN background INTEGER NOT NULL DEFAULT 0 CHECK (background IN (0,1,2));
-- 旧版主动暂停的任务仍留在传输页，避免升级时擅自恢复写入。
UPDATE jobs SET background=1
WHERE rule IS NULL AND control='run'
  AND EXISTS(SELECT 1 FROM items i WHERE i.account=jobs.account AND i.job=jobs.id
      AND json_extract(step,'$.op') IN ('Mkdir','Rename','Copy','Move','Remove','Restore','Purge'))
  AND NOT EXISTS(SELECT 1 FROM items i WHERE i.account=jobs.account AND i.job=jobs.id AND i.state='paused');
UPDATE jobs SET background=2 WHERE background=1
  AND NOT EXISTS(SELECT 1 FROM items i WHERE i.account=jobs.account AND i.job=jobs.id AND (tracking=1 OR state='unknown'));
CREATE INDEX items_job_ordinal ON items(account, job, ordinal);
CREATE INDEX jobs_background ON jobs(account, background, created);
PRAGMA user_version = 3;
