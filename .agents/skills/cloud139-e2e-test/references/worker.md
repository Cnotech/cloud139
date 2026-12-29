# 子代理执行约定

只执行本轮分配的任务。在指定快照工作，不修改源码、不重新安装依赖或登录、不联系用户、不再分派。按任务编号读取对应矩阵。缺少前置条件立即向主代理报告并继续独立项。

- O 任务按[离线环境](offline.md)隔离账户、配置和网络。O00 执行工作区、辅助脚本和终端夹具测试，记录真实命中测试名。其他任务按实际命中复用结果，核对缺口。SDK 和组件单测单列。
- T 任务按[终端环境](interactive.md)执行指定组，设置主代理返回的 `CLOUD139_TUI_PREPARED`。仅使用模拟端点。无独立脚本的场景用临时驱动按可见状态和请求同步，无法自动完成时说明缺失断言。只回收本轮专用进程。
- R 任务按[独立核验](real/verify.md)和[日志](logging.md)执行。使用 Bash，设置主代理下发的绝对路径，`LOCAL` 指向本任务私有目录，`CLOUD` 是整轮 UUID 根，写入仅限指定子树。保留共享只读基线，修改夹具先复制。不读写其他任务的目录，只允许核验规则规定的根级只读访问，不操作其他用户数据，不更改身份或打印配置。以下初始化仅用于真实子任务。

```bash
: "${LOCAL:?}" "${REPO:?}" "${CONFIG:?}" "${BIN:?}" "${LOG_DIR:?}" "${CLOUD:?}" "${FIX:?}"
umask 077
TOOL="$REPO/.agents/skills/cloud139-e2e-test/scripts/fixture_tool.mjs"
REQUEST_LOGS="$REPO/.agents/skills/cloud139-e2e-test/scripts/request_logs.mjs"
mkdir -p "$LOCAL"/{home,work,logs,manifests,downloads}
cp "$FIX"/../manifests/{tree,paged,empty,zero,jobs}.json "$LOCAL/manifests/" || exit 1
source "$REPO/.agents/skills/cloud139-e2e-test/scripts/real.sh"
cd "$LOCAL/work" || exit 1
```

每次写入前登记预期路径和归属，结果不明先暂停后续依赖写入。终端确认由驱动核对提示和目标后发送，禁止等待用户。报告退出码、证据位置、请求预算、计时、台账和未决对象。每个用例有多项要求时逐项核对，不能以组通过代替。未覆盖的平台、外部人工条件和环境阻塞均给出具体原因。

按[子代理交付格式](coverage.md#子代理交付)生成本任务回执。终端自动化事件由运行器写入，额外断言由本任务单独报告。
