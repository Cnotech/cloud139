-- 仅索引同账号已完成的删除，倒序读取最新一次删除的原路径。
CREATE INDEX completed_removals ON items(account,json_extract(step,'$.source.id'))
WHERE state='done' AND json_extract(step,'$.op')='Remove';
PRAGMA user_version = 4;
