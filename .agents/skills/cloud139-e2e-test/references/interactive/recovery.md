# 写入结果未确认与恢复

| 用例 | 步骤与外部核验 |
| --- | --- |
| A14 | 按各操作分别模拟已提交无回执、局部成功及不可确认，核对恢复只读和原请求次数。无自动化终端判定 |

- A14 模拟写入回执丢失。自动只读核查最多三轮，间隔 1 秒、4 秒，不重发原写入。结束跟踪后按 f 切换到「已结束跟踪」，验证重新查询和解除占用，解除默认取消，显式确认后不把旧任务计为成功。

## 本机记录损坏

- `damaged_records_report_the_cause_and_keep_shutdown_available` 和 `damaged_records_offer_backup_first_and_confirm_exit` 验证任务步骤或同步规则无法解析时，会话显示对应原因，仍可正常退出。先保留原库、尝试从备份恢复，无法恢复时才提示 `cloud139 clean` 及所有实例受影响的范围。
- `damaged_evidence_never_replays_a_write_or_discards_the_original` 验证任务证据损坏或版本不兼容时，原证据保留、结果未确认，不重发写入。`only_unreadable_evidence_suggests_cleanup_in_task_details` 和 `background_evidence_recovery_hint_is_shown_once` 在 80×24 核对先核实结果和备份，显式连接指向服务主机。普通结果未确认不显示清理建议。
