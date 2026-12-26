-- 依照批次优先级按需读取待派发步骤，跳过历史和暂停记录。
CREATE INDEX items_waiting ON items(account,job,priority) WHERE state='waiting' AND control='run';
PRAGMA user_version = 5;
