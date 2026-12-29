# 认证与容量

## 账号容量

终端布局测试覆盖 12、15、20、28、48、80、120 列。有框时核对「🧑 mock-user」位于框内首行，设置 `NO_EMOJI=1` 时只显示 `mock-user`，下一行显示进度条或「使用率  不可用」。过长的中文用户名截断并加省略号，控制字符转义，缺少用户名时不留空行。无框时不显示用户名，用已使用 768 GB 的样例核对 15 列首行显示“☁️ 已使用768GB”，12 列首行只显示“已使用768GB”。核对进度条实心部分为 37.50%，下方左侧为 `已使用768GB`，右侧为 `总量2TB`，窄屏分行。重定向时依次输出 `已使用768GB`、`总量2TB`、`使用率  37.50%` 三行纯文本。非零容量舍入为零时显示 `<0.01GB`。接近空闲或满额时核对 `<0.01%`、`>99.99%`，与实际空闲的 `0.00%`、已满的 `100.00%` 区分。总容量为零时显示“使用率  不可用”，无百分比和容量条。JSON、NDJSON 保留三个字节字段和相应事件。

**13.27** 运行 `cargo test --workspace --locked --offline quota` 和 `cargo test --locked --offline -p cloud139-cli --test storage_support_test`。库内 HTTP mock 检查签名、克隆共享用户域标识、逐次读取容量、业务码和失败后重查，拒绝缺失、越界及换算溢出的容量。CLI 检查总量为 1 TB 时显示 `1024GB`，超过 1 TB 时切换为 TB（如 `1.5TB`），已使用容量始终为 GB。检查小数精度、零总量、JSON 字节数、帮助、额外路径参数返回 2、配置失败时 NDJSON 仅输出开始和失败结束事件，并在续期前拒绝非个人云。成功命令的三种格式见[真实用例 1.8](../real-run.md)。

## 配置和认证

**1.7** 使用离线终端套件的 `1.7.json` 和 `1.7.ndjson`，用两份临时配置分别验证纯 Base64、带 Basic 前缀和结构化登录成功。核对退出 0、单行 JSON 或 NDJSON 开始、结果、结束事件，状态 saved，路径与配置一致，凭据和回环路由落盘，路由和根目录各一次，日志和输出无凭据。`1.4.rejected` 模拟根目录拒绝并验证原配置不变。扫码提示由 TUI-A02.qrcode 和虚构扫码会话验证，不接触真实账号。

