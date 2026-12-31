# 分享链接管理

只使用个人云和本轮独立目录。真实任务先记录本人发出 ID 集合，原值只保留在内存或权限受限的临时目录。调用使用 real.sh 的 c139，禁止保存原始命令行、分享结果、链接和码。证据仅记脱敏数量、布尔判断及静态端点次数。写入失败只读核对，不重发。只撤销属于本轮的分享。

| 编号 | 步骤与断言 |
| --- | --- |
| SH.create | 在隔离根 s-share 子树创建普通子目录及小文件。share create 同级合并，验证默认长期、--expires 1d、--expires 7d 和 --auto-fill。每条只提交一次，按返回 ID 和打开内容核对，同源多条独立 |
| SH.manage | share ls 默认第 1 页每页 100 条，-p 1 -s 1 与 --page 1 --page-size 1 等价。share show 按 ID 核对链接和码。列表不得返回链接和码，保留零计数。JSON 一行，NDJSON 三事件 |
| SH.open | share open 分别用两种链接、带码文案、--code 和 --code-stdin。--path 下钻，按页读取，检查空目录及直属项。不输出输入码和会话字段。外部分享只做正常访问 |
| SH.cancel | share cancel -y 或 --yes 按 ID 撤销。单撤保留另一条，批撤后发出记录恢复，旧链接报取消，原件仍在。核对每次仅一个取消请求 |
| SH.local | 运行 cargo test --locked -p cloud139-cli --test share_cli 及 cargo test --locked -p cloud139 --features test-support --test share_protocol --test share_inputs。覆盖冲突、歧义 URL、缺确认、退出码、分页、受限项、错码和脱敏。非法参数不续期、不联网 |

离线终端组 `TSH` 使用 `node scripts/tui/run.mjs share` 和本机模拟服务，按交互任务流程预构建。只使用虚构链接与提取码。

| 编号 | 步骤与断言 |
| --- | --- |
| TSH.open | 按 5 展开更多，Enter 进入分享管理，o 先只输入链接，F9 提交。需码后显示独立的输入框，隐藏输入，提取后 Esc 回发出列表。免提示样本直接进入目录，两条链接总共读取三次目录 |
| TSH.manage | 在窄屏按 5 展开更多，检查行序及立即加载发出列表，按 Enter 聚焦列表后仍只读取一次。列表显示创建时间和长期有效，隐藏统计和 Del，? 帮助提供删除提示。i 进入详情核对访问统计含零次、唯一的 c 复制链接及提取码和最右侧 Del 删除分享，单击删除并取消回到详情，Esc 回列表，Del 后取消。按 6 切换到设置。列表与日志无敏感值，无撤销请求 |
| TSH.prompt | 文本终端空码访问、错码重试、正确提取和 Ctrl+C 中断。核对退出 0 和 130，屏幕与日志均无回显 |
| TSH.clients | 同一服务连接两个客户端，一端退出设置后重新进入，单击选择 7 天，连按 F9 直接生成且只创建一次，无二次确认，成功页仅提供组合复制和关闭。另一端不出现链接和提取码，检查两端及服务日志 |

运行 `cargo test --locked -p cloud139-interactive --lib tui::tests::share`。核对 80×24、100×30 和 120×36 下菜单点击、设置页三档有效期、按需输入及错码重试，检查列表慢加载时的 `5`、Enter、`o` 连按，取消读取、翻页、返回选择与过期回执。另核对复制与失败恢复。
