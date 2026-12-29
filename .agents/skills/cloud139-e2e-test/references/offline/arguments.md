# 参数与业务错误

## 业务错误和提示

执行 `cargo test --offline --locked -p cloud139-cli --test directory_operations_test diagnostics::`，检查缺失的源、目标和首个父目录，多源操作只点明失败项。文件与目录冲突时核对具体阻塞路径，已加 `--force` 和涉及目录的冲突均不提示该选项。检查下载落点和列表导出失败时的本地路径及原因。

在本地 mock 的伪终端执行 `mkdir /missing/child`。stderr 依次显示 `❌ 错误  远程父目录 /missing 不存在` 与 `💡 提示  使用 -p 自动创建缺失的父目录`。去除 ANSI 后按显示列宽检查两行正文都从第 10 列开始。`NO_COLOR=1` 保留图标。`NO_EMOJI=1`、stderr 重定向或结构化模式下正文从第 7 列开始。此例 JSON 的 stdout 为空，NDJSON 仅保留命令生命周期事件，退出码为 1。用 `diagnostic_labels_and_body_columns_align` 一并核对“⚠️ 警告”的对齐。文件日志将错误、提示和警告正文替换为通用说明，不含凭据。

## 删除确认

运行 `cargo test --locked --offline -p cloud139-cli --bin cloud139 console_confirmation`，核对独立 Shift 事件和紧随其后的按键。Windows ConPTY 下用本地 mock 实际按 Shift + Y，单独按住 Shift 时仍等待输入，收到 Y 后才确认。Shift + N 或回车取消，Shift 后按 Ctrl+C 退出 130，取消和中断均无回收请求。单发字符 `Y` 或通过管道输入不能替代组合键检查。

用 `client_operations_test` 中的 `copy_` 用例核对任务提交一次、查询瞬时失败重试、进度满仍等待终态、缺少任务 ID 和超时返回错误。用 `trash_test` 核对还原和永久删除都等待全批成功。用 `rm_resolves_once_before_confirmation_and_only_trashes_on_approval` 检查每次只解析一次路径，管道按整行匹配，`-y` 与 `--yes` 跳过询问。用 `cli_delete_checks_directory_before_confirmation_and_cancels_on_eof` 验证缺少 `-r` 的目录和不存在的目标在询问前报错，EOF 取消不回收。用 `prepared_removal_keeps_the_confirmed_id_when_the_path_is_reused` 验证同名替换后只提交原 ID。用 `invalid_command_arguments_are_rejected_before_token_refresh` 检查根别名在续期和询问前被拒绝。

在本地 mock 中用伪终端连接 stdin、stderr，设置 28、48、80 列。看到 `[y/N]` 就发送 `y` 或 `Y`，不发回车。检查目录路径后以灰色显示“· 包含全部子目录和文件”，空间不足时整段提示换行并与路径左对齐。核对长路径换行、确认框全部擦除后才打印成功、仅一次回收请求。单发 `n`、回车均取消，Ctrl+C 退出码 130，三者均不请求回收。取消时检查终端显示“🚫 已取消删除”，重定向 stderr 后取消行只显示“已取消删除”。检查终端恢复正常输入和回显。`NO_EMOJI=1` 隐藏图标，`NO_COLOR=1` 关闭配色。

用管道向 `rm -r /资料` 输入 `n`，保持 stderr 连接终端，检查单行提示 `🗑️ 确认将 /资料 及其全部内容 移入回收站？ [y/N]`。文件提示省略“及其全部内容”。再用 24 列终端检查单键取消。两种布局下 `NO_COLOR=1` 保留图标，`NO_EMOJI=1` 隐藏图标且行首不留空格。重定向 stderr 或使用 JSON、NDJSON 时确认提示均从“确认将”开始。结构化模式取消时只在 stdout 的结果中报告 `cancelled`，stderr 不追加“已取消删除”。

## 命令参数和存储类型

| 用例 | 覆盖与定位 |
| --- | --- |
| 非个人云（1.3） | [storage_support_test](../../../../../packages/cli/tests/storage_support_test.rs) 验证 CLI 和库操作拒绝非 `personal_new`，在续期、传输和进度初始化之前失败。 |
| 13.6 | [storage_support_test](../../../../../packages/cli/tests/storage_support_test.rs) 核对配置错误和续期前校验。缺少配置给出登录提示，手动指定的配置路径可见。语法错误只给出路径和安全的位置说明，不提示重新登录。CLI 缺少必需参数为 2。配置隔离、失败登录和并发写回见认证任务。 |

**13.entry** 核对顶层和子命令帮助、版本、未知子命令、缺参、全局参数顺序、无效枚举和冲突组合。核对 `interactive --bind/--port` 必须与服务配合、端口 0 和越界拒绝、connect 需要 token 并排斥 server 与 config。使用虚构参数，解析失败不得创建服务、访问账号或修改配置。