- 运行 `cargo test --locked --offline -p cloud139 --lib client::auth::web`。用本地 mock 延迟扫码状态响应，核对首次查询 2 秒超时后沿用原二维码，每次重试最多等待 4 秒。收到已扫码状态只通知一次。直接收到确认时跳过扫码提示，在校验凭据前通知确认。连续 4 次超时应报告“查询扫码状态超时”，保留超时分类。取消、失效、限流和无效响应直接结束，重试不延长 5 分钟有效期。
- **Windows 路径展示**　运行 `cargo test --locked -p cloud139 --test display_path`，核对普通盘符路径隐藏 `\\?\`，UNC、设备、卷和特殊名称保留原样。用 `sync_shortens_windows_paths_only_in_text_output` 核对同步预览文本与 JSON。登录、下载和同步的文本输出使用简化路径，JSON 和 NDJSON 的路径字段保留原值。
- 运行 `cargo test --locked --offline -p cloud139-cli --bin cloud139 -- presentation::prompt::login presentation::output::login`，核对登录结果只含保存状态和配置路径。运行 `cargo test --locked --offline -p cloud139-interactive --test login_panel`，用虚构会话核对 90×32 整框、80×24 左右并排、45×24 紧凑布局及更小窗口报错。各布局保留扫码方式，不显示有效期和分享提醒。核对每行宽度、二维码四周留白、无颜色模式和结构化模式下的简洁提示。
- Windows 下用同一虚构会话分别核对传统 `conhost.exe` 窗口（新宋体）和 ConPTY 终端。开启颜色时，前者用 `▄` 的背景和前景分别绘制上下半格，纯色格也要覆盖，后者保留原来的空格、`█`、`▀`、`▄`。检查整框和并排布局均能解码为原始虚构地址，扫码提示不受配色影响。`NO_COLOR=1` 时两者均不输出配色序列。
- 用[离线终端套件](../interactive.md)的 `TUI-A02.qrcode` 模拟扫码和手机确认。扫码后原地收起二维码，等待手机确认，确认后显示验证提示。成功时只输出一次配置路径，取消时保留原配置。耗时超过 180 毫秒的 Token 验证只在文本终端显示等待提示。检查文件日志中没有二维码、会话参数或凭据。用 `qr_login_rejects_redirected_stderr_without_network_or_writes` 验证 stderr 重定向时在发请求前失败。

用 `config_errors_never_print_toml_or_credentials` 验证损坏的配置仅输出定位信息和通用说明，标准输出和错误输出均不含原始凭据。库的 `parse_errors_omit_credentials_from_every_cause` 还会逐层检查错误链。

用 `cargo test --locked --offline -p cloud139-cli --bin cloud139 config` 跑配置相关测试。现有 [config_startup_test](../../../../../packages/cli/src/tests/config_startup_test.rs) 验证独立配置路径、续期写回原路径、超时和并发续期。另用 `cargo test --locked --offline -p cloud139 --test config_atomic_test` 运行[原子写入测试](../../../../../packages/lib/tests/config_atomic_test.rs)，验证并发保存和写入失败后的文件完整性。

- **1.4 读取配置**：显式 `--config` 只读取指定路径，缺失或无效时应报错。运行 [boundaries](../../../../../packages/cli/tests/directory_operations/boundaries.rs) 的 `default_config_uses_working_directory_and_rejects_invalid_local_file`。省略配置参数时使用当前目录，损坏时返回 1。Unix 再以两个独立 mock 核对本地优先、损坏不回退、缺失才读取临时 HOME 的 `.config/cloud139/cloud139rc.toml`。Windows 另跑 `cargo test --locked --offline -p cloud139 --test config_test config_candidates` 核对候选路径逻辑，默认用户目录回退标为平台未运行。
- **1.4 登录保存**：运行 `cargo test --locked --offline -p cloud139-cli --bin cloud139 login -- --nocapture`。用临时路径和虚构配置核对首次创建用户配置、再次登录更新原文件、已有本地配置优先。无法确定用户目录或用户配置目录被普通文件占用时，核对警告和实际保存的当前目录路径。显式 `--config` 只写指定路径，更新已有配置遇锁时应报错，不得另存副本。
- **1.4 失败登录**：用临时用户目录，执行 `login --token '!invalid!'`。分别指定不存在的配置、已存在的虚构配置，退出码均为 1，前者仍不存在，后者字节不变。Token 解析失败的落盘行为用 CLI 子进程核对。有效格式 Token 被服务端拒绝时，由库的 `login_rejects_failed_root_listing` 和 CLI 的 `rejected_login_does_not_create_or_overwrite_config` 分别验证认证错误和持久化边界。完整登录链路见[真实用例](../real-run.md)。
- **1.4 登录凭据格式**：`auth_test` 核对纯 Base64 和带 `Basic ` 前缀的输入生成相同配置，配置中的 `authorization` 为纯 Base64。`login_returns_resolved_config_after_root_listing` 用本地 mock 核对带前缀的输入在请求中只出现一个 `Basic ` 前缀。
- **1.4 续期响应**：成功响应需提供 `token` 和 `expiretime`。库的 `auth_refresh_test` 核对有效期来自响应，拒绝失败 HTTP 状态、非正或溢出的有效期。CLI 的 `startup_refresh_failures_keep_config_and_release_lock` 核对缺少所需字段时配置原字节不变，且释放配置锁。
- CLI 子进程使用独立 HOME、XDG_CONFIG_HOME 和 USERPROFILE。显式指定配置的用例沿用临时路径。平台目录无法可靠隔离时，可在库或配置层注入候选路径验证。
