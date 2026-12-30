# 真实测试的准备、验证和清理

默认完整回归包含本流程。主代理按[启动与认证](../SKILL.md#启动与认证)处理扫码、直接提供 Token 字符串或跳过真实环境测试的选择。用户本轮已提供凭据或明确选择时沿用。未选择时不访问云盘，选择跳过时不进入本流程。离线模拟登录不能替代真实用例 1.2。

- Token 方式只在登录准备阶段接收本轮的测试字符串，允许带 `Basic `。关闭命令跟踪，不把值写入历史、命令模板、台账或报告，调用完立即清除临时变量。
- 扫码方式由主代理在用户可见的受信任终端展示一次二维码，等待扫码和手机确认。成功后 Skill 通过 CLI 读取本轮 `CONFIG` 中保存的授权，直接复用该路径。不得打印配置、复制 Token 到对话、读取日常配置或让用户手工提取。
- 凭据只用于本轮。登录成功后不再向用户提问、扫码或请求确认。仅传配置路径给真实任务，子代理使用独立上下文。终端按键、危险操作的允许范围和清理由计划决定，代理用伪终端驱动已授权的确认。需要人工或额外授权的用例记为阻塞并继续其余任务。凭据失效时允许 CLI 正常续期，无法恢复就暂停依赖该身份的任务，保留不确定写入和残留的脱敏记录，禁止再次登录或切换账号。

## 工作区和分工

- 测试前后记录 `git status --short` 和 `git diff --name-status`。工作区有改动时，在独立检出中构建待测快照并记录 SHA。保留原工作区的改动。
- 主代理负责预检、构建、登录、调度、台账和报告。每个阶段代理只操作分配的云端子树与本地目录，并反馈用例编号、脱敏命令、退出码、文件证据和待清理项。阶段 12 由主代理统一收尾。
- 台账登记用户要求、UUID 和精确云端根、脱敏账号、测试提交和二进制、配置路径、临时工作目录和日志目录、负责人、预期与实际退出码、清单与哈希、对象归属和 ID（若可见）、不确定结果和清理状态。创建前先登记预期对象，结果不明时标为待核验。

## 并行排程

1. 完成独立配置与登录。仅需要云端子树的任务执行 1.5、1.6，确认空根后才分派。RQ 只查容量。各任务共用本轮二进制、主配置、只读夹具和请求日志目录。阶段 1 的主配置调用先完成可能需要的续期。1.7 在回环模拟服务中独立执行。
2. 云端队列默认最多同时运行 3 个任务。全量回归先核对 1.8 容量，再按 `3→4`、`8`、`6`、`11`、`7`、`2`、`10`、`9`、`5` 和真实交互 R11 划分任务，优先启动以往耗时较长的任务，任一任务结束后立即接下一项。阶段 4 依赖阶段 3 的对应上传结果，用例内的写入和核验仍按原顺序。
3. 每个任务用独立的云端子树、本地工作目录、下载路径和导出文件。阶段 3、4 共同使用 `s03`，顺序执行。[分享任务 RSH](share.md) 独占 `s-share`，记录初始发出列表，按本轮创建回执逐一确认撤销，阶段 12 再核对原件并回收隔离根。需要判断源或目标保持不变时，等本次快照与验收完成再放行会修改该范围的命令。
4. 阶段 13 可从准备开始独立运行。各任务留意包括准备和轮询在内的 HTTP 429。发现限流后，降低剩余云端任务的并发上限，按原规则核验已提交的写入。待全部云端任务和轮询结束后才进入阶段 12。

## 阶段 1 · 登录和创建本轮根

使用支持原生进度的终端时，核对较慢的文本命令会显示忙碌状态，传输总量已知时更新为整批百分比。任务结束后指示消失。短命令无需显示。协议与中断清理使用[离线用例](offline/progress.md#终端原生进度)验证。

文本登录成功后核对实际配置路径与唯一一条成功提示。扫码登录时确认二维码完整、说明可见，收到扫码通知后二维码收起并提示手机确认。请勿录屏、截图或归档含二维码的终端输出。检查终端布局时使用[离线虚构会话](offline/authentication.md#配置和认证)。

按用户实际扫码节奏观察。对照 `event=qr_poll state=scanned` 与 `event=qr_prompt state=scanned` 的时间，后者只出现一次。直接确认时允许跳过这两个事件，`state=confirmed` 应带 `scan_observed=false`。两种情况下均应先收起二维码，`event=qr_prompt state=confirmed` 切换到验证提示，校验结束后 `state=cleared` 清除临时内容。校验根目录时只读取第一页 10 条，核对 `/file/list` 次数。

若 `/user/thirdlogin` 偶发超时或断连，核对 `event=qr_retry` 后沿用同一二维码，取公钥仅一次。一次查询最多重试 3 次，收到有效扫码状态后重置次数。将恢复的超时和最终登录失败分开记录。故障注入只在离线用例中执行。

在 Windows 上从 Codex 打开传统控制台扫码时，检查子进程是否继承了自动化环境的 `NO_COLOR=1` 和 `TERM=dumb`。任一项都可能关闭二维码所需的黑白配色。若这两项来自自动化环境，在扫码窗口的 `.cmd` 脚本中、调用日志运行器之前执行以下两行。仅调整本次扫码子进程，保留用户明确指定的无颜色设置。仅用于 1.2。

```bat
set "NO_COLOR="
if /i "%TERM%"=="dumb" set "TERM="
```

`REPO` 指向发起测试的仓库根目录，`BIN` 指向待测二进制，两者均使用已核对的绝对路径。需要构建时运行 `cargo build --locked --release`。Windows 使用 Git Bash，执行 `export MSYS_NO_PATHCONV=1`，云端路径用 `/`，`REPO` 和 `BIN` 用 `cygpath -am` 转成 `C:/...` 形式。

```bash
umask 077
RUN_ID=$(node -p 'require("node:crypto").randomUUID().replaceAll("-", "")')
LOCAL=$(mktemp -d "${TMPDIR:-/tmp}/cloud139-e2e-${RUN_ID}.XXXXXX")
LOCAL=$(cd "$LOCAL" && pwd -P)
if command -v cygpath >/dev/null; then LOCAL=$(cygpath -am "$LOCAL"); fi
CLOUD="/cloud139-e2e-${RUN_ID}-personal"
CONFIG="$LOCAL/profile/cloud139rc.toml"
FIX="$LOCAL/fixtures"
TOOL="$REPO/.agents/skills/cloud139-e2e-test/scripts/fixture_tool.mjs"
REQUEST_LOGS="$REPO/.agents/skills/cloud139-e2e-test/scripts/request_logs.mjs"
mkdir -p "$REPO/logs"
LOG_DIR=$(mktemp -d "$REPO/logs/cloud139-e2e-${RUN_ID}.XXXXXX")
mkdir -p "$LOCAL/home" "$LOCAL/profile" "$LOCAL/logs" "$LOCAL/manifests" "$LOCAL/downloads" "$LOCAL/work"
chmod 700 "$LOCAL" "$LOCAL/profile"
node "$TOOL" init "$FIX"
for fixture in tree paged empty zero jobs; do
    node "$TOOL" manifest "$FIX/$fixture" --output "$LOCAL/manifests/$fixture.json"
done
source "$REPO/.agents/skills/cloud139-e2e-test/scripts/real.sh"
cd "$LOCAL/work"
```

`check_root absent` 和 `check_root present` 每次只读核对根目录直属条目。运行器逐页调用 `ls --format json -p N -s 100 /`，按 `poll` 归档每次请求，不保存其他条目的名称。返回 0 表示完整列表符合预期，1 表示状态相反，2 表示无法确认（如重名文件、缺页、跨页重复、总数变化或读取失败）。根目录有多页时，每次 CLI 调用都会重新统计全部分页，按实际请求量安排轮询。不得凭第一页、读取失败或空输出认定目录消失。

| 用例 | 操作与预期 |
| --- | --- |
| 1.1 | 使用上面的独立配置和子进程用户目录。默认下载在临时工作目录中验证。无法确认平台默认配置目录已隔离时，把查找回退用例交给离线测试。 |
| 1.2 | 按用户选择登录。扫码时在交互终端执行 `CASE_ID=1.2 c139 login qrcode`，等待用户扫码确认。使用 Token 时关闭 shell 命令跟踪，将用户提供的测试凭据存入 `TOKEN`，可使用带 `Basic ` 前缀的完整值，然后执行 `CASE_ID=1.2 c139 login --token "$TOKEN"`。只用上面的 login 首参数形式。登录时获取个人云路由并只读检查根目录列表，成功后原子保存配置。仅在退出 0 且本轮配置非空时放行后续任务，禁止重新登录。 |
| 1.3 | 非个人云配置的拒绝在[离线用例](offline/arguments.md#命令参数和存储类型)中验证。 |
| 1.4 | 配置选择、失败登录、续期写回和并发保存在[离线用例](offline/authentication.md#配置和认证)中验证。 |
| 1.5 | `CASE_ID=1.5 check_root absent` 连续两次返回 0 才执行一次 `CASE_ID=1.5 c139 mkdir "$CLOUD"`。查重返回非零时停止创建。创建成功后轮询 `CASE_ID=1.5 check_root present` 并登记归属。 |
| 1.6 | `CASE_ID=1.6 c139 ls "$CLOUD" -o "$LOCAL/logs/empty-root.json"` 返回 0，`total=0`、`items=[]`。 |
| 1.7 | [离线登录回归](offline/authentication.md#配置和认证)用虚构 Token 验证 JSON 和 NDJSON。真实配置只登录一次。 |

容量用例见[1.8](real/quota.md)。写操作和验收遵守[独立核验](real/verify.md)，每次调用按[日志规则](logging.md)登记。

## 阶段 12 · 清理和报告

| 用例 | 操作与预期 |
| --- | --- |
| 12.1 | 主代理对照台账和创建证据重新列出本轮子树，审核在途任务。发现外来对象或归属不明时暂停相关清理并报告。 |
| 12.2 | 用户未限制清理且已确认本轮根归属时，执行一次 `CASE_ID=12.2 PURPOSE=cleanup c139 rm -r --yes "$CLOUD"`。 |
| 12.3 | 只读轮询 `CASE_ID=12.3 check_root absent`，连续两次返回 0 才确认清理成功。1 表示仍存在，2 表示状态不明，均重置连续计数。超时记录残留或状态不明，不重复删除。 |
| 12.4 | 完成整轮日志合并与分析，保留脱敏证据，核对临时根归属后清理其中的配置、锁、夹具和下载。 |
| 12.5 | 比对工作区前后状态。遇到来源不明的改动，保留并报告。 |

报告列出测试提交、实际用例和退出码、内容证据、轮询耗时、支持范围、部分失败、残留与清理结果。离线测试和文档核对的结果单独说明。

## 交互模式

真实交互场景按[真实交互任务](real/interactive.md)取用已授权用例。阶段 1 完成独立账号配置和远端子树后再启动服务。阶段 12 清理前先停用本轮规则，回收本轮专用服务，核对在途操作及实际落点。
