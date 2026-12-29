# 同步、内容校验和 JSON 报告

文本预览核对“同步预览”或“校验预览”、源 → 目标、逐项动词、删除本地或删除云端、计数和“未执行更改”。终端宽度足够时显示圆角框，明细和汇总之间有分隔线。只有汇总时省略分隔线。UUID 路径可能使标题过长，此时允许去框，路径必须完整。管道输出保留方向和变更标记，无边框、图标或颜色。冲突只在计划或报告中显示，预览返回 0，stderr 无“同步失败”，不列出被阻止的删除。

文本执行时 stdout 只保留一行汇总，失败明细和传输进度在 stderr。成功时显示“同步完成”或“校验完成”。执行有失败时，完成过传输、建目录或删除显示“部分完成”，否则显示“全部失败”，均返回 1。校验通过而跳过的文件也算完成，普通同步跳过的条目只计数。扫描失败时没有执行汇总。

使用[真实测试环境](../real-run.md)。在 `"$LOCAL/sync-source"` 复制 `"$FIX/sync-source"`，令 `SYNCSRC` 指向该副本，`SYNCDST="$LOCAL/sync-download"`，`REMOTE="$CLOUD/s11/target"`。先建好 `REMOTE`。每个独立场景使用 s11 下的新目标。

普通本地到云端同步按文件大小判断是否需要上传。同大小内容变更用 `--verify` 检测。它只支持本地到云端，并发固定为 1。普通模式并发默认 4，范围 1–32。同步预演会扫描目录，CLI 仍可能续期凭据。报告字段见 [JSON 同步报告](../../../../../docs/cli.md#json-同步报告)。

| 用例 | 操作 | 预期 |
| --- | --- | --- |
| 11.0 | 用独立空目标执行 `c139 sync --stable-for 3600 --wait 0 -n --format json "$FIX/stability" "cloud:$REMOTE"`，再去掉 -n。 | 确保夹具刚生成。预览 0，执行 1，ready.txt 正常上传，recent.txt 的 failures.kind 为 file_unstable，retries 为 0。默认稳定期 0，默认等待 15 秒。 |
| 11.1 | `c139 sync "$SYNCSRC" "cloud:$REMOTE"`，再加 `-r`。 | 均为 0，先上传根下两个文件，再补齐子目录文件和空目录。最终清单一致。 |
| 11.2 | 重复递归同步，分别核对预览和执行。 | 0，无新增传输，完整清单不变。两次文本均显示“跳过 5 项”，包含 3 个文件和 2 个目录。若另用 JSON 或 NDJSON 核对，报告的 `skipped` 只计源文件，为 3。 |
| 11.3 | 将本地 `file1.txt` 改为不同大小，执行 `c139 sync -r -n "$SYNCSRC" "cloud:$REMOTE"`。 | 0，计划显示更新。下载核对云端内容未变。 |
| 11.4 | 去掉 `-n` 执行 11.3。 | 0，只更新预期文件，清单一致。 |
| 11.5 | 从本地移除 `file2.txt` 和空目录 `empty`。先做普通递归同步，再加 `--delete -n` 预览。 | 两次均为 0。普通同步保留多余对象，预览列出待删除项，实际云端清单不变。 |
| 11.6 | 去掉 `-n` 执行 11.5 的清理计划。 | 0，只清理此目标中的多余对象。轮询并比对清单。 |
| 11.7 | 新源包含 `.env`、`output.log`、`subdir`、`kept.txt`。预建空目标后同步，传 `-r --exclude '*.log' --exclude '.env' --exclude 'subdir'`。 | 0，目标只有 `kept.txt`，哈希一致。 |
| 11.8 | 令 `j` 分别为 2 和 8。每次先建好独立空目录 `"$CLOUD/s11/jobs-$j"`，执行 `c139 sync -r -j "$j" --format ndjson "$FIX/jobs" "cloud:$CLOUD/s11/jobs-$j"`。 | 均为 0，各上传 10 个文件。按 `transfer_id` 在开始时加入、结束时移出活动集合，峰值不超过 `j`，结束时集合为空，所有传输成功。分别下载并比对 `jobs.json`。正常新增每个文件创建和改名各一次、详情两次。若改名后未确认，核对回执匹配日志、按 ID 复查次数、父目录实际名称和失败项；只读核对临时文件大小与 SHA-256，禁止重放写入。离线用例 13.7 另断言峰值达到指定值。 |
| 11.9 | `c139 sync -r "cloud:$REMOTE" "$SYNCDST"`，然后重复。 | 均为 0，下载清单一致，第二次无新增传输。现有目标仍以该路径作为同步根。 |
| 11.10 | 将 `SYNCDST/file1.txt` 改为不同大小，再做 11.9。 | 0，恢复云端内容，哈希一致。 |
| 11.11 | 以缺失的本地目录作源，另分别试两端均本地和两端均云端。 | 缺失的本地源返回 1，两个方向错误均返回 2。未创建对象。 |
| 11.11a | 在独立夹具中创建本地文件 d、同名云端目录 d 及子文件。上传预览 `sync -r --delete -n`，再加 `--replace-directories` 预览。 | 首次报告冲突并保留目录。第二次显示替换及回收影响。两次均不写入。非递归上传单次使用 `EXPECTED_EXIT=2 EXPECT_CLAP_ERROR=1 c139 sync --delete -n --replace-directories …`，核对 stderr 缺少 --recursive 且无写入。递归下载使用该选项只设 EXPECTED_EXIT=2，核对业务错误、日志和原件不变。 |
| 11.12 | 用缺失的 `"$CLOUD/s11/not-created-dir"` 作云端同步根，分别以 `-n --format ndjson` 预览上传和下载。 | 1，只有开始和结束事件，结束事件的 `error_code=command_failed`。stderr 显示“远程目录 $CLOUD/s11/not-created-dir 不存在”，路径展开且不含 `cloud:` 前缀。无传输或写请求。 |
| 11.13 | 在独立目标上传 `same-v1/same.bin`，以 `"$FIX/same-v2"` 作源，先普通同步，再加 `--verify --format json`。内容验证通过后，以 `REQUEST_LIMITS='execute:/file/list=0'` 再执行一次相同的校验同步。 | 均为 0。普通同步保留 AAAA，校验同步的单行 JSON 中有 `same.bin` 的 `upload`，最终下载为 BBBB。核对替换时先用 `/file/get` 复核旧 ID，再用 `/file/batchGet` 一并复核临时文件和旧目标，改名后复核新文件和备份再回收。重复校验报告跳过 1 个文件，汇总日志核对执行阶段零次 `/file/list`。 |
| 11.14 | 为 11.13 的目标新增并登记一个多余文件和空目录。先用 `-r -n --verify --delete --format json`，再去掉 `-n`。 | 均为 0。预览 `dryRun: true`，`changes` 为空，`plan` 包含 `verify` 和文件的 `delete`，云端不变。执行后报告删除该文件，保留空目录及 BBBB。 |
| 11.15 | 预建独立目标，以 `"$FIX/files/a.txt"` 作单文件源执行 `sync --format json`，再加 `--delete`。 | 首次 0，目标含 `a.txt` 且哈希一致。第二次 2，stdout 为空，stderr 提示“单文件同步不支持 --delete”，前后清单不变。 |
| 11.16 | 在独立空目标上，先以 `--format ndjson -r -n` 预览，再去除 `-n` 执行。 | 均为 0。预览的计划与报告对应，无传输事件，云端清单不变。执行的传输完成事件与报告中的文件变更对应，下载后核对清单和 SHA-256。 |
| 11.17 | 先从 11.16 的云端目标向下载副本执行一次 `sync -r`，对齐修改时间并核对哈希。普通下载副本的时间差可能超过 2 秒，触发额外下载。再在副本中创建并登记多余文件和空目录。由云端向该副本执行 `sync -r --delete -n --format json`，再去掉 `-n`。 | 均为 0。预览的 `plan` 列出多余文件的 `delete` 和空目录的 `delete_directory`，`changes` 为空，整个本地清单不变。执行后仅已登记的多余文件和空目录消失，副本与云端清单和 SHA-256 一致。 |
| 11.18 | 新建并确认空云端目录 `"$CLOUD/s11/exclude"`。在新的本地目录 `"$LOCAL/exclude-target"` 内创建 `extra` 和 `protected/a.keep`。执行 `c139 sync -r --delete --exclude 'protected/*.keep' --format json -n "cloud:$CLOUD/s11/exclude" "$LOCAL/exclude-target"`，再去掉 `-n`。 | 均为 0。预览用 `-n`，只计划删除 `extra`，不改副本。执行后仅 `extra` 消失，被排除的文件和父目录保留，哈希不变。单个 `*` 不跨目录。 |
| 11.19 | 预建两个独立空目标。执行两次 `c139 sync --format json "$FIX/zero" "cloud:$CLOUD/s11/zero"`，再执行两次 `c139 sync --verify --format json "$FIX/zero" "cloud:$CLOUD/s11/zero-verify"`。 | 均为 0。两种模式首次上传 `empty.bin`，重复执行跳过该文件。分别下载并与 `zero.json` 比对大小及 SHA-256。 |

使用 `--format json` 时，生成报告后 stdout 只有一行 JSON，包括执行部分失败的报告。参数或扫描错误发生在生成报告前，stdout 为空。云端到本地同大小文件的 2 秒修改时间容差、冲突预览和执行、部分失败、清理中断、报告字段、保护旧内容备份及回收中断上传临时副本见[离线用例](../offline/sync.md#同步和清理)。
