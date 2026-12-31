# 交互模式回归

使用正式入口和同一个离线构建的 `cloud139` 启动客户端及服务端。Node.js 22+，终端绑定锁定为 `@microsoft/tui-test@0.1.2`，按平台安装可选原生依赖。启动会话时若缺少原生绑定或伪终端，将涉及的用例登记为环境阻塞。

从仓库根目录运行：

```sh
node --version
npm ci --include=optional --prefix .agents/skills/cloud139-e2e-test/scripts/tui
node --test .agents/skills/cloud139-e2e-test/scripts/tui/fixture.test.mjs
node .agents/skills/cloud139-e2e-test/scripts/tui/run.mjs
```

终端测试入口用 Cargo 的 JSON 构建报告定位绝对路径。专用构建通过 `offline-tui` 启用库的 `test-support`，扫码与账号客户端只使用显式端口的 IPv4 回环测试端点，产物置于 `target/tui-offline`。服务端只接受 `CLOUD139_TUI_MOCK` 指定的回环端点，`CLOUD139_TUI_HOME` 指向临时状态目录。用例独立隔离工作目录、用户目录、配置、服务运行状态、下载和日志。模拟扫码使用虚构公钥和账号，二维码和临时令牌只在本轮进程间传递。离线测试禁止生产端点。

## 分组

主代理只安装一次依赖。拆分任务时在仓库根运行以下准备命令，把返回的绝对路径传给每个终端任务。终端任务各执行一组，独立 Node 进程共享构建产物。所有组并发总数初始为 2。上方无分组命令供单独运行全套时使用，避免重复调度。

```bash
TUI=.agents/skills/cloud139-e2e-test/scripts/tui
CLOUD139_TUI_PREPARED=$(node "$TUI/run.mjs" --prepare) || exit 1
export CLOUD139_TUI_PREPARED
node "$TUI/run.mjs" "$GROUP" --evidence "$LOG_DIR/tui"
```

- T01 `session` [服务、连接与多会话](interactive/session.md)
- T02 `authentication` [首次登录、重新登录与续期](interactive/authentication.md)
- T03 `browser` [文件浏览、选择器与分页](interactive/browser.md)
- T04 `upload` [上传来源、粘贴和拖入](interactive/upload.md)
- T05 `operations` [创建、改名、复制、移动与回收](interactive/operations.md)
- T06 `transfers` [队列、停服与并发](interactive/transfers.md)
- T07 `sync` [同步规则、计划与冲突](interactive/sync.md)
- T08 `trash` [回收站、还原与后台操作](interactive/trash.md)
- T09 `layout` [布局、反馈与版本](interactive/layout.md)
- T10 专项驱动，暂无独立 Node 组 [写入结果未确认与恢复](interactive/recovery.md)
- T11 [性能采样](interactive/performance.md) 单独运行
- TSH `share` [分享导航、创建与按需提取](share.md)
- T12 `clean` [本地清理终端](offline/clean.md)

测试名仅代表脚本已实现的断言。表中列出的其他核验单独登记，无法驱动时标明缺口。T10、T11 不传给 run.mjs。

### 弹窗等待与恢复

按[弹窗按钮与快捷键](../../../../docs/development/interactive.md#弹窗按钮与快捷键)核对最小终端尺寸下的按钮提示与实际触发结果。同一弹窗快捷键不能重复。输入框中输入字母、数字和粘贴内容不触发按钮。`TUI-A07.transfer` 核对「y 开始下载」，再次按 F9 不提交，按 y 提交一次。`TUI-A06.done` 核对「b 管理同批任务」「c 复制路径」和「y 移除」。`TUI-A05.dialogs` 核实期间忽略 y，核实后显示「y 确认移入」，默认 Enter 取消。

按[弹窗与提交规范](../../../../docs/development/interactive.md)分别延迟检查响应和写回执。上传、下载、更换目标、新建同步规则、处理同步冲突、回收、还原和永久删除在检查时始终显示弹窗。Esc 取消检查，迟到的预览不能再次打开弹窗或提交。失败后保留输入和选择，允许修改或重试。危险操作默认取消。提交中重复按 Enter、F9、Esc 或点击不能重复写入或误操作背景。只有匹配的接收回执能关闭弹窗，拒绝时核对原有决策。实际完成后检查列表刷新。还原以逐项回执判定，已知原路径时复核标识，位置未知时不扫描云盘。移动保留两份时只在目标父目录核查实际名称。改名使用回执的实际名称与父目录标识，不再额外列目录。

### 大队列与恢复检查

- 用 `cargo test --locked -p cloud139-interactive --lib` 校验请求数。混合选择同一目录下两个搜索结果和一个普通文件时，单页父目录只读一次。跨页同名必须拒绝。向同一已有目录预览上传三个文件时，只定位一次目标目录、读取一次单页子列表。执行阶段另行复核。
- 检查本地选择器只为当前页加载详情，翻页时拒绝路径或类型替换。后台完成连续到达时合并刷新，旧页不得恢复为可操作状态。容量在两秒内且变更计数相同时共享，计数变化后重新请求。
- `cursor_skips_conflicts_and_stops_decoding_when_full` 验证前 101 个候选冲突时仍能派发后续任务，名额耗尽后停止解析。运行 `cargo test --locked -p cloud139-interactive --lib -- store:: paths:: journal:: reboot_checks`，核对任务库 v7 的删除记录索引和重启恢复、其他版本拒绝且原文件不变、写入证据版本和状态目录保护。回收站保留逐批全范围检查，重复 ID、循环游标不得通过。
- 所有平台的预览和确认清单均不显示「Space 跳过 / 恢复」。运行 `cargo test --locked -p cloud139-interactive --lib -- review_only_changes_actionable_conflicts download_hint_only summary_tracks_merged removal_pages`。核对无冲突、只能跳过、混合清单和跨页提交。仅当前页有可切换的冲突才显示「Space 切换冲突处理」，空格与双击只改变对应冲突项。回收站操作范围始终与原选择一致。
- A04.selector 未选择来源时隐藏已选数量，按 F7 显示「尚未选择上传来源」。A03、A05、A06 使用超过 128 项的目录预览和传输批次，用方向键、End 或滚轮触发连续加载。上传预览先核对退格返回选择、t 更改目标和冲突处理提示。逐页修改冲突项的覆盖、另存和跳过决策，确认范围覆盖全部页，预计大小和可用空间可见。空间不足时检查无新增批次且原件完好。核对保留两份后的实际落点，证据不足时不得显示原文件为新副本。

终端调用按可见文本和请求记录同步，常规操作超时 10 秒。超时后留存现场和调用台账，无自动重放。默认关闭终端录制、追踪和截图归档，避免凭据进入证据。明确的选择器和分页断言使用测试账号页面。

每轮先关闭客户端，再回收本轮独占的服务。显式服务使用本轮子进程句柄，自动服务按当前协议 核对本轮发现记录与活动连接身份。服务归属无法确认时保留现场和报告，不清理其他实例。零参数不附加日志选项；显式客户端各用自己的日志，远端客户端不传本机配置。自动服务无日志时以 mock 记录为证据。本套件只执行离线用例。完整回归的真实交互由 R11 使用生产构建，按[准备和清理](real-run.md)复用本轮登录并隔离环境。
