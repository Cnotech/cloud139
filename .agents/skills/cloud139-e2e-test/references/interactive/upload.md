# 上传来源、粘贴和拖入

| 用例 | 步骤与外部核验 |
| --- | --- |
| A04 | `TUI-A04.paste` 成组粘贴两个带空格的中文路径，直接显示「确认上传」和「y 上传 2 项」。显示「退格 上一步」，按退格返回来源选择器并保留两项，F9 再预览，右方向键经过上一步切换到更改目标，Enter 打开云端目录选择器，Esc 返回原清单，再次 Esc 取消无写入。Windows 用 `TUI-A04.windows` 通过 ConPTY 输入未闭合引号，核对失败提示。输入单个带引号的中文路径，紧接着发送焦点恢复和鼠标移动事件，核对「y 上传 1 项」。取消后再输入两个带引号的中文路径，核对「y 上传 2 项」。客户端日志应包含 windows_drop 的等待时间、drop_paths 的格式错误和成功项数，不能包含文件名。`TUI-A04.selector` 验证按 u 先手动选择，按 F7 查看已选并用 Space 移除指定项，F9 进入无冲突的确认页，核对无 Space 提示，按 Space 后仍上传 1 项，t 更改目标，Esc 返回后取消无写入。A04.upload 必须自动确认上传，逐项核对云端清单和回读 SHA-256，仍属常规任务 |

默认由 O00 提供下列单测的实际命中记录，T04 同时执行本平台伪终端用例。定向回归运行 `cargo test --locked --offline -p cloud139-interactive --lib tui::tests`。

- `drop_groups_quoted_and_escaped_paths_and_deduplicates_before_confirmation`、`drop_with_invalid_tail_never_submits_a_partial_batch` 检查混合引号、转义空格、多行、文件与目录、去重、整批拒绝、重试、取消和确认。
- `drop_previews_current_directory_and_only_explicit_confirmation_uploads`、`drop_from_search_asks_only_for_a_cloud_destination` 检查目标选择、默认取消和防重复提交。
- `malformed_paste_never_opens_a_preview_and_valid_file_uris_decode_once`、`remote_paste_never_resolves_client_paths_and_forms_treat_text_as_data` 检查 URI 解码与跨机拒绝。Windows 再核对 `windows_drop_keeps_path_and_timeout_across_focus_and_motion`。

A04.drop 仅在用户指定系统专项且有可驱动的图形桌面时执行。用文件管理器向目标终端实际拖入单项和多项，验证事件交付及预览内容，取消后无写入。单测和伪终端不能证明操作系统交付了真实手势。
