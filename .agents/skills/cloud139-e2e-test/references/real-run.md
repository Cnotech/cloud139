# 真实测试的准备、验证和清理

用户要求在真实个人云测试时使用。启动时由主代理询问「本次测试如何提供 Token？」提供「输入 Token 字符串」和「扫码登录，由 Skill 读取登录结果」两项。用户本轮已明确选择时沿用。等待选择期间只做本地准备和离线任务。仅维护技能、离线回归不询问凭据。

- Token 方式只在登录准备阶段接收本轮的测试字符串，允许带 `Basic `。关闭命令跟踪，不把值写入历史、命令模板、台账或报告，调用完立即清除临时变量。
- 扫码方式由主代理在用户可见的受信任终端展示一次二维码，等待扫码和手机确认。成功后 Skill 通过 CLI 读取本轮 `CONFIG` 中保存的授权，直接复用该路径。不得打印配置、复制 Token 到对话、读取日常配置或让用户手工提取。
- 凭据只用于本轮。登录成功后不再向用户提问、扫码或请求确认。仅传配置路径给真实任务，子代理使用独立上下文。终端按键、危险操作的允许范围和清理由计划决定，代理用伪终端驱动已授权的确认。需要人工或额外授权的用例记为阻塞并继续其余任务。凭据失效时允许 CLI 正常续期，无法恢复就暂停依赖该身份的任务，保留不确定写入和残留的脱敏记录，禁止再次登录或切换账号。

## 工作区和分工

- 测试前后记录 `git status --short` 和 `git diff --name-status`。工作区有改动时，在独立检出中构建待测快照并记录 SHA。保留原工作区的改动。
- 主代理负责预检、构建、登录、调度、台账和报告。每个阶段代理只操作分配的云端子树与本地目录，并反馈用例编号、脱敏命令、退出码、文件证据和待清理项。阶段 12 由专门的代理清理。
- 台账登记用户要求、UUID 和精确云端根、脱敏账号、测试提交和二进制、配置路径、临时工作目录和日志目录、负责人、预期与实际退出码、清单与哈希、对象归属和 ID（若可见）、不确定结果和清理状态。创建前先登记预期对象，结果不明时标为待核验。

## 并行排程

1. 完成阶段 1 的所选用例并确认空根，再分派云端任务。各任务共用本轮二进制、主配置、只读夹具和请求日志目录。阶段 1 的主配置调用先完成可能需要的续期。1.7 在回环模拟服务中独立执行。
2. 云端队列默认最多同时运行 3 个任务。全量回归按 `3→4`、`8`、`6`、`11`、`7`、`2`、`10`、`9`、`5` 划分任务，优先启动以往耗时较长的任务，任一任务结束后立即接下一项。阶段 4 依赖阶段 3 的对应上传结果，用例内的写入和核验仍按原顺序。
3. 每个任务用独立的云端子树、本地工作目录、下载路径和导出文件。阶段 3、4 共同使用 `s03`，顺序执行。需要判断源或目标保持不变时，等本次快照与验收完成再放行会修改该范围的命令。
4. 阶段 13 可从准备开始独立运行。各任务留意包括准备和轮询在内的 HTTP 429。发现限流后，降低剩余云端任务的并发上限，按原规则核验已提交的写入。待全部云端任务和轮询结束后才进入阶段 12。

## 阶段 1 · 登录和创建本轮根

