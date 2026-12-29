# 真实交互回归

完整回归在 1.2、1.5、1.6 成功后默认执行三项。主代理已说明启动时的必要只读访问。仅复用本轮 CONFIG，禁止再次登录、切换账号或要求用户按键。若用户禁止读取根列表则尊重限制，按实际影响登记阻塞。

## 隔离和只读入口

1. 依照[子代理约定](../worker.md)登记并创建 `$CLOUD/s-tui/{download,upload,sync}` 三个新目录，使用 `PURPOSE=setup` 和对应 CASE_ID。逐个用 `c139 ls` 确认无同名对象、错误类型和外来条目。下载目录只放下表指定的文件。每例使用单独的本地空工作目录、home、state、日志和下载路径，不使用符号链接。
2. 用主代理的正式 BIN 和 `interactive --config "$CONFIG"` 自动启动专用服务。配置必须是本轮新建的绝对路径。子进程仅继承必要的系统路径和语言设置，显式设置 HOME、USERPROFILE、XDG_STATE_HOME、XDG_DATA_HOME、XDG_CONFIG_HOME 到该例私有目录。禁止传入离线模拟变量。macOS 状态目录为 `$HOME/Library/Application Support/cloud139`，Linux 为 `$XDG_STATE_HOME/cloud139`。Windows 使用已隔离的测试用户及其实际 LocalAppData，不能仅凭环境变量推断隔离成功。启动前确认状态目录不存在，启动后检查其中仅有本例的 instances 子目录、单个实例、发现记录和任务库。无法隔离时禁止提交。
3. 使用 180×36 中文终端，保留默认边框。允许客户端自动加载根目录首屏、查询账号状态和容量，以及服务为解析本轮路径所需的根级列表请求。不滚动浏览根列表、不搜索全盘、不进回收站，不选取或打开任何无关条目。禁止保存根屏、录屏、trace、原始响应或其他对象名称。错误时只登记失败阶段及脱敏原因。
4. 在临时 Node 驱动中按绝对路径导入 [terminal](../../scripts/tui/session.mjs) 和 [previewRunOperation](../../scripts/tui/real-entry.mjs)。参考[离线入口测试](../../scripts/tui/real-entry.test.mjs)的按键和断言，真实运行不调用 fixture、offlineBinary、runCase 或 mock。为每次调用创建 `fx = {cwd, env, logs}`，logs 在私有临时目录。按下列顺序执行，外层用 try/finally 负责退出和关闭终端。

```js
const ui = terminal(fx, 'real.tui.' + name, 'client', 0, [180, 36]);
await ui.run(bin, ['interactive', '--config', config]);
// 先核验本例状态目录、实例和服务归属，再导航到本轮子树。
const target = await previewRunOperation(ui.term, cloud, name);
```

入口等待根首屏后按 e 输入精确路径。先检查完整标题、条目数和指定内容，再进入预览。弹窗可能省略长路径前缀，结合已核对的完整标题、来源名称和目标后缀判断。超时、弹窗异常、路径或数量不符时不发送确认键，禁止回退到根目录试写。以实际证据区分产品失败和环境阻塞。

## 确认与核验

按以下顺序逐项执行。每项核对 target、预览中的新增范围、无冲突和完整台账，确认一致后由驱动执行一次 `await ui.term.press('y')`。等待回执及任务完成，按[独立核验](verify.md)在新路径交叉检查。不得把取消预览、模拟服务或 CLI 直接写入当作真实交互通过。

| 用例及 name | 准备与预览 | 完成证据 |
| --- | --- | --- |
| real.tui.download · download | 复制 `$FIX/tree/root.txt` 为 seed.txt，用 c139 upload 放到 download 下。cwd 中建空目录 download-out。驱动选中 seed.txt、按 d 选择该目录，预览下载一项 | 下载完成，download-out 只有 seed.txt，SHA-256 与夹具相同，云端源不变 |
| real.tui.upload · upload | 将不同内容的夹具复制为 cwd 下的 submit.txt。驱动按 u 选择单文件，预览上传一项到空的 upload | 核对任务和刷新后的列表，递归列举只有 submit.txt，下载到独立验收目录，比对字节数及 SHA-256 |
| real.tui.sync · sync | 将 `$FIX/stability/ready.txt` 保留时间复制到 cwd 下的 sync-input/ready.txt，确认早于默认 60 秒稳定期。驱动按 3、n、u，选择 sync-input 和当前云端 sync，预览新增一项 | 规则方向为本地到云端，首轮成功后核对同步日志、基线、两端清单及回读 SHA-256。进入本轮规则详情按 p 暂停，确认已暂停，再按界面提示删除本轮规则并核对两端文件保留 |

每例完成或中途失败时先处理本轮规则与在途任务。等待界面稳定后退出本轮客户端，核对退出码、发现记录已撤销且服务已停，再关闭驱动。保留客户端和服务端的脱敏请求计数、扫描结果、所选路径、预览和完成断言及哈希证据，原始日志只在私有目录中处理。验证命令使用同一 CASE_ID 和 `PURPOSE=verify`。向主代理交付真实结果、对象归属和清理状态。仍有写入风险时禁止放行阶段 12。
