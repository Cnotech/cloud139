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
PRAGMA user_version = 6;