使用支持原生进度的终端时，核对较慢的文本命令会显示忙碌状态，传输总量已知时更新为整批百分比。任务结束后指示消失。短命令无需显示。协议与中断清理使用[离线用例](offline.md#终端原生进度)验证。

文本登录成功后核对实际配置路径与唯一一条成功提示。扫码登录时确认二维码完整、说明可见，收到扫码通知后二维码收起并提示手机确认。请勿录屏、截图或归档含二维码的终端输出。检查终端布局时使用[离线虚构会话](offline.md#配置和认证)。

扫码后稍等再确认。对照 `event=qr_poll state=scanned` 与 `event=qr_prompt state=scanned` 的时间，后者只出现一次。直接确认时允许跳过这两个事件，`state=confirmed` 应带 `scan_observed=false`。两种情况下均应先收起二维码，`event=qr_prompt state=confirmed` 切换到验证提示，校验结束后 `state=cleared` 清除临时内容。校验根目录时每页 10 条，按实际分页数核对 `/file/list` 次数。

若 `/user/thirdlogin` 偶发超时或断连，核对 `event=qr_retry` 后沿用同一二维码，取公钥仅一次。一次查询最多重试 3 次，收到有效扫码状态后重置次数。将恢复的超时和最终登录失败分开记录。故障注入只在离线用例中执行。

在 Windows 上从 Codex 打开传统控制台扫码时，检查子进程是否继承了自动化环境的 `NO_COLOR=1` 和 `TERM=dumb`。任一项都可能关闭二维码所需的黑白配色。若这两项来自自动化环境，在扫码窗口的 `.cmd` 脚本中、调用日志运行器之前执行以下两行。仅调整本次扫码子进程，保留用户明确指定的无颜色设置。仅用于 1.2。

```bat
set "NO_COLOR="
if /i "%TERM%"=="dumb" set "TERM="
```

`REPO` 指向发起测试的仓库根目录，`BIN` 指向待测二进制，两者均使用已核对的绝对路径。需要构建时运行 `cargo build --locked --release`。Windows 使用 Git Bash，执行 `export MSYS_NO_PATHCONV=1`，云端路径用 `/`，`REPO` 和 `BIN` 用 `cygpath -am` 转成 `C:/...` 形式。

```bash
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
cd "$LOCAL/work"
c139() {
    local options=()
    local limits=() limit
    read -r -a limits <<< "${REQUEST_LIMITS:-}"
    for limit in "${limits[@]}"; do
        options+=(--request-limit "$limit")
    done
    env HOME="$LOCAL/home" XDG_CONFIG_HOME="$LOCAL/home/.config" USERPROFILE="$LOCAL/home" \
        node "$REQUEST_LOGS" run --directory "$LOG_DIR" --bin "$BIN" --config "$CONFIG" \
        --case "${CASE_ID:?请登记用例编号}" --purpose "${PURPOSE:-case}" \
        --expected-exit "${EXPECTED_EXIT:-0}" "${options[@]}" -- "$@"
}
check_root() {
    env HOME="$LOCAL/home" XDG_CONFIG_HOME="$LOCAL/home/.config" USERPROFILE="$LOCAL/home" \
        node "$REQUEST_LOGS" check-root --directory "$LOG_DIR" --bin "$BIN" --config "$CONFIG" \
        --case "${CASE_ID:?请登记用例编号}" --name "${CLOUD#/}" --expect "$1"
}
```

`check_root absent` 和 `check_root present` 每次只读核对根目录直属条目。运行器逐页调用 `ls --format json -p N -s 100 /`，按 `poll` 归档每次请求，不保存其他条目的名称。返回 0 表示完整列表符合预期，1 表示状态相反，2 表示无法确认（如重名文件、缺页、跨页重复、总数变化或读取失败）。根目录有多页时，每次 CLI 调用都会重新统计全部分页，按实际请求量安排轮询。不得凭第一页、读取失败或空输出认定目录消失。

| 用例 | 操作与预期 |
| --- | --- |
| 1.1 | 使用上面的独立配置和子进程用户目录。默认下载在临时工作目录中验证。无法确认平台默认配置目录已隔离时，把查找回退用例交给离线测试。 |
| 1.2 | 按用户选择登录。扫码时在交互终端执行 `CASE_ID=1.2 c139 login qrcode`，等待用户扫码确认。使用 Token 时关闭 shell 命令跟踪，将用户提供的测试凭据存入 `TOKEN`，可使用带 `Basic ` 前缀的完整值，然后执行 `CASE_ID=1.2 c139 login --token "$TOKEN"`。登录时获取个人云路由并只读检查根目录列表，成功后原子保存配置。 |
| 1.3 | 非个人云配置的拒绝在[离线用例](offline.md#命令参数和存储类型)中验证。 |
| 1.4 | 配置选择、失败登录、续期写回和并发保存在[离线用例](offline.md#配置和认证)中验证。 |
| 1.5 | `CASE_ID=1.5 check_root absent` 连续两次返回 0 才执行一次 `CASE_ID=1.5 c139 mkdir "$CLOUD"`。查重返回非零时停止创建。创建成功后轮询 `CASE_ID=1.5 check_root present` 并登记归属。 |
| 1.6 | `c139 ls "$CLOUD" -o "$LOCAL/logs/empty-root.json"` 返回 0，`total=0`、`items=[]`。 |
| 1.7 | [离线登录回归](offline.md#配置和认证)用虚构 Token 验证 JSON 和 NDJSON。真实配置只登录一次。 |

### 1.8 · 账号云空间（只读）

单测容量时使用独立配置和本轮日志目录，完成 1.1、按需执行 1.2 后直接查询，无需创建或清理云端目录。用例 1.8.text 让 stdout 连接终端，核对框内首行显示 🧑 和当前登录用户名，手机号中间四位为星号，下一行的进度条表示已使用容量占比。总容量为零时不画进度条。核对日志并按 12.4、12.5 收尾。

```bash
export REQUEST_LIMITS="/user/status/query=1 /user/disk/quota/detail=1 /file/list=0"
CASE_ID=1.8.text c139 quota
CASE_ID=1.8.json c139 quota --format json
CASE_ID=1.8.ndjson c139 --format ndjson quota
unset REQUEST_LIMITS
```

三次均返回 0。进度条下方显示 `已使用…GB` 和总量。总容量超过 1 TB 时显示 `总量…TB`，否则显示 `总量…GB`。标签、数值和单位之间没有空格。按 1024 进制换算并与 JSON 字节数核对。总容量为零时使用率为“不可用”。JSON 只有一行，三个非负整数字段满足 `totalBytes = usedBytes + freeBytes`，按 MiB 换算成字节。NDJSON 依次为 `command_started`、`result`、`command_finished`，中间事件的 `result` 使用相同结构。每次独立进程各请求一次账号状态与容量详情，不列目录。凭据续期单独统计。日志不含账号标识或凭据。

## 判断操作结果

- 参数解析错误返回 2。配置、同步扫描和执行失败通常返回 1。`sync` 参数错误返回 2，包括扫描本地源后才能判定的单文件 `--delete` 和无源文件的 `--verify --delete`。见[同步退出码与事件](offline.md#同步和清理)。失败用例还要核对错误原因和前后状态，网络错误不能作为拒绝用例通过的证据。
- 用 `ls -R -o` 核对路径与类型。递归 JSON 不含内容哈希。下载到此前不存在的核验路径，再比对相对路径、空目录、大小和 SHA-256。清单放在被扫描目录外。单文件直接比较 SHA-256。
- 表中的「不变」表示重新取得源和目标的清单并比较，忽略修改时间等易变化的字段。确认对象消失时，检查仍存在的父目录的成功列表。
- 写操作只提交一次。命令内的任务查询结束后，验收阶段独立检查目录和文件。默认使用单调时钟，最多 120 秒、每 2 秒只读复查一次，上限 60 次。较大的夹具可提前登记更长的有限上限。连续两次符合预期才通过，失败后的「不变」也一样。超时记录为失败或结果不明，暂停依赖的写操作。
- 本轮子树外只允许登录校验和对本轮 UUID 的根目录查重、收尾确认。发现共享状态冲突或来源不明的对象时暂停相关阶段。

```bash
node "$TOOL" manifest "$LOCAL/downloads/actual-tree" --output "$LOCAL/manifests/actual-tree.json"
node "$TOOL" compare "$LOCAL/manifests/tree.json" "$LOCAL/manifests/actual-tree.json"
```

## 日志收集与分析

用例表里的 `c139` 命令继承当前用例的 `CASE_ID`。被测命令登记 `PURPOSE=case`，准备、轮询、核验和清理分别登记 `PURPOSE=setup/poll/verify/cleanup`。例如，用来测试分页的 `ls` 是被测命令，用来确认上传结果的 `ls` 是核验。预期失败的命令登记 `EXPECTED_EXIT`，例如 `CASE_ID=2.6 EXPECTED_EXIT=1 c139 ls "$CLOUD/s02/not-created"`。自定义运行器也调用 `node request_logs.mjs run`，使用同一个 `LOG_DIR`。运行器登记用例、用途、命令名、退出码和请求预算，保留 CLI 的 stdout 和 stderr。

调试构建默认写入工作目录的 `logs/`。手动运行可用 `--log-file ./logs/` 自动建目录并生成新文件。运行器显式指定 `--log-file` 覆盖默认值，在本轮的 `$REPO/logs/cloud139-e2e-*` 中为每条命令分配独立的 `cmd-*/cli.log`，便于按调用统计。传输和同步夹具放在临时工作目录，目录列表等命令输出可保存在 `$LOCAL/logs`。

对 [10.2、10.9、10.12](mutations.md) 的 `PURPOSE=case` 回收命令，运行器将匹配本次目标的成功行写入 `cmd-*/invocation.json` 的 `rm_stdout`，汇总后也可在 `analysis.json` 的 `invocations` 中核对。分析结果中的 `missing_rm_stdout` 表示缺少成功行，`unexpected_rm_stdout` 表示内容不符。两者均需核查，不能仅凭退出码 0 判定回收成功。其他命令不额外采集终端输出。

根据用例的路径层级、分页和实际读写步骤预先登记请求上限。包装器通过 `REQUEST_LIMITS` 接收以空格分隔的 `ENDPOINT=N` 或 `PHASE:ENDPOINT=N`。例如，`execute:/file/list=0` 限制未变化校验的执行阶段，`/file/batchCopy=1` 限制一次批量复制的写请求。命令内部的 `/task/get` 属于只读查询，计入被测命令的请求量，单独统计，不能计入批量写请求次数。自定义运行器可重复传 `--request-limit`。

等所有阶段的 CLI 调用结束，包括清理与最后一次轮询，再运行汇总脚本。

```bash
node "$REQUEST_LOGS" analyze --directory "$LOG_DIR"
```

脚本将全部命令日志写入 `combined.log`，并在 `analysis.json` 中只分析 `PURPOSE=case`。报告前核对台账和日志覆盖。对每条被测命令，优先核对各端点的请求总数与预算，检查逐文件重复列举、重复写入和异常重试。没有预设预算时，按用例的目录分页、路径解析和写入前后复核逐项解释请求。将预期拒绝、已恢复的重试和异常分开。P95 和每秒峰值辅助定位，服务端限流以 HTTP 429 等实际证据确认。

交互服务的列表请求按开始事件上的 phase 和 direction 分组。request_dropped 表示本地提前结束等待，须结合会话退出或取消操作核对，不能据此判断远端写入结果。强杀进程时可能缺少结束事件。

报告写明本轮日志目录、日志覆盖、发现及判定依据。脱敏后的 `combined.log` 和 `analysis.json` 保留在本轮日志目录，归档前检查凭据或签名链接。

## 耗时对照

- 两轮固定待测提交、二进制、用例范围、夹具和验证规则，分别分配新的 UUID 根和临时目录。构建和预检单独计时。整轮从初始化开始计到清理与归档结束，离线测试的排程保持相同。
- 计时写入独立的 `.log`，并行任务每次追加一条完整 JSON。每个阶段、用例、轮询和 CLI 调用记录同一步骤 ID 的 UTC 开始、结束时间，结束时另记单调时钟耗时、结果和适用的退出码。发布前检查计时日志不含凭据、签名链接和原始登录参数。
- 对照两轮各阶段与整轮耗时、用例结果、各用途的 CLI 调用量、实际限流和清理结果。比较整轮实际耗时，并行阶段的耗时之和用于排查各阶段工作量。

## 阶段 12 · 清理和报告

| 用例 | 操作与预期 |
| --- | --- |
| 12.1 | 清理代理对照台账和创建证据重新列出本轮子树，审核在途任务。发现外来对象或归属不明时暂停相关清理并报告。 |
| 12.2 | 用户未限制清理且已确认本轮根归属时，执行一次 `c139 rm -r --yes "$CLOUD"`。 |
| 12.3 | 只读轮询 `CASE_ID=12.3 check_root absent`，连续两次返回 0 才确认清理成功。1 表示仍存在，2 表示状态不明，均重置连续计数。超时记录残留或状态不明，不重复删除。 |
| 12.4 | 完成整轮日志合并与分析，保留脱敏证据，核对临时根归属后清理其中的配置、锁、夹具和下载。 |
| 12.5 | 比对工作区前后状态。遇到来源不明的改动，保留并报告。 |

报告列出测试提交、实际用例和退出码、内容证据、轮询耗时、支持范围、部分失败、残留与清理结果。离线测试和文档核对的结果单独说明。

## 交互模式

真实交互场景按[交互验收矩阵](interactive.md)取用已授权用例。阶段 1 完成独立账号配置和远端子树后再启动服务。阶段 12 清理前先停用本轮规则，回收本轮专用服务，核对在途操作及实际落点。
