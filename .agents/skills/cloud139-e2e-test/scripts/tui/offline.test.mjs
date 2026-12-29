import assert from 'node:assert/strict';
import { existsSync, mkdirSync, readFileSync, readdirSync, realpathSync, writeFileSync } from 'node:fs';
import { join, resolve } from 'node:path';
import { fileURLToPath } from 'node:url';
import test, { before } from 'node:test';
import { createConnection, createServer } from 'node:net';
import { build, fixture, headless, pipe } from './fixture.mjs';
import { until } from './mock.mjs';
import { see, terminal } from './session.mjs';

const root = process.env.CLOUD139_TEST_WORKSPACE
  ?? fileURLToPath(new URL('../../../../../', import.meta.url));
let bin;
before(() => { bin = build(resolve(root)); });

// 只导出指定离线场景的终端字符，不记录输入事件和启动参数。
async function frame(term, name) {
  const text = (await term.state()).text;
  const dir = process.env.CLOUD139_TUI_FRAMES;
  if (dir) {
    mkdirSync(dir, { recursive: true });
    writeFileSync(join(dir, name + '.txt'), text + '\n');
  }
  return text;
}

async function runCase(t, options, work) {
  const fx = await fixture(options);
  const terminals = [];
  function session(...args) {
    const result = terminal(fx, ...args);
    terminals.push(result);
    return result;
  }
  try {
    await work(fx, session);
  } catch (error) {
    fx.preserve = true;
    throw error;
  } finally {
    for (const term of terminals.reverse()) await term.close();
    await fx.close();
  }
}

test('CLEAN.recovery 损坏的配置和任务库不阻碍独立恢复，默认保留配置', async t => {
  await runCase(t, { config: 'broken' }, async (fx, session) => {
    const root = join(fx.state, 'cloud139', 'instances');
    const dir = join(root, '0'.repeat(64));
    mkdirSync(dir, { recursive: true });
    writeFileSync(join(dir, 'tasks.sqlite3'), 'not a database');
    writeFileSync(join(dir, 'discovery.json'), '{');
    const user = join(fx.home, '.config', 'cloud139');
    mkdirSync(user, { recursive: true });
    const other = join(user, 'cloud139rc.toml');
    writeFileSync(other, 'old format');
    fx.env.TOKIO_WORKER_THREADS = '0';
    const ui = session('CLEAN.recovery', 'client', 0, [80, 24]);
    const { term } = ui;
    await ui.run(bin, ['clean']);
    await see(term, '已选择 1 项');
    await see(term, '用户目录配置');
    await see(term, '当前目录配置');
    await frame(term, 'clean-select');
    await term.press('F9');
    await see(term, '将永久删除 1 项');
    await frame(term, 'clean-confirm');
    await term.press('Enter');
    await see(term, '已选择 1 项');
    await term.press('F9');
    await see(term, '将永久删除 1 项');
    await term.press('y');
    await ui.waitExit();
    assert.equal(existsSync(root), false);
    assert.equal(readFileSync(fx.config, 'utf8'), '[');
    assert.equal(readFileSync(other, 'utf8'), 'old format');
    assert.equal(existsSync(ui.log), false);
    assert.equal(existsSync(join(fx.cwd, 'logs')), false);
    assert.deepEqual(fx.mock.requests, []);
  });
});

test('CLEAN.select 默认不选配置，取消无写入，明确选择后可同时删除两份配置', async t => {
  await runCase(t, { config: 'broken' }, async (fx, session) => {
    const user = join(fx.home, '.config', 'cloud139');
    mkdirSync(user, { recursive: true });
    const other = join(user, 'cloud139rc.toml');
    writeFileSync(other, '');
    const ui = session('CLEAN.cancel');
    await ui.run(bin, ['clean']);
    await see(ui.term, '请选择要清理的内容');
    assert.doesNotMatch((await ui.term.state()).text, /已选择 0 项|预计释放 0 B/);
    await ui.term.press('Space', 'Down', 'Space');
    await see(ui.term, '已选择 2 项');
    await ui.term.press('Escape');
    await ui.waitExit();
    assert.ok(existsSync(other) && existsSync(fx.config));
    const next = session('CLEAN.select');
    await next.run(bin, ['clean']);
    await see(next.term, '请选择要清理的内容');
    await next.term.press('Space', 'Down', 'Space', 'F9');
    await see(next.term, '将永久删除 2 项');
    await next.term.press('y');
    await next.waitExit();
    assert.ok(!existsSync(other) && !existsSync(fx.config));
    assert.deepEqual(readdirSync(fx.state), []);
    assert.deepEqual(fx.mock.requests, []);
  });
});

test('CLEAN.narrow 窄屏询问默认拒绝，保留配置', async t => {
  await runCase(t, { config: 'broken' }, async (fx, session) => {
    const ui = session('CLEAN.narrow', 'client', 0, [45, 12]);
    await ui.run(bin, ['clean']);
    await see(ui.term, '选择此项');
    await ui.term.press('y', 'Enter');
    await see(ui.term, '确认清理');
    await ui.term.press('Enter');
    await ui.waitExit();
    assert.equal(readFileSync(fx.config, 'utf8'), '[');
  });
});

test('CLEAN.busy 运行中的服务及其登录文件受保护，停止后可清理旧版库并重启', async t => {
  await runCase(t, {}, async (fx, session) => {
    const service = await headless(bin, fx);
    const root = join(fx.state, 'cloud139', 'instances');
    const db = join(root, readdirSync(root)[0], 'tasks.sqlite3');
    const config = readFileSync(fx.config);
    const busy = session('CLEAN.busy', 'client', 1);
    await busy.run(bin, ['clean']);
    await busy.waitExit();
    assert.match((await busy.term.state()).text, /使用中/);
    assert.deepEqual(readFileSync(fx.config), config);
    assert.equal(existsSync(db), true);
    await service.process.stop();
    const bytes = readFileSync(db);
    assert.equal(bytes.toString('ascii', 0, 15), 'SQLite format 3');
    bytes.writeUInt32BE(9999, 60);
    writeFileSync(db, bytes);
    const ui = session('CLEAN.old');
    await ui.run(bin, ['clean']);
    await see(ui.term, '已选择 1 项');
    await ui.term.press('F9');
    await see(ui.term, '将永久删除 1 项');
    await ui.term.press('y');
    await ui.waitExit();
    assert.equal(existsSync(root), false);
    assert.deepEqual(readFileSync(fx.config), config);
    await headless(bin, fx);
    assert.equal(existsSync(db), true);
  });
});

test('CLEAN.partial 确认后配置被替换则保留新文件，其他已确认项继续清理', async t => {
  await runCase(t, { config: 'broken' }, async (fx, session) => {
    const user = join(fx.home, '.config', 'cloud139');
    mkdirSync(user, { recursive: true });
    const other = join(user, 'cloud139rc.toml');
    writeFileSync(other, 'invalid');
    const ui = session('CLEAN.partial', 'client', 1);
    await ui.run(bin, ['clean']);
    await see(ui.term, '请选择要清理的内容');
    assert.doesNotMatch((await ui.term.state()).text, /已选择 0 项|预计释放 0 B/);
    await ui.term.press('Space', 'Down', 'Space', 'F9');
    await see(ui.term, '将永久删除 2 项');
    writeFileSync(fx.config, 'new config');
    await ui.term.press('y');
    await ui.waitExit();
    assert.match((await ui.term.state()).text, /部分完成/);
    assert.equal(readFileSync(fx.config, 'utf8'), 'new config');
    assert.equal(existsSync(other), false);
  });
});

test('CLEAN.empty 无可清理项直接退出，不创建运行目录和配置', async t => {
  await runCase(t, { config: 'missing' }, async (fx, session) => {
    const ui = session('CLEAN.empty');
    await ui.run(bin, ['clean']);
    await ui.waitExit();
    assert.match((await ui.term.state()).text, /未发现可清理/);
    assert.deepEqual(readdirSync(fx.state), []);
    assert.deepEqual(readdirSync(fx.cwd), []);
  });
});

test('TUI-A01.zero 零参数启动与退出', async t => {
  await runCase(t, {}, async (fx, session) => {
    const ui = session('TUI-A01.zero');
    await ui.run(bin, []);
    await see(ui.term, '项目');
    const logs = join(fx.cwd, 'logs');
    const files = readdirSync(logs);
    assert.equal(files.length, 2);
    const readLog = role => readFileSync(join(logs, files.find(name =>
      name.includes(`-${role}-`) && name.endsWith('.log'))), 'utf8');
    assert.match(readLog('client'), /event=interactive_start role=client/);
    assert.doesNotMatch(readLog('client'), /endpoint=\/file\/list/);
    assert.match(readLog('server'), /event=interactive_start role=server/);
    assert.match(readLog('server'), /endpoint=\/file\/list status=200/);
    await ui.quit();
    assert.equal((await ui.term.state()).text.trim(), '👋 下次见！');
    const root = join(fx.state, 'cloud139');
    assert.deepEqual(readdirSync(root), ['instances']);
    const instances = join(root, 'instances');
    const keys = readdirSync(instances);
    assert.equal(keys.length, 1);
    assert.match(keys[0], /^[0-9a-f]{64}$/);
    await until(() => !existsSync(join(instances, keys[0], 'discovery.json')), '自动服务停止并撤销发现记录');
    for (const name of ['startup.lock', 'instance.lock', 'tasks.sqlite3']) {
      assert.ok(existsSync(join(instances, keys[0], name)), name);
    }
    assert.ok(fx.mock.requests.some(row => row.endpoint === '/file/list'));
    assert.equal(fx.mock.requests.filter(row => row.endpoint === '/tellin/authTokenRefresh.do').length, 0);
  });
});

test('TUI-A01.invalid 重定向和非法结构化输出没有副作用', async t => {
  await runCase(t, {}, async (fx, session) => {
    const log = join(fx.logs, 'invalid.log');
    const invalid = await pipe(bin, fx, ['interactive', '--log-file', log]);
    assert.equal(invalid.code, 2);
    assert.equal(invalid.stdout, '');
    assert.equal(existsSync(log), false);
    assert.equal(existsSync(join(fx.cwd, 'logs')), false);
    const ui = session('TUI-A01.invalid', 'client', 2);
    await ui.run(bin, ['interactive', '--format', 'ndjson']);
    await ui.waitExit();
    assert.deepEqual(fx.mock.requests, []);
    assert.deepEqual(readdirSync(fx.state), []);
  });
});

test('TUI-A10.interrupt 终端缩放与 Ctrl+C', async t => {
  await runCase(t, {}, async (fx, session) => {
    const ui = session('TUI-A10.interrupt', 'client', 130, [80, 24]);
    await ui.run(bin, ['interactive', '-c', fx.config]);
    await see(ui.term, '项目');
    await ui.term.resize(120, 36);
    // 侧栏只在宽屏自动出现，确保缩放重绘已完成。
    await see(ui.term, '>cloud139');
    await see(ui.term, '我的文件');
    // 再次缩放后立即中断，覆盖按键和尺寸变化同时就绪的情况。
    if (process.platform !== 'win32') await ui.term.resize(100, 30);
    await ui.term.press('Ctrl+C');
    await ui.waitExit();
    const { text } = await ui.term.state();
    assert.doesNotMatch(text, /下次见/);
    assert.match(text, /错误 +客户端已被强制退出.*\r?\n.*提示 +后续可按 q 优雅退出/);
    assert.equal(text.match(/客户端已被强制退出/g)?.length, 1);
    assert.equal(text.match(/后续可按 q 优雅退出/g)?.length, 1);
  });
});

// 在独立的本机测试服务和客户端之间暂停回传，逐帧检查等待态，不解析或记录协议内容。
test('TUI-A10.paging 预览、传输追加与筛选使用各自的等待态', async t => {
  await runCase(t, { directoryEntries: 129, holdDownloads: true }, async (fx, session) => {
    const service = await headless(bin, fx);
    const host = '127.0.0.1';
    let upstream;
    const gate = createServer(client => {
      upstream = createConnection({ host, port: Number(service.address.split(':')[1]) });
      client.on('error', () => upstream.destroy());
      upstream.on('error', () => client.destroy());
      client.on('close', () => upstream.destroy());
      client.pipe(upstream).pipe(client);
    });
    t.after(() => { upstream?.destroy(); gate.close(); });
    await new Promise((resolve, reject) => gate.on('error', reject).listen(0, host, resolve));
    const ui = session('TUI-A10.paging');
    const { term } = ui;
    mkdirSync(join(fx.home, '分页下载', '位置标记'), { recursive: true });
    await ui.run(bin, ['interactive', '--connect', host + ':' + gate.address().port, '--token', service.token]);
    await see(term, '项目/');
    await term.press('Home', 'd');
    await see(term, '分页下载');
    await term.getByText('分页下载').click();
    await see(term, '位置标记');
    await term.press('F9');
    await see(term, 'y 开始下载');
    async function waiting(key, message, name) {
      upstream.pause();
      try {
        await term.press(key);
        await see(term, message);
        const text = await frame(term, name);
        assert.doesNotMatch(text, /暂无传输任务|y 开始下载/);
        return text;
      } finally {
        upstream.resume();
      }
    }
    assert.match(await waiting('End', '正在加载更多…', 'preview-paging'), /确认下载/);
    await see(term, 'y 开始下载');
    await term.press('y');
    await until(() => fx.mock.activeDownloads() > 0, '下载正文在途');
    await term.press('2');
    await see(term, '报告-');
    assert.match(await waiting('End', '正在加载更多…', 'transfer-paging'), /报告-/);
    assert.doesNotMatch((await term.state()).text, /第 \d+ 页/);
    await see(term, 'Space 暂停');
    await term.press('Space');
    await see(term, '已提交暂停请求');
    await see(term, 'Space 继续');
    await term.press('Space');
    await see(term, '已提交继续请求');
    await see(term, 'Space 暂停');
    const loading = await waiting('f', '正在加载…', 'transfer-filter');
    assert.doesNotMatch(loading, /报告-/);
    await see(term, '筛选：手动传输');
    await see(term, '报告-');
    await term.press('f');
    await see(term, '筛选：手动上传');
    await see(term, '暂无传输任务');
    assert.doesNotMatch((await term.state()).text, /批量暂停|批量取消/);
    await term.press('f');
    await see(term, '筛选：手动下载');
    await see(term, '报告-');
    await term.press('p');
    await see(term, '已提交暂停请求');
    await ui.quit();
  });
});

test('TUI-A10.feedback 刷新只占消息栏，首屏和搜索在列表中央，选择器错误留在弹窗内', async t => {
  const trashEntries = [{ fileId: 'old', type: 'file', name: '归档.txt', size: 8 }];
  await runCase(t, { listingDelayMs: 950, denyRootOn: [3, 5], trashEntries }, async (fx, session) => {
    const ui = session('TUI-A10.feedback', 'client', 0, [80, 24]);
    const { term } = ui;
    const check = async (name, label, bottom) => {
      await see(term, label);
      const text = await frame(term, name);
      const lines = text.trimEnd().split('\n');
      assert.equal(text.split(label).length, 2, text);
      const y = lines.findIndex(line => line.includes(label));
      assert.ok(bottom ? y === lines.length - 1 && lines[y].indexOf(label) <= 5 : y >= 8 && y <= 15, text);
      return text;
    };
    await ui.run(bin, ['interactive', '-c', fx.config]);
    await check('initial', '正在加载…', false);
    await see(term, '项目/');
    await term.press('Space', 'F5');
    assert.match(await check('refreshing', '正在刷新…', true), /已选 1 项[\s\S]*项目\//);
    await check('refreshed', '已刷新', true);
    await term.press('F5');
    const failed = await check('refresh-error', '刷新失败', true);
    assert.match(failed, /项目\/[\s\S]*Enter 重试[\s\S]*没有访问权限/);
    await term.press('Enter');
    await check('refresh-retry', '已刷新', true);
    await term.press('c');
    await check('picker-loading', '正在加载…', false);
    await check('picker-error', '没有访问权限', false);
    await see(term, 'Enter 重试');
    await term.press('Enter');
    await term.getByText('正在加载…').wait({ state: 'hidden' });
    await term.press('Escape');
    await term.getByText('F9 复制到此处').wait({ state: 'hidden' });
    await term.press('/');
    await see(term, 'F9 搜索');
    await term.type('报告');
    await term.press('F9');
    await check('searching', '正在搜索…', false);
    await see(term, '报告-101.txt');
    await term.press('F5');
    assert.match(await check('search-refresh', '正在刷新…', true), /报告-101.txt/);
    await check('search-refreshed', '已刷新', true);
    await term.press('4');
    await check('trash-loading', '正在加载…', false);
    await see(term, '归档.txt');
    await term.press('F5');
    assert.match(await check('trash-refresh', '正在刷新…', true), /归档.txt/);
    await check('trash-refreshed', '已刷新', true);
    await term.getByText('已刷新').wait({ state: 'hidden', timeout: 5000 });
    await ui.quit();
  });
});

test('TUI-A10.version 每次打开版本更新弹窗才查询，取消、失败和超时均无报错', async t => {
  const first = Promise.withResolvers();
  const second = Promise.withResolvers();
  const slow = Promise.withResolvers();
  const responses = [first.promise, second.promise, null, slow.promise, 403];
  const redirects = [null, slow.promise];
  const options = { latestRelease: () => responses.shift(), releaseRedirect: () => redirects.shift() };
  await runCase(t, options, async (fx, session) => {
    fx.env.GH_TOKEN = 'mock-version-primary';
    fx.env.GITHUB_TOKEN = 'mock-version-secondary';
    const ui = session('TUI-A10.version', 'client', 0, [80, 24]);
    const { term } = ui;
    const checks = () => fx.mock.requests.filter(row => row.endpoint === '/repos/Cnotech/cloud139/releases/latest').length;
    await ui.run(bin, ['interactive', '-c', fx.config]);
    await see(term, '项目/');
    assert.equal(checks(), 0);
    await term.press('5');
    await see(term, '当前版本');
    const current = (await term.state()).text.match(/当前版本 +(v\S+)/)[1];
    const checkVersions = text => {
      for (const label of ['客户端版本', '服务端版本']) {
        assert.equal(text.match(new RegExp(label + ' +(v\\S+)'))?.[1], current);
      }
      assert.doesNotMatch(text, /版本不一致|版本未知|版本较旧/);
    };
    redirects.push(current);
    await term.press('End', 'Up', 'Up');
    await see(term, 'Enter 检查更新');
    assert.equal(checks(), 0);
    await term.press('Enter');
    await see(term, '版本更新');
    await see(term, '正在检查更新…');
    checkVersions((await term.state()).text);
    await until(checks, '首次检查版本');
    await term.press('Escape');
    await term.getByText('版本更新').wait({ state: 'hidden' });
    await see(term, 'Enter 检查更新');
    await term.getByText('当前版本').click();
    await until(() => checks() === 2, '再次检查版本');
    first.resolve('v7.0.0');
    await see(term, '正在检查更新…');
    second.resolve('v7.1.2');
    await see(term, 'v7.1.2');
    assert.match((await term.state()).text, /最新版本 +v7\.1\.2/);
    assert.equal(redirects.length, 3);
    await term.getByText('Esc 关闭').click();
    for (const count of [3, 4]) {
      await see(term, 'Enter 检查更新');
      await term.press('Enter');
      await see(term, '版本更新');
      await until(() => checks() === count, '模拟发布接口故障');
      await term.getByText('正在检查更新…').wait({ state: 'hidden', timeout: 8000 });
      const text = (await term.state()).text;
      checkVersions(text);
      assert.match(text, /版本更新[\s\S]*Esc 关闭/);
      assert.doesNotMatch(text, /最新版本|失败|超时|错误/);
      await term.press('Escape');
    }
    slow.resolve('v7.1.3');
    await see(term, 'Enter 检查更新');
    await term.press('Enter');
    await see(term, '当前已是最新版本');
    const result = (await term.state()).text;
    assert.equal(result.match(/最新版本 +(v\S+)/)[1], current);
    await term.press('Escape');
    await term.getByText('版本更新').wait({ state: 'hidden' });
    await see(term, 'Enter 检查更新');
    await ui.quit();
    assert.equal(checks(), 5);
    assert.equal(redirects.length, 0);
    assert.doesNotMatch(readFileSync(ui.log, 'utf8'), /mock-version-(primary|secondary)/);
  });
});

function checkRows(text, first, second, stride) {
  const rows = text.split('\n');
  const y = rows.findIndex(row => row.includes(first));
  assert.ok(y >= 0 && rows[y + stride]?.includes(second), `${first} 与 ${second} 的起始行应相差 ${stride} 行`);
}

test('TUI-A10.layout 文件页、操作菜单和窄屏导航', async t => {
  await runCase(t, {}, async (fx, session) => {
    const ui = session('TUI-A10.layout');
    const { term } = ui;
    await ui.run(bin, ['interactive', '-c', fx.config]);
    await see(term, '项目');
    await see(term, '名称');
    await see(term, '· 1 项');
    await see(term, '10/100 MB');
    const screen = await frame(term, 'files');
    checkRows(screen, '🧑 mock-user', '10/100 MB', 1);
    assert.doesNotMatch(screen, /已选 0|已加载 1 \/ 1|127\.0\.0\.1|上传 0|下载 0|同步 0/);
    assert.match(screen, /Enter 进入.*Space 勾选.*\/ 搜索.*u 上传.*d 下载.*F5 刷新.*F10 更多.*\? 帮助.*q 退出/);
    await see(term, 'F5 刷新');
    await term.type('?');
    await see(term, '快捷键 · 我的文件');
    await see(term, 'Esc 关闭');
    const help = await frame(term, 'file-shortcuts');
    checkRows(help, '进入操作栏', '勾选多项', 2);
    assert.match(help, /Tab +进入操作栏，← → 选择，Enter 执行/);
    assert.match(help, /Space +勾选多项后按 F10 批量操作/);
    assert.match(help, /e +输入路径跳转到云端目录/);
    assert.doesNotMatch(help, /清除筛选|打开搜索结果所在目录|加载更多|F9/);
    await term.press('Escape');
    await see(term, 'F10 更多');
    assert.doesNotMatch((await term.state()).text, /按 q 退出/);
    await term.press('Escape');
    await see(term, '按 q 退出');
    const hint = await frame(term, 'exit-hint');
    assert.match(hint.trimEnd().split('\n').at(-1), /^ {2}按 q 退出$/);
    await term.getByText('按 q 退出').wait({ state: 'hidden' });
    await term.getByText('F10 更多').click();
    await see(term, '选中目录');
    await see(term, '当前目录');
    const menu = await frame(term, 'menu');
    assert.match(menu, /选中目录[\s\S]*查看详情 +i +│[\s\S]*下载 +d +│[\s\S]*当前目录[\s\S]*新建文件夹[\s\S]*上传/);
    checkRows(menu, '查看详情', '下载', 2);
    checkRows(menu, '新建文件夹', '上传', 2);
    assert.doesNotMatch(menu, /手动输入路径|下载到本地|新建目录/);
    assert.match(menu, /复制路径 +p +│/);
    const checkCopyToast = async name => {
      const label = '已向终端请求复制路径';
      await see(term, label);
      const text = await frame(term, name);
      assert.doesNotMatch(text, /更多操作|Esc 关闭/);
      assert.equal(text.split(label).length, 2);
      assert.match(text.trimEnd().split('\n').at(-1), /^ {2}✓ 已向终端请求复制路径$/);
      await term.getByText(label).wait({ state: 'hidden' });
    };
    await term.press('p');
    await checkCopyToast('directory-copy-toast');
    await term.press('F10');
    await see(term, '选中目录');
    await term.getByText('新建文件夹').click();
    await see(term, '创建位置');
    await term.type('报告');
    await see(term, '完整路径');
    await see(term, '/报告');
    await frame(term, 'mkdir');
    await term.press('Escape');
    await term.getByText('创建位置').wait({ state: 'hidden' });
    await term.press('e');
    await see(term, '跳转到云端目录');
    await term.press('Escape');
    await term.getByText('跳转到云端目录').wait({ state: 'hidden' });
    await term.press('Enter');
    await see(term, '报告-001.txt');
    await see(term, '..  上一级');
    checkRows((await term.state()).text, '报告-001.txt', '报告-002.txt', 2);
    await term.press('5');
    await see(term, '重新登录');
    checkRows((await term.state()).text, '当前版本', '重新登录', 2);
    await term.press('1');
    await see(term, '报告-001.txt');
    await term.press('Home', 'Down', 'Enter');
    await see(term, '文件操作');
    await see(term, '移入回收站');
    checkRows((await term.state()).text, '查看详情', '下载', 2);
    await term.press('i');
    await see(term, '文件详情');
    await see(term, 'Esc 关闭');
    await see(term, 'd 下载');
    await term.press('Escape');
    await term.resize(80, 24);
    await see(term, '← 菜单');
    await see(term, 'Enter 操作');
    checkRows((await term.state()).text, '报告-001.txt', '报告-002.txt', 1);
    await term.press('F10');
    await see(term, '选中文件');
    checkRows((await term.state()).text, '查看详情', '下载', 1);
    await term.getByText('复制路径').click();
    await checkCopyToast('file-copy-toast-80');
    await term.press('m');
    await see(term, 'F9 移动到此处');
    await see(term, '报告-001.txt  ·  /项目');
    assert.doesNotMatch((await term.state()).text, /Enter 进入目录|退格 上一级/);
    await term.press('Escape');
    await term.getByText('F9 移动到此处').wait({ state: 'hidden' });
    await term.press('Left');
    await see(term, '设置');
    await term.getByText('设置').click();
    await see(term, '文件和导航图标');
    await see(term, '已连接');
    await see(term, 'cwd  ›');
    await see(term, '配置文件');
    const settings = await frame(term, 'settings-80');
    checkRows(settings, '当前版本', '重新登录', 1);
    assert.match(settings, /当前版本 +v\d+\.\d+\.\d+ +›/);
    assert.doesNotMatch(settings, /最新版本|检查中|失败|超时/);
    await see(term, '退出');
    mkdirSync(join(fx.cwd, '保存位置', '子目录标记'), { recursive: true });
    await term.press('Down', 'Enter');
    await see(term, '仅更改本次会话的默认下载目录');
    await see(term, '保存位置');
    await see(term, 'F8 输入路径');
    await see(term, 'F9 保存');
    await term.press('F8');
    await see(term, 'F9 定位');
    await term.type('保存位置');
    await term.press('Enter');
    await see(term, '子目录标记');
    await term.press('Escape');
    await term.getByText('仅更改本次会话的默认下载目录').wait({ state: 'hidden' });
    await see(term, 'cwd  ›');
    await term.getByText('下载目录').click();
    await see(term, '保存位置');
    await term.getByText('保存位置').click();
    await see(term, '子目录标记');
    await term.press('F9');
    await see(term, '保存位置  ›');
    await see(term, '已更新本次会话的下载目录');
    await term.getByText('已更新本次会话的下载目录').wait({ state: 'hidden', timeout: 5000 });
    await term.press('End', 'Enter');
    await ui.waitExit();
    assert.equal((await term.state()).text.trim(), '👋 下次见！');
  });
});

test('TUI-A08.layout 同步选择器、预览、列表和详情标出云端路径', async t => {
  await runCase(t, { directoryEntries: 1 }, async (fx, session) => {
    mkdirSync(join(fx.cwd, '同步来源'));
    const ui = session('TUI-A08.layout');
    const { term } = ui;
    await ui.run(bin, ['interactive', '-c', fx.config]);
    await see(term, '项目/');
    await term.press('3', 'n');
    await see(term, '新建单向同步规则');
    await term.press('u');
    await see(term, '选择来源目录');
    await see(term, 'Esc 上一步');
    assert.doesNotMatch((await term.state()).text, /Enter 进入目录|退格 上一级/);
    await term.getByText('Esc 上一步').click();
    await see(term, '新建单向同步规则');
    await see(term, 'Esc 取消');
    await term.press('u');
    await see(term, '选择来源目录');
    await term.getByText('同步来源').click();
    await see(term, '没有子目录');
    await term.press('F9');
    await see(term, '选择云端目录');
    await term.getByText('项目/').click();
    await see(term, 'cloud:/项目');
    await see(term, '没有子目录');
    await term.press('F9');
    await see(term, 'y 立即创建');
    await see(term, 'Esc 上一步');
    await term.press('a');
    await see(term, 'Esc 上一步');
    await see(term, '基本设置');
    await see(term, '运行计划');
    await term.getByText('文件稳定性').click();
    await see(term, '在文件持续一段时间未变更后再同步，');
    await see(term, '以避免将正在写入中不完整的文件同步到云端。');
    await see(term, '✓ 60 秒（推荐）');
    await see(term, '自定义…');
    const stability = await frame(term, 'sync-stability-menu');
    checkRows(stability, '基本设置', '运行计划', 2);
    checkRows(stability, '文件稳定性', '10 秒', 0);
    checkRows(stability, '10 秒', '30 秒', 2);
    checkRows(stability, '10 分钟', '自定义…', 2);
    await term.getByText('30 秒').click();
    await see(term, '✓ 30 秒');
    await see(term, 'F9 立即创建');
    await term.getByText('排除规则').click();
    await see(term, '过滤 macOS 系统文件');
    await see(term, '过滤 Windows 系统文件');
    await term.press('Escape');
    await see(term, 'y 立即创建');
    await see(term, 'cloud:/项目');
    const review = await frame(term, 'sync-review');
    assert.match(review, /源目录没有待传输条目/);
    assert.doesNotMatch(review, /同步来源\/.*跳过/);
    await term.press('y');
    await see(term, '● 运行中');
    await see(term, 'cloud:/项目');
    const sync = await frame(term, 'sync');
    assert.match(sync, /同步来源 → cloud:\/项目/);
    await term.press('Enter');
    await see(term, '云端目录');
    await see(term, 'cloud:/项目');
    await see(term, '文件稳定期 30 秒');
    await frame(term, 'sync-detail');
    await see(term, 'g 立即同步');
    await see(term, 'Del 删除');
    await term.press('e');
    await see(term, '编辑同步规则');
    await term.getByText('运行计划').click();
    await see(term, '✓ 每 15 分钟');
    await term.getByText('每 5 分钟').click();
    await see(term, '✓ 每 5 分钟');
    await term.press('Escape');
    await term.getByText('编辑同步规则').wait({ state: 'hidden' });
    await see(term, '每 15 分钟');
    await term.press('p');
    await see(term, '已暂停同步');
    await see(term, '○ 已暂停');
    await see(term, 'p 恢复');
    await term.getByText('e 编辑').click();
    await see(term, '编辑同步规则');
    await term.getByText('运行计划').click();
    await see(term, '✓ 每 15 分钟');
    await term.getByText('每 5 分钟').click();
    await see(term, '✓ 每 5 分钟');
    await term.getByText('文件稳定性').click();
    await see(term, '✓ 30 秒');
    await term.getByText('10 秒').click();
    await see(term, '✓ 10 秒');
    await see(term, '60 秒（推荐）');
    await see(term, '在文件持续一段时间未变更后再同步，');
    await see(term, '以避免将正在写入中不完整的文件同步到云端。');
    await see(term, 'F9 保存');
    const edited = await frame(term, 'sync-edit');
    checkRows(edited, '文件稳定性', '排除规则', 2);
    checkRows(edited, '文件稳定性', '10 秒', 0);
    checkRows(edited, '30 秒', '60 秒（推荐）', 2);
    await term.press('F9');
    await see(term, '已保存同步规则');
    await see(term, '文件稳定期 10 秒');
    await see(term, '每 5 分钟');
    await see(term, 'p 恢复');
    await term.press('p');
    await see(term, '已恢复同步');
    await see(term, '● 运行中');
    await see(term, 'p 暂停');
    await term.press('i');
    await see(term, '同步日志');
    await see(term, '最近成功');
    await term.press('b');
    await see(term, '同步来源 规则');
    await term.press('3', '2');
    await term.getByText('同步来源 规则').wait({ state: 'hidden' });
    await term.press('q');
    await see(term, '以下同步任务正在运行中：');
    await see(term, 'y 确认退出');
    assert.doesNotMatch((await term.state()).text, /进行中 0 项|排队 0 项|已暂停 0 项|服务端|会话|127\.0\.0\.1/);
    await term.press('y');
    await ui.waitExit();
    assert.ok(fx.mock.requests.every(row => ['/user/status/query', '/user/disk/quota/detail', '/file/list'].includes(row.endpoint)));
  });
});

test('TUI-A08.stability 未稳定的来源暂缓，日志与规则筛选列出同一文件', async t => {
  await runCase(t, { directoryEntries: 1 }, async (fx, session) => {
    mkdirSync(join(fx.cwd, '写入中'));
    writeFileSync(join(fx.cwd, '写入中', '记录.txt'), 'new');
    const ui = session('TUI-A08.stability', 'client', 0, [80, 24]);
    const { term } = ui;
    await ui.run(bin, ['interactive', '-c', fx.config]);
    await see(term, '项目/');
    await term.press('3', 'n');
    await see(term, '新建单向同步规则');
    await term.press('u');
    await see(term, '选择来源目录');
    await term.getByText('写入中').click();
    await see(term, '没有子目录');
    await term.press('F9');
    await see(term, '选择云端目录');
    await term.getByText('项目/').click();
    await see(term, 'cloud:/项目');
    await see(term, '没有子目录');
    await term.press('F9');
    await see(term, '暂缓 1');
    await see(term, '等待文件稳定');
    assert.doesNotMatch(await frame(term, 'sync-deferred'), /新增 0|替换 0|冲突 0|跳过 0|预计 0 B/);
    await term.press('y');
    await see(term, '● 运行中');
    await term.press('Enter');
    await see(term, '文件稳定期 60 秒');
    await term.press('i');
    await see(term, '暂缓 1 项');
    await see(term, '最早还需稳定');
    await see(term, '暂无待处理项');
    await frame(term, 'sync-delay-log');
    await term.press('b');
    await see(term, '写入中 规则');
    await see(term, '记录.txt');
    await see(term, '暂缓');
    assert.doesNotMatch((await term.state()).text, /\[同步\]/);
    await term.press('Escape');
    await see(term, '[同步] 记录.txt');
    await term.press('Home', 'Enter');
    await see(term, 's 同步规则');
    assert.match(await frame(term, 'sync-task'), /同步规则 +写入中/);
    await term.press('s');
    await see(term, '● 运行中');
    await term.press('q');
    await see(term, '以下同步任务正在运行中：');
    await see(term, 'y 确认退出');
    assert.doesNotMatch((await term.state()).text, /进行中 0 项|排队 0 项|已暂停 0 项|服务端|会话|127\.0\.0\.1/);
    await see(term, '• 写入中');
    await see(term, '退出后，自动同步将暂停');
    await frame(term, 'sync-exit');
    await term.press('y');
    await ui.waitExit();
    assert.ok(fx.mock.requests.every(row => ['/user/status/query', '/user/disk/quota/detail', '/file/list'].includes(row.endpoint)));
  });
});

for (const partial of [false, true]) {
  const name = partial ? 'TUI-A09.partial' : 'TUI-A09.purge';
  test(name + ' 永久删除受理后关闭弹窗，后台查看结果，传输页无记录', async t => {
    const trashEntries = [
      { fileId: 'old', name: '归档.txt', type: 'file', size: 8 },
      { fileId: 'draft', name: '草稿.txt', type: 'file', size: 9 },
    ];
    await runCase(t, { trashEntries, holdPurge: true }, async (fx, session) => {
      const ui = session(name, 'client', 0, [80, 24]);
      const { term } = ui;
      await ui.run(bin, ['interactive', '-c', fx.config]);
      await see(term, '项目');
      await term.press('4');
      await see(term, '归档.txt');
      await term.press('Home', 'Space', 'Down', 'Space', 'Delete');
      await see(term, 'y 确认删除');
      await term.press('y');
      await until(() => fx.mock.requests.some(row => row.endpoint === '/task/get'), '核实永久删除结果');
      await see(term, '正在永久删除');
      const pending = await frame(term, 'purging');
      assert.match(pending, /正在永久删除…\s+0 \/ 2 项/);
      assert.doesNotMatch(pending, /已提交永久删除|确认删除|删除后无法恢复/);
      await term.press('2');
      await see(term, '暂无传输任务');
      await term.getByText('正在永久删除').click();
      await see(term, 'Enter 详情');
      assert.doesNotMatch((await term.state()).text, /移除记录|清除已结束/);
      await term.press('Escape');
      await term.getByText('Enter 详情').wait({ state: 'hidden' });
      await term.press('4');
      await see(term, '回收站 · 2 项');
      fx.mock.releasePurge(partial ? 'draft' : undefined);
      if (partial) {
        await see(term, '成功 1 项，失败 1 项');
        await see(term, '回收站 · 1 项');
        await term.press('F8', 'Enter');
        await see(term, '后台操作详情');
        await see(term, '草稿.txt · 失败');
        assert.doesNotMatch((await term.state()).text, /重新查询|重试/);
        await term.press('Escape');
        await see(term, 'Del 移除记录');
        await term.press('Delete');
        await see(term, '暂无后台操作');
        await term.press('Escape');
        await term.getByText('暂无后台操作').wait({ state: 'hidden' });
      } else {
        await see(term, '已永久删除 2 项');
        await see(term, '回收站为空');
      }
      await term.press('2');
      await see(term, '暂无传输任务');
      assert.equal(fx.mock.requests.filter(row => row.endpoint === '/file/batchDelete').length, 1);
      await ui.quit();
    });
  });
}

test('TUI-A09.mixed 暂缓删除时提交新建目录，两条独立进度和合并通知', async t => {
  const trashEntries = [{ fileId: 'old', name: '归档.txt', type: 'file', size: 8 }];
  await runCase(t, { trashEntries, holdPurge: true, allowMkdir: true }, async (fx, session) => {
    const ui = session('TUI-A09.mixed');
    const { term } = ui;
    await ui.run(bin, ['interactive', '-c', fx.config]);
    await see(term, '项目');
    await term.press('4');
    await see(term, '归档.txt');
    await term.press('Delete');
    await see(term, 'y 确认删除');
    await term.press('y');
    await until(() => fx.mock.requests.some(row => row.endpoint === '/task/get'), '等待结果查询');
    await see(term, '正在永久删除');
    await term.press('1', 'n');
    await see(term, '目录名称');
    await term.type('文稿');
    await term.press('Enter');
    await see(term, '另有 1 个后台操作');
    await term.press('F8');
    await see(term, '等待中');
    await see(term, '新建文件夹');
    await see(term, '永久删除');
    await term.press('Escape');
    fx.mock.releasePurge();
    await see(term, '已完成 2 个后台操作');
    await see(term, '文稿');
    await term.press('F8', 'c');
    await see(term, '暂无后台操作');
    await term.press('Escape');
    await term.getByText('暂无后台操作').wait({ state: 'hidden' });
    await term.press('2');
    await see(term, '暂无传输任务');
    assert.equal(fx.mock.requests.filter(row => row.endpoint === '/file/create').length, 1);
    assert.equal(fx.mock.requests.filter(row => row.endpoint === '/file/batchDelete').length, 1);
    await ui.quit();
  });
});

test('TUI-A09.layout 回收站详情和删除风险位于清单前，取消不写入', async t => {
  const trashEntries = [
    { fileId: 'old-file', name: '预算表.xlsx', type: 'file', size: 88064, remainingTime: 1 },
    { fileId: 'old-dir', name: '旧版海报', type: 'folder', remainingTime: 8 },
  ];
  await runCase(t, { trashEntries }, async (fx, session) => {
    const ui = session('TUI-A09.layout', 'client', 0, [80, 24]);
    const { term } = ui;
    await ui.run(bin, ['interactive', '-c', fx.config]);
    await see(term, '项目');
    await term.press('4');
    await see(term, '预算表.xlsx');
    await see(term, '旧版海报');
    const trash = await frame(term, 'trash-80');
    assert.match(trash, /回收站 · 2 项/);
    assert.doesNotMatch(trash, /到期后永久删除/);
    assert.equal(trash.split('预算表.xlsx').length, 2);
    if (trash.indexOf('旧版海报') < trash.indexOf('预算表.xlsx')) await term.press('Down');
    await term.press('Enter');
    await see(term, '剩余 1 天，到期后永久删除');
    await frame(term, 'trash-info');
    await term.press('Delete');
    await see(term, 'y 确认删除');
    const single = await frame(term, 'delete-file');
    assert.match(single, /将永久删除 1 个文件[\s\S]*删除后无法恢复[\s\S]*预算表.xlsx/);
    assert.doesNotMatch(single, /全部子项|Space|跳过/);
    await term.press('Enter');
    await term.getByText('y 确认删除').wait({ state: 'hidden' });
    await term.press('Home', 'Space', 'Down', 'Space', 'Delete');
    await see(term, 'y 确认删除');
    const mixed = await frame(term, 'delete-folder');
    assert.match(mixed, /将永久删除 1 个目录和 1 个文件[\s\S]*包含目录下的全部子项，删除后无法恢复。[\s\S]*预算表.xlsx/);
    assert.doesNotMatch(mixed, /Space|跳过/);
    await term.press('Space', 'Down');
    await see(term, '将永久删除 1 个目录和 1 个文件');
    assert.doesNotMatch((await term.state()).text, /跳过/);
    await term.press('Escape');
    await term.getByText('y 确认删除').wait({ state: 'hidden' });
    await term.press('r');
    await see(term, 'y 确认还原');
    const restore = await frame(term, 'restore');
    assert.match(restore, /将还原 1 个目录和 1 个文件/);
    assert.doesNotMatch(restore, /Space|跳过/);
    await term.press('Space', 'Down');
    await see(term, '将还原 1 个目录和 1 个文件');
    assert.doesNotMatch((await term.state()).text, /跳过/);
    await term.press('Escape');
    await term.getByText('y 确认还原').wait({ state: 'hidden' });
    await ui.quit();
    assert.ok(!fx.mock.requests.some(row => row.endpoint.startsWith('/recyclebin/') && row.endpoint !== '/recyclebin/list'));
  });
});

test('TUI-A05.dialogs 目录重名可修改，单次创建，回收核实期间不能确认', async t => {
  await runCase(t, { allowMkdir: true, listingDelayMs: 300 }, async (fx, session) => {
    const ui = session('TUI-A05.dialogs');
    const { term } = ui;
    await ui.run(bin, ['interactive', '-c', fx.config]);
    await see(term, '项目');
    await term.press('n');
    await see(term, '目录名称');
    await term.type('项目');
    await term.press('F9');
    await see(term, '正在核实目标名称');
    await see(term, '目标已存在');
    await see(term, '目录名称');
    await term.type('资料');
    await term.press('Enter');
    await see(term, '正在核实目标名称');
    await term.getByText('目录名称').wait({ state: 'hidden' });
    await see(term, '项目资料/');
    assert.equal(fx.mock.requests.filter(row => row.endpoint === '/file/create').length, 1);
    await term.press('Home', 'Delete');
    await see(term, '正在核实云端条目');
    await term.press('Enter', 'Delete', 'y');
    await see(term, 'y 确认移入');
    assert.doesNotMatch(await frame(term, 'remove'), /Space|跳过/);
    await term.press('Space');
    await see(term, '将移入 1 个目录');
    await term.press('Enter');
    await term.getByText('移入回收站').wait({ state: 'hidden' });
    await ui.quit();
    assert.equal(fx.mock.requests.filter(row => row.endpoint === '/recyclebin/batchTrash').length, 0);
  });
});

test('TUI-A05.mkdir 中文目录支持 Tab，拒绝时保留名称，临时读取失败后只创建一次', async t => {
  await runCase(t, { nestedMkdir: true }, async (fx, session) => {
    const log = join(fx.logs, 'mkdir.log');
    const service = await headless(bin, fx, ['--log-file', log]);
    const ui = session('TUI-A05.mkdir');
    const { term } = ui;
    const creates = () => fx.mock.requests.filter(r => r.endpoint === '/file/create');
    await ui.run(bin, ['interactive', '--connect', service.address, '--token', service.token]);
    await see(term, '新建的/');
    await term.press('Enter');
    await see(term, '目录为空');
    await term.press('n');
    await see(term, '目录名称');
    await term.type('你是一个');
    await term.press('Tab', 'Enter');
    await term.getByText('目录名称').wait({ state: 'hidden' });
    assert.equal(creates().length, 0);
    await term.press('n');
    await see(term, '目录名称');
    await term.type('你是一个');
    await term.press('Tab', 'Tab', 'Enter');
    await see(term, '没有访问权限');
    await see(term, '你是一个');
    assert.equal(creates().length, 0);
    assert.deepEqual(fx.mock.requests.filter(r => r.endpoint === '/file/list').map(r => r.parent),
      ['/', 'new-dir', '/', 'new-dir']);
    await term.press('Enter');
    await see(term, '正在核实目标名称');
    await see(term, '你是一个/');
    assert.deepEqual(creates().map(r => r.parent), ['new-dir']);
    const diagnostics = readFileSync(log, 'utf8').split('\n')
      .filter(line => /event=(metadata|directory)_read_failed/.test(line));
    assert.equal(diagnostics.length, 3);
    assert.match(diagnostics[0], /view=mkdir .*kind=forbidden status=403 .*retry=false/);
    assert.match(diagnostics[1], /event=metadata_read_failed .*code=04000015 .*retry=true/);
    assert.match(diagnostics[2], /view=mkdir .*by_id=true .*code=04000015 .*retry=true/);
    assert.doesNotMatch(diagnostics.join('\n'), /模拟|新建的|你是一个|new-dir/);
    await ui.quit();
  });
});

test('TUI-A05.rename 保存一次即提交，云端完成后自动刷新', async t => {
  await runCase(t, { holdRename: true }, async (fx, session) => {
    const ui = session('TUI-A05.rename');
    const { term } = ui;
    await ui.run(bin, ['interactive', '-c', fx.config]);
    await see(term, '项目');
    await term.press('Enter');
    await see(term, '报告-001.txt');
    await term.press('Home', 'Down', 'F2');
    await see(term, '新名称');
    await term.press('Ctrl+U');
    await term.type('季报.txt');
    await term.press('Enter');
    const writes = () => fx.mock.requests.filter(row => row.endpoint === '/file/update');
    await until(() => writes().length, '重命名请求');
    // 首次浏览和源身份复核各读一页，随后扫描三页排查同名。
    assert.deepEqual(fx.mock.cursors(), ['', '', '', 'page-2', 'page-3']);
    await see(term, '正在重命名');
    await term.getByText('新名称').wait({ state: 'hidden' });
    await see(term, '报告-001.txt');
    await term.getByText('季报.txt').wait({ state: 'hidden' });
    fx.mock.releaseRename();
    await see(term, '季报.txt');
    await term.getByText('报告-001.txt').wait({ state: 'hidden' });
    await ui.quit();
    assert.equal(writes().length, 1);
    // 重命名回执已包含实际路径，只需刷新当前列表一次。
    assert.deepEqual(fx.mock.cursors().slice(5), ['']);
  });
});

test('TUI-A01.connect 显式连接和错误令牌', async t => {
  await runCase(t, {}, async (fx, session) => {
    const config = join(fx.home, 'service.toml');
    writeFileSync(config, readFileSync(fx.config));
    const service = await headless(bin, { ...fx, config }, ['--log-file', join(fx.logs, 'headless.log')]);
    await until(() => fx.mock.requests.some(row => row.endpoint === '/user/status/query'), '账号校验');
    const denied = session('TUI-A01.connect.denied', 'client', 1);
    await denied.run(bin, ['interactive', '--connect', service.address, '--token', 'wrong-token']);
    await denied.waitExit();
    const ui = session('TUI-A01.connect');
    await ui.run(bin, ['interactive', '--connect', service.address, '--token', service.token]);
    await see(ui.term, '项目');
    await ui.term.resize(180, 30);
    await ui.term.press('5');
    await see(ui.term, fx.home + '  ›');
    await see(ui.term, '配置文件');
    await see(ui.term, realpathSync(config));
    if (process.platform === 'win32') {
      assert.doesNotMatch(await ui.term.text(), /\\\\\?\\[A-Za-z]:\\/);
    }
    await ui.term.getByText('退出').click();
    await see(ui.term, '仅退出客户端');
    await ui.term.press('Enter');
    await ui.waitExit();
    assert.equal(service.process.child.exitCode, null);
  });
});

test('TUI-A01.reconnect 断线期间保留文件，在左下角持续提示，恢复后自动清除', async t => {
  await runCase(t, {}, async (fx, session) => {
    const service = await headless(bin, fx);
    const ui = session('TUI-A01.reconnect');
    const { term } = ui;
    await ui.run(bin, ['interactive', '--connect', service.address, '--token', service.token]);
    await see(term, '项目/');
    // 正常停服会通知客户端退出，通过中断本测试独占的模拟服务验证意外断线。
    service.process.child.kill('SIGKILL');
    await service.process.completed;
    await see(term, '连接已断开');
    const lost = await frame(term, 'disconnected');
    assert.match(lost.trimEnd().split('\n').at(-1), /连接已断开/);
    assert.match(lost, /项目\//);
    assert.doesNotMatch(lost, /F10 更多|u 上传/);
    await see(term, '重连失败');
    await headless(bin, fx, ['--port', service.address.split(':')[1], '--token', service.token]);
    await see(term, '已重新连接');
    await see(term, '项目/');
    await frame(term, 'reconnected');
    await term.getByText('已重新连接').wait({ state: 'hidden', timeout: 5000 });
    await ui.quit();
  });
});

test('TUI-A01.shutdown 显式连接默认只退出客户端，二次确认后结束全部会话', async t => {
  await runCase(t, {}, async (fx, session) => {
    const service = await headless(bin, fx);
    const args = ['interactive', '--connect', service.address, '--token', service.token];
    const local = session('TUI-A01.shutdown.local');
    await local.run(bin, ['interactive', '-c', fx.config]);
    await see(local.term, '项目/');
    const first = session('TUI-A01.shutdown.first');
    await first.run(bin, args);
    await see(first.term, '项目/');
    await first.quit();
    assert.equal((await first.term.state()).text.trim(), '👋 下次见！');
    assert.equal(service.process.child.exitCode, null);
    const second = session('TUI-A01.shutdown.second');
    await second.run(bin, args);
    const { term } = second;
    await see(term, '项目/');
    await term.press('q');
    await see(term, '仅退出客户端');
    await frame(term, 'quit');
    await term.press('Right', 'Enter');
    await see(term, '当前服务端的所有会话都会断开');
    await frame(term, 'stop');
    await term.press('Enter');
    await see(term, '选择退出范围');
    await term.press('Escape');
    await term.getByText('选择退出范围').wait({ state: 'hidden' });
    assert.doesNotMatch((await term.state()).text, /下次见/);
    assert.equal(service.process.child.exitCode, null);
    await term.press('q');
    await see(term, 's 同时退出服务端');
    await term.press('s');
    await see(term, '当前服务端的所有会话都会断开');
    await term.press('y');
    await second.waitExit();
    await local.waitExit();
    assert.equal((await term.state()).text.trim(), '👋 下次见！');
    assert.doesNotMatch((await local.term.state()).text, /下次见/);
    await until(() => service.process.child.exitCode !== null, '服务退出');
    const result = await service.process.completed;
    assert.equal(result.code, 0);
    assert.ok(result.stdout.trimEnd() === 'cloud139 interactive --connect ' + service.address
      + ' --token ' + service.token, '重定向的标准输出只保留连接命令');
  });
});

test('TUI-A06.done 从已完成详情仅移除一条记录并保留两端文件', async t => {
  await runCase(t, { holdDownloads: true }, async (fx, session) => {
    const destination = join(fx.cwd, '完成目录');
    mkdirSync(join(destination, '位置标记'), { recursive: true });
    const ui = session('TUI-A06.done');
    const { term } = ui;
    await ui.run(bin, ['interactive', '-c', fx.config]);
    await see(term, '项目');
    await term.press('Enter');
    await see(term, '报告-002.txt');
    await term.press('Home', 'Down', 'Space', 'Down', 'Space');
    await see(term, '已选 2');
    await term.press('d');
    await term.getByText('完成目录').click();
    await see(term, '位置标记');
    await term.press('F9');
    await see(term, '确认下载');
    await see(term, '下载 2 项 · 预计');
    const preview = await frame(term, 'download-multiple');
    assert.doesNotMatch(preview, /Space (跳过|切换冲突处理)/);
    assert.match(preview, /报告-001\.txt.*新增/);
    assert.match(preview, /报告-002\.txt.*新增/);
    await term.press('Right', 'Space', 'Enter');
    await see(term, '已提交 2 个下载任务');
    await until(() => fx.mock.activeDownloads() === 2, '两条下载正文在途');
    await term.press('2');
    await see(term, '进行中  2');
    await see(term, '并行任务数');
    const arrows = text => text.split('\n').filter(row => /↓.*报告-00[12]/.test(row))
      .map(row => row.slice(row.lastIndexOf('│', row.lastIndexOf('↓'))));
    for (const [cols, rows] of [[100, 30], [80, 24], [120, 36]]) {
      if (cols !== 100) await term.resize(cols, rows);
      await see(term, cols === 80 ? 'm 菜单' : '>cloud139');
      await term.press('Home');
      await until(async () => arrows((await term.state()).text)[0]?.includes('›'), '焦点在第一行');
      const before = arrows(await frame(term, 'transfers-' + cols));
      assert.equal(before.length, 2);
      assert.equal(before[0].indexOf('↓'), before[1].indexOf('↓'));
      await term.press('Down');
      await until(async () => arrows((await term.state()).text)[1]?.includes('›'), '焦点在第二行');
      const after = arrows(await frame(term, 'transfers-' + cols + '-down'));
      assert.deepEqual(after.map(row => row.indexOf('↓')), before.map(row => row.indexOf('↓')));
    }
    fx.mock.releaseDownloads();
    await see(term, '已完成  2');
    await term.press('Home', 'Enter');
    await see(term, '目标目录');
    await see(term, '100%');
    await see(term, 'Del 移除记录');
    assert.equal(await term.getByText('i 记录').count(), 0);
    assert.doesNotMatch((await term.state()).text, /复制路径|管理同批任务|F10 更多/);
    const names = ['报告-001.txt', '报告-002.txt'];
    const chosen = await term.getByText('/项目/' + names[0]).count() ? 0 : 1;
    await see(term, '/项目/' + names[chosen]);
    await term.press('c', 'b');
    const detail = await frame(term, 'completed-task');
    assert.match(detail, /│  (?:📝 )?报告-00[12]\.txt +8 B  │/);
    assert.match(detail, /下载到本地 +100%  │/);
    assert.match(detail, /│  \[={54}\]  │/);
    assert.doesNotMatch(detail, /已传输|传输速度|复制路径|传输批次/);
    await see(term, '任务详情');
    await term.press('Delete');
    await see(term, '仅移除记录');
    await term.press('Delete', 'Enter');
    await term.getByText('仅移除记录').wait({ state: 'hidden' });
    await see(term, '已完成  2');
    await term.press('Enter');
    await see(term, 'Del 移除记录');
    await term.press('Delete');
    await see(term, '仅移除记录');
    const requests = fx.mock.requests.length;
    await see(term, 'y 移除');
    await term.press('y');
    await see(term, '已完成  1');
    await see(term, '已移除任务记录');
    await see(term, names[1 - chosen]);
    assert.equal(await term.getByText(names[chosen]).count(), 0);
    await term.press('Enter');
    await see(term, 'Del 移除记录');
    assert.equal(await term.getByText('管理同批任务').count(), 0);
    await term.press('Escape');
    await term.getByText('任务详情').wait({ state: 'hidden' });
    await term.press('c');
    await see(term, 'y 清除');
    await term.press('y');
    await see(term, '已清除已完成记录');
    for (const name of names) assert.equal(readFileSync(join(destination, name), 'utf8'), '12345678');
    assert.equal(fx.mock.requests.length, requests);
    await ui.quit();
    const details = readFileSync(ui.log, 'utf8').split('\n').filter(line => line.includes('event=task_detail '));
    assert.equal(details.length, 3);
    for (const line of details) {
      assert.match(line, /task_id=[0-9a-f-]{36} job_id=[0-9a-f-]{36} status=Done .*attempt=1 receipts=\d+/);
      assert.doesNotMatch(line, /报告-|完成目录|项目/);
    }
  });
});

test('TUI-A07.quit 离开时收尾当前列表请求，其他终端仍可连接', async t => {
  await runCase(t, { listingDelayMs: 1500 }, async (fx, session) => {
    const log = join(fx.logs, 'service.log');
    const service = await headless(bin, fx, ['--log-file', log]);
    const args = ['interactive', '--connect', service.address, '--token', service.token];
    const first = session('TUI-A07.quit');
    await first.run(bin, args);
    await until(() => fx.mock.requests.some(row => row.endpoint === '/file/list'), '收到列表请求');
    await first.quit();
    const lines = readFileSync(log, 'utf8').split('\n').filter(line => line.includes('endpoint=/file/list'));
    assert.equal(lines.length, 2);
    const id = /event=http_request_start request_id=(\d+) /.exec(lines[0])?.[1];
    assert.ok(id);
    assert.ok(lines[1].includes(`event=http_request_end request_id=${id} `));
    assert.match(lines[1], /status=- .*outcome=dropped$/);
    const second = session('TUI-A07.reconnect');
    await second.run(bin, args);
    await see(second.term, '项目');
    await second.quit();
    assert.equal(service.process.child.exitCode, null);
    if (process.platform !== 'win32') {
      const stopped = await service.process.stop();
      assert.equal(stopped.code, 0);
      assert.equal(stopped.signal, null);
      const finished = readFileSync(log, 'utf8').split('\n').filter(line => line.includes('endpoint=/file/list'));
      assert.equal(finished.length, 4);
      assert.match(finished[3], /status=200 .*outcome=ok$/);
    }
  });
});

test('TUI-A07.destination 下载到配置所在目录时只允许安全落点', async t => {
  const name = 'xaizaizhijia.png';
  const rootEntries = [
    { fileId: 'report-1', name: 'cloud139rc.toml', type: 'file', size: 8 },
    { fileId: 'report-2', name, type: 'file', size: 8 },
  ];
  await runCase(t, { holdDownloads: true, rootEntries }, async (fx, session) => {
    const ui = session('TUI-A07.destination');
    const { term } = ui;
    const links = () => fx.mock.requests.filter(r => r.endpoint === '/file/getDownloadUrl');
    const config = readFileSync(fx.config);
    mkdirSync(join(fx.cwd, '位置标记'));
    await ui.run(bin, ['interactive', '-c', fx.config]);
    await see(term, name);
    await term.press('Home', 'd');
    await see(term, '位置标记');
    await term.press('F9');
    await see(term, '不能选择账号配置');
    assert.equal(links().length, 0);
    await term.press('Escape');
    await term.getByText('预览下载').wait({ state: 'hidden' });
    await term.press('End', 'd');
    await see(term, '位置标记');
    await term.press('F9');
    await see(term, '确认下载');
    await term.press('y');
    await until(() => fx.mock.activeDownloads() === 1, '图片开始下载');
    fx.mock.releaseDownloads();
    const file = join(fx.cwd, name);
    await until(() => existsSync(file), '图片保存到配置所在目录');
    assert.equal(readFileSync(file, 'utf8'), '12345678');
    assert.equal(links().length, 1);
    assert.ok(config.equals(readFileSync(fx.config)), '账号配置应保持原样');
    // 落盘时客户端可能还没收到完成事件，等待任务结束再退出。
    await term.press('2');
    await see(term, '已完成  1');
    await ui.quit();
  });
});

test('TUI-A07.transfer 显式连接仅退出客户端与直接中断都保留已接收的下载', async t => {
  await runCase(t, { holdDownloads: true }, async (fx, session) => {
    const destination = join(fx.home, '后台下载');
    mkdirSync(join(destination, '位置标记'), { recursive: true });
    const service = await headless(bin, fx, ['--log-file', join(fx.logs, 'transfer.log')]);
    const ui = session('TUI-A07.transfer');
    const args = ['interactive', '--connect', service.address, '--token', service.token];
    await ui.run(bin, args);
    await see(ui.term, '项目');
    await ui.term.press('Enter');
    await see(ui.term, '报告-001.txt');
    await ui.term.press('Home', 'Down', 'd');
    await see(ui.term, '后台下载');
    await see(ui.term, '..  上一级');
    await ui.term.getByText('后台下载').click();
    await see(ui.term, '位置标记');
    await ui.term.getByText('正在加载…').wait({ state: 'hidden' });
    await ui.term.press('F9');
    await see(ui.term, '确认下载');
    await see(ui.term, 'y 开始下载');
    await see(ui.term, '下载 1 项 · 预计');
    const preview = await frame(ui.term, 'download-single');
    assert.match(preview, /来源\s+\/项目/);
    assert.match(preview, /下载到.*后台下载/);
    assert.match(preview, /报告-001\.txt\s+新增/);
    assert.doesNotMatch(preview, /Space (跳过|切换冲突处理)/);
    await ui.term.press('F9', 'Space');
    await see(ui.term, 'y 开始下载');
    await ui.term.press('y');
    await until(() => fx.mock.activeDownloads() === 1, '下载正文在途');
    await ui.term.press('2');
    await see(ui.term, '进行中');
    await ui.term.press('Enter');
    await see(ui.term, '任务详情');
    await see(ui.term, 'p 暂停');
    await see(ui.term, '已传输 4 B · 50%');
    const task = await frame(ui.term, 'task');
    assert.match(task, /报告-001\.txt +8 B  │/);
    assert.match(task, /下载到服务主机 +已传输 4 B · 50%  │/);
    assert.match(task, /│  \[={26}>-{27}\]  │/);
    assert.match(task, /传输速度.*剩余/);
    await see(ui.term, 'Del 取消任务');
    await see(ui.term, '目标目录');
    assert.doesNotMatch((await ui.term.state()).text, /i 记录|有回执步骤|管理同批任务/);
    await ui.term.press('Escape');
    await ui.term.getByText('任务详情').wait({ state: 'hidden' });
    await ui.term.press('q');
    await see(ui.term, '进行中 1 项');
    await ui.term.press('Escape');
    await ui.term.getByText('选择退出范围').wait({ state: 'hidden' });
    await ui.term.press('q');
    await see(ui.term, '仅退出客户端');
    await ui.term.press('Enter');
    await ui.waitExit();
    assert.equal(fx.mock.activeDownloads(), 1);
    const next = session('TUI-A07.transfer.interrupt', 'client', 130);
    await next.run(bin, args);
    await see(next.term, '项目');
    await next.term.press('Ctrl+C');
    await next.waitExit();
    assert.equal(fx.mock.activeDownloads(), 1);
    // Unix 正常停机时允许已接收的下载在期限内发布。
    const stopping = process.platform === 'win32' ? null : service.process.stop();
    fx.mock.releaseDownloads();
    if (stopping) assert.equal((await stopping).code, 0);
    const file = join(destination, '报告-001.txt');
    await until(() => existsSync(file), '离开后下载完成');
    assert.equal(readFileSync(file, 'utf8'), '12345678');
    assert.equal(fx.mock.requests.filter(row => row.endpoint === '/file/getDownloadUrl').length, 1);
  });
});

test('TUI-A07.shutdown 自动连接退出时等待在途下载收尾', async t => {
  await runCase(t, { holdDownloads: true }, async (fx, session) => {
    const service = await headless(bin, fx);
    const ui = session('TUI-A07.shutdown');
    const { term } = ui;
    mkdirSync(join(fx.cwd, '位置标记'));
    await ui.run(bin, ['interactive', '-c', fx.config]);
    await see(term, '项目/');
    await term.press('Enter');
    await see(term, '报告-001.txt');
    await term.press('Home', 'Down', 'd');
    await see(term, '位置标记');
    await term.press('F9');
    await see(term, '确认下载');
    await term.press('y');
    await until(() => fx.mock.activeDownloads() === 1, '下载正文在途');
    await term.press('2');
    await see(term, '进行中');
    await term.press('q');
    await see(term, '进行中 1 项');
    await term.press('Enter');
    await term.getByText('确认退出').wait({ state: 'hidden' });
    assert.equal(service.process.child.exitCode, null);
    await term.press('q');
    await see(term, '退出后，未完成的传输将暂停');
    assert.doesNotMatch((await term.state()).text, /服务端|会话/);
    await term.press('y');
    await ui.waitExit();
    fx.mock.releaseDownloads();
    await until(() => service.process.child.exitCode !== null, '在途下载收尾后退出');
    assert.equal((await service.process.completed).code, 0);
    assert.equal(readFileSync(join(fx.cwd, '报告-001.txt'), 'utf8'), '12345678');
  });
});

test('TUI-A11.ready 终端启动提示与可复制命令', async t => {
  await runCase(t, {}, async (fx, session) => {
    const token = '11111111-2222-4333-8444-555555555555';
    for (const cols of [120, 80]) {
      if (cols === 80) Object.assign(fx.env, { NO_EMOJI: '1', NO_COLOR: '1' });
      const ui = session('TUI-A11.ready', 'server', 130, [cols, 24]);
      await ui.run(bin, ['interactive', '--server', '-c', fx.config, '--token', token]);
      await see(ui.term, '555555555555');
      const { text } = await ui.term.state();
      const address = text.match(/已启动，正在监听 (127\.0\.0\.1:\d+)/)?.[1];
      assert.ok(address && !address.endsWith(':0'));
      const rows = text.split(/\r?\n/);
      const listen = rows.findIndex(row => row.includes('已启动，正在监听'));
      assert.ok(rows[listen + 1].includes('当前客户端会话数：0'));
      assert.match(rows[listen + 2], /^[│ ]*$/);
      assert.ok(rows[listen + 3].includes('执行以下命令连接：'));
      assert.ok(rows[listen + 4].includes('cloud139 interactive --connect'));
      const command = 'cloud139 interactive --connect ' + address + ' --token ' + token;
      assert.equal(text.replace(/\r?\n/g, '').split(command).length, 2);
      if (cols === 120) {
        assert.ok(text.includes('╭─ ✅ Cloud139 服务端已启动'));
        assert.ok(rows[listen].includes('📡 已启动，正在监听 ' + address));
        assert.ok(rows[listen + 1].includes('👥 当前客户端会话数：0'));
        assert.ok(text.includes('💻 执行以下命令连接：'));
        assert.ok(text.includes('▎ ' + command));
        assert.ok(text.includes('╰─'));
      } else {
        assert.ok(text.includes('Cloud139 服务端已启动'));
        assert.doesNotMatch(text, /╭|▎|✅|📡|👥|💻/);
      }
      await ui.term.press('Ctrl+C');
      await ui.waitExit();
      const finalText = (await ui.term.state()).text;
      assert.ok(finalText.includes('服务已中断'));
      assert.ok(!/服务端已被客户端主动关闭|后续可按 q 优雅退出/.test(finalText));
      assert.ok(!readFileSync(ui.log, 'utf8').includes(token));
    }
  });
});

test('TUI-A11.sessions 服务面板原位更新已认证会话数并适应宽度变化', async t => {
  await runCase(t, {}, async (fx, session) => {
    const server = session('TUI-A11.sessions.server', 'server', 130, [120, 24]);
    const token = '11111111-2222-4333-8444-555555555555';
    await server.run(bin, ['interactive', '--server', '-c', fx.config, '--token', token]);
    const { term } = server;
    await see(term, '当前客户端会话数：0');
    const address = (await term.state()).text.match(/正在监听 (127\.0\.0\.1:\d+)/)?.[1];
    assert.ok(address);
    const args = ['interactive', '--connect', address, '--token', token];
    const check = async (count, framed) => {
      await see(term, '当前客户端会话数：' + count);
      const text = (await term.state()).text;
      assert.equal(text.split('当前客户端会话数').length, 2);
      assert.equal(text.includes('╭─'), framed);
      assert.equal(text.replace(/\r?\n/g, '').split('cloud139 ' + args.join(' ')).length, 2);
    };
    const first = session('TUI-A11.sessions.first');
    const second = session('TUI-A11.sessions.second');
    await first.run(bin, args);
    await see(first.term, '项目/');
    await check(1, true);
    await second.run(bin, args);
    await see(second.term, '项目/');
    await check(2, true);
    await term.resize(80, 24);
    await term.getByText('▎').wait({ state: 'hidden' });
    await check(2, false);
    await first.quit();
    await check(1, false);
    await term.resize(120, 24);
    await see(term, '▎');
    await check(1, true);
    await second.quit();
    await check(0, true);
    await term.press('Ctrl+C');
    await server.waitExit();
    assert.ok(!readFileSync(server.log, 'utf8').includes(token));
  });
});

test('TUI-A11.short 低矮终端在连接命令下单独更新会话数', async t => {
  await runCase(t, {}, async (fx, session) => {
    const server = session('TUI-A11.short.server', 'server', 130, [80, 7]);
    const token = 'offline-short';
    await server.run(bin, ['interactive', '--server', '-c', fx.config, '--token', token]);
    const { term } = server;
    await see(term, '当前客户端会话数：0');
    const address = (await term.state()).text.match(/--connect (127\.0\.0\.1:\d+)/)?.[1];
    assert.ok(address);
    const client = session('TUI-A11.short.client');
    const args = ['interactive', '--connect', address, '--token', token];
    await client.run(bin, args);
    await see(client.term, '项目/');
    await see(term, '当前客户端会话数：1');
    const text = (await term.state()).text;
    const command = 'cloud139 ' + args.join(' ');
    assert.equal(text.split(command).length, 2);
    assert.ok(text.indexOf(command) < text.indexOf('当前客户端会话数'));
    await client.quit();
    await see(term, '当前客户端会话数：0');
    await term.press('Ctrl+C');
    await server.waitExit();
    assert.ok(!readFileSync(server.log, 'utf8').includes(token));
  });
});

test('TUI-A11.shutdown 服务端仅在客户端确认停服后提示一次', async t => {
  await runCase(t, {}, async (fx, session) => {
    const server = session('TUI-A11.shutdown.server', 'server');
    const token = 'shutdown-fixture';
    await server.run(bin, ['interactive', '--server', '-c', fx.config, '--token', token]);
    await see(server.term, token);
    const address = (await server.term.state()).text.match(/正在监听 (127\.0\.0\.1:\d+)/)?.[1];
    assert.ok(address);
    const args = ['interactive', '--connect', address, '--token', token];
    fx.env.NO_EMOJI = '1';
    const first = session('TUI-A11.shutdown.first');
    await first.run(bin, args);
    await see(first.term, '项目/');
    await first.quit();
    assert.equal((await first.term.state()).text.trim(), '下次见！');
    await see(server.term, '当前客户端会话数：0');
    const notice = '服务端已被客户端主动关闭';
    assert.ok(!(await server.term.state()).text.includes(notice));
    const second = session('TUI-A11.shutdown.second');
    await second.run(bin, args);
    await see(second.term, '项目/');
    await second.term.press('q');
    await see(second.term, 's 同时退出服务端');
    await second.term.press('s');
    await see(second.term, '当前服务端的所有会话都会断开');
    await second.term.press('y');
    await second.waitExit();
    await server.waitExit();
    const { text } = await server.term.state();
    assert.ok(text.includes('👋 ' + notice));
    assert.equal(text.split(notice).length, 2);
  });
});

test('TUI-A11.server 默认无头监听与端口占用', async t => {
  await runCase(t, {}, async (fx) => {
    const first = await headless(bin, fx);
    const port = first.address.split(':')[1];
    assert.match(first.token, /^[0-9a-f]{8}-[0-9a-f]{4}-4[0-9a-f]{3}-[89ab][0-9a-f]{3}-[0-9a-f]{12}$/);
    const busy = await pipe(bin, fx, ['interactive', '--server', '-c', join(fx.cwd, 'other.toml'),
      '--port', port, '--token', 'requested-token']);
    assert.equal(busy.code, 1);
    assert.equal(busy.stdout, '');
    await first.process.stop();
    const second = await headless(bin, fx, ['--port', port, '--token', 'requested-token']);
    assert.equal(second.address, first.address);
    assert.equal(second.token, 'requested-token');
    assert.equal(second.process.stdout().trimEnd(), 'cloud139 interactive --connect '
      + first.address + ' --token requested-token');
  });
});

for (const format of ['json', 'ndjson']) {
  test(`1.7.${format} 虚构 Token 登录只保存本轮配置并输出登录结果`, async t => {
    await runCase(t, { config: 'missing' }, async fx => {
      const credential = Buffer.from('pc:mock-user:a|b|c|4102444800000').toString('base64');
      const token = format === 'json' ? credential : 'Basic ' + credential;
      const log = join(fx.logs, 'login.log');
      const result = await pipe(bin, fx, [
        'login', '--token', token, '--format', format, '-c', fx.config, '--log-file', log,
      ]);
      assert.equal(result.code, 0);
      const lines = result.stdout.trimEnd().split('\n').map(line => JSON.parse(line));
      const expected = { status: 'saved', config_path: fx.config };
      if (format === 'json') assert.deepEqual(lines, [expected]);
      else {
        assert.deepEqual(lines.map(row => row.event), ['command_started', 'result', 'command_finished']);
        assert.deepEqual(lines[1].result, expected);
        assert.equal(lines[2].exit_code, 0);
      }
      const config = readFileSync(fx.config, 'utf8');
      assert.ok(config.includes(credential) && config.includes(fx.mock.origin));
      assert.deepEqual(fx.mock.requests.map(row => row.endpoint), ['/user/route/qryRoutePolicy', '/file/list']);
      const output = result.stdout + result.stderr + readFileSync(log, 'utf8');
      assert.ok(!output.includes(credential) && !output.includes('a|b|c|4102444800000'));
    });
  });
}

test('1.4.rejected 路由成功但根目录拒绝时不覆盖配置', async t => {
  await runCase(t, { denyRootOn: [1] }, async fx => {
    const original = readFileSync(fx.config);
    const token = Buffer.from('pc:new-user:a|b|c|4102444800000').toString('base64');
    const result = await pipe(bin, fx, ['login', '--token', token, '-c', fx.config]);
    assert.equal(result.code, 1);
    assert.deepEqual(readFileSync(fx.config), original);
    assert.deepEqual(fx.mock.requests.map(row => row.endpoint), ['/user/route/qryRoutePolicy', '/file/list']);
    assert.ok(!(result.stdout + result.stderr).includes(token));
  });
});

test('TUI-A02.qrcode 单次命令与交互模式使用相同的扫码提示', async t => {
  await runCase(t, { config: 'missing', listingDelayMs: 600 }, async (fx, session) => {
    const ui = session('TUI-A02.qrcode', 'client', 0, [80, 24]);
    await ui.run(bin, ['login', 'qrcode', '-c', fx.config]);
    await see(ui.term, '等待扫码');
    const waiting = (await ui.term.state()).text;
    assert.match(waiting, /扫描左侧二维码/);
    assert.doesNotMatch(waiting, /F8|Esc 取消|刷新二维码/);
    await see(ui.term, '已扫码，请在手机上确认');
    assert.doesNotMatch((await ui.term.state()).text, /[█▀▄]/);
    await see(ui.term, '正在验证登录信息');
    await ui.waitExit();
    assert.ok(existsSync(fx.config));
    assert.doesNotMatch(readFileSync(ui.log, 'utf8'), /qrcLogin|sID=/);
  });
});

test('TUI-A02.token 首次登录可切换方式、取消并重新输入 Token', async t => {
  await runCase(t, { config: 'missing', qr: 'wait' }, async (fx, session) => {
    const ui = session('TUI-A02.token', 'client', 0, [80, 24]);
    const { term } = ui;
    await ui.run(bin, ['interactive', '-c', fx.config]);
    await see(term, '等待扫码');
    await term.press('F8');
    await see(term, 'F9 登录');
    await term.press('Escape');
    await see(term, 'r 扫码登录');
    assert.ok(!existsSync(fx.config));
    await term.press('F8');
    await see(term, 'F9 登录');
    const credential = Buffer.from('pc:first-user:a|b|c|4102444800000').toString('base64');
    await term.type(credential);
    await see(term, '••••');
    assert.ok(!(await term.state()).text.includes(credential));
    await term.press('Enter');
    await see(term, '项目');
    assert.ok(readFileSync(fx.config, 'utf8').includes('account = "first-user"'));
    await ui.quit();
    assert.ok(!readFileSync(ui.log, 'utf8').includes(credential));
  });
});

test('TUI-A02.login 模拟扫码与配置写回', async t => {
  await runCase(t, { config: 'missing', listingDelayMs: 600 }, async (fx, session) => {
    const ui = session('TUI-A02.login');
    await ui.run(bin, ['interactive', '-c', fx.config]);
    await see(ui.term, '等待扫码');
    assert.doesNotMatch((await ui.term.state()).text, /正在读取服务状态|正在核验账号/);
    await see(ui.term, '已扫码，请在手机上确认');
    assert.doesNotMatch((await ui.term.state()).text, /[█▀▄]/);
    await see(ui.term, '正在验证登录信息');
    await see(ui.term, '项目');
    assert.ok(existsSync(fx.config));
    assert.match(readFileSync(fx.config, 'utf8'), /account = "mock-user"/);
    assert.equal(fx.mock.requests.filter(row => row.endpoint === '/user/route/qryRoutePolicy').length, 1);
    await ui.quit();
  });
});

test('TUI-A02.relogin 重新登录支持刷新、取消、回退和掩码 Token 重试', async t => {
  await runCase(t, { qr: 'wait' }, async (fx, session) => {
    const ui = session('TUI-A02.relogin', 'client', 0, [80, 24]);
    const { term } = ui;
    const original = readFileSync(fx.config, 'utf8');
    const starts = () => fx.mock.requests.filter(row => row.endpoint.endsWith('/getRsaPublicKey')).length;
    await ui.run(bin, ['interactive', '-c', fx.config]);
    await see(term, '项目');
    await term.press('5', 'End', 'Up', 'Enter');
    await see(term, '等待扫码');
    await see(term, '刷新二维码');
    assert.ok((await term.state()).text.includes('█'));
    await term.press('r');
    await until(() => starts() === 2, '刷新二维码');
    await term.press('Escape');
    await term.getByText('等待扫码').wait({ state: 'hidden' });
    await see(term, 'Enter 重新登录');
    assert.equal(readFileSync(fx.config, 'utf8'), original);
    await term.press('Enter', 'F8');
    await see(term, 'F9 登录');
    await term.getByText('扫码登录').click();
    await see(term, '等待扫码');
    await term.getByText('Token 登录').click();
    await see(term, 'F9 登录');
    await term.type('invalid');
    await term.press('Enter');
    await see(term, 'Token 验证失败');
    assert.equal(readFileSync(fx.config, 'utf8'), original);
    await term.press(...Array(7).fill('Backspace'));
    const credential = Buffer.from('pc:other-user:x|y|z|4102444800000').toString('base64');
    await term.type(credential);
    await see(term, '••••');
    assert.ok(!(await term.state()).text.includes(credential));
    await term.press('F9');
    await see(term, '已重新登录');
    assert.ok(readFileSync(fx.config, 'utf8').includes('account = "other-user"'));
    await term.press('1');
    await see(term, '项目');
    await term.resize(100, 30);
    await see(term, 'other-user');
    assert.doesNotMatch((await term.state()).text, /mock-user/);
    await ui.quit();
    assert.ok(!readFileSync(ui.log, 'utf8').includes(credential));
  });
});

test('TUI-A02.rescan 重新扫码确认后自动关闭并恢复焦点', async t => {
  await runCase(t, { listingDelayMs: 600 }, async (fx, session) => {
    const ui = session('TUI-A02.rescan');
    await ui.run(bin, ['interactive', '-c', fx.config]);
    await see(ui.term, '项目');
    await ui.term.press('5');
    await see(ui.term, '重新登录');
    await ui.term.getByText('重新登录').click();
    await see(ui.term, '等待扫码');
    await see(ui.term, '已扫码，请在手机上确认');
    assert.doesNotMatch((await ui.term.state()).text, /[█▀▄]/);
    await see(ui.term, '正在验证登录信息');
    await see(ui.term, '已重新登录');
    await see(ui.term, 'Enter 重新登录');
    await ui.quit();
  });
});

test('TUI-A02.refresh 模拟启动续期', async t => {
  await runCase(t, { config: 'due' }, async (fx, session) => {
    const previous = readFileSync(fx.config, 'utf8');
    const ui = session('TUI-A02.refresh');
    await ui.run(bin, ['interactive', '-c', fx.config]);
    await see(ui.term, '项目');
    assert.notEqual(readFileSync(fx.config, 'utf8'), previous);
    assert.equal(fx.mock.requests.filter(row => row.endpoint === '/tellin/authTokenRefresh.do').length, 1);
    await ui.quit();
  });
});

test('TUI-A03.tab 下载目录的列表与底部操作可用键盘切换', async t => {
  await runCase(t, {}, async (fx, session) => {
    mkdirSync(join(fx.cwd, '子目录'));
    const existing = join(fx.cwd, '子目录', '报告-001.txt');
    writeFileSync(existing, '原文件');
    const ui = session('TUI-A03.tab');
    const { term } = ui;
    await ui.run(bin, ['interactive', '-c', fx.config]);
    await see(term, '项目/');
    await term.press('Enter');
    await see(term, '报告-001.txt');
    await term.press('Down', 'Space', 'd');
    await see(term, '子目录/');
    await see(term, 'F9 预览下载');
    await term.press('Tab', 'Tab', 'Enter');
    await see(term, 'F9 定位');
    await term.press('Escape');
    await see(term, '子目录/');
    await term.press('Up');
    await see(term, 'F9 预览下载');
    await term.press('Enter');
    await see(term, '没有子目录');
    await term.press('Tab', 'Right', 'Right', 'Enter');
    await see(term, '确认下载');
    await see(term, '同名跳过');
    await see(term, 'Space 切换冲突处理');
    await frame(term, 'download-conflict');
    await term.press('Space');
    await see(term, '输入另存名称');
    await term.press('Escape');
    await see(term, 'Space 切换冲突处理');
    await term.press('Escape');
    await term.getByText('确认下载').wait({ state: 'hidden' });
    await see(term, '已选 1');
    await term.press('d');
    await see(term, 'F9 预览下载');
    await see(term, '子目录/');
    await term.press('Tab', 'Enter');
    await term.getByText('预览下载').wait({ state: 'hidden' });
    assert.equal(readFileSync(existing, 'utf8'), '原文件');
    assert.ok(fx.mock.requests.every(row => !row.endpoint.startsWith('/file/getDownloadUrl')));
    await ui.quit();
  });
});

test('TUI-A03.filter 选择器直接输入、跨页拼音和清除过滤', async t => {
  const rootEntries = Array.from({ length: 100 }, (_, i) => ({
    fileId: 'dir-' + i, name: '文档-' + i, type: 'folder',
  }));
  rootEntries.push({ fileId: 'last', name: '资料2026', type: 'folder' });
  await runCase(t, { rootEntries }, async (fx, session) => {
    for (let i = 0; i < 102; i++) writeFileSync(join(fx.cwd, 'a' + i), 'fixture');
    writeFileSync(join(fx.cwd, '音乐2026.txt'), 'fixture');
    const ui = session('TUI-A03.filter', 'client', 0, [80, 24]);
    const { term } = ui;
    await ui.run(bin, ['interactive', '-c', fx.config]);
    await see(term, '文档-0');
    await term.press('c');
    await see(term, '直接输入名称或拼音过滤');
    await term.type('zl20');
    await see(term, '资料2026');
    await see(term, 'Esc 清除过滤');
    await see(term, '匹配 1 项');
    await frame(term, 'cloud-filter');
    assert.deepEqual(fx.mock.requests.filter(r => r.foldersOnly).map(r => r.cursor), ['', 'page-2']);
    await term.press('Escape');
    await see(term, 'Esc 取消');
    await term.press('Escape');
    await term.getByText('F9 复制到此处').wait({ state: 'hidden' });
    await term.press('u');
    await see(term, 'F7 查看已选');
    await term.type('yy2026');
    await see(term, '音乐2026.txt');
    await term.press('Space');
    await see(term, '已选 1 项');
    const filtered = await frame(term, 'local-filter');
    assert.match(filtered, /Esc 清除过滤 +Space 勾选 +F7 查看已选 +F8 输入路径 +F9 下一步/);
    await term.press('Escape');
    await see(term, '直接输入名称或拼音过滤');
    await term.type('音乐');
    await see(term, '音乐2026.txt');
    await term.press('Backspace', 'Backspace');
    await see(term, '直接输入名称或拼音过滤');
    await see(term, '已选 1 项');
    await term.press('Escape');
    await see(term, '文档-0');
    assert.ok(!fx.mock.requests.some(r => r.endpoint === '/search/SearchFile'));
    await ui.quit();
  });
});

test('TUI-A03.read 搜索与服务主机来源选择', async t => {
  await runCase(t, {}, async (fx, session) => {
    writeFileSync(join(fx.cwd, '选择此文件.txt'), 'fixture');
    const ui = session('TUI-A03.read');
    await ui.run(bin, ['interactive', '-c', fx.config]);
    await see(ui.term, '项目');
    await ui.term.press('/');
    await see(ui.term, '搜索文件');
    await see(ui.term, 'F9 搜索');
    await ui.term.type('报告');
    await see(ui.term, '报告');
    await ui.term.press('F9');
    await see(ui.term, '报告-101.txt');
    await ui.term.press('Backspace');
    await see(ui.term, '项目');
    await ui.term.press('u');
    await see(ui.term, '选择上传来源');
    await see(ui.term, '选择此文件.txt');
    await see(ui.term, '..  上一级');
    await see(ui.term, 'F9 下一步');
    await see(ui.term, 'F7 查看已选');
    await ui.term.press('F8');
    await see(ui.term, 'F8 定位目录');
    await see(ui.term, 'F9 添加到已选');
    await ui.term.press('Escape');
    await see(ui.term, '选择上传来源');
    await ui.term.press('Escape');
    await ui.term.getByText('选择上传来源').wait({ state: 'hidden' });
    assert.equal(fx.mock.requests.filter(row => row.endpoint === '/search/SearchFile').length, 1);
    assert.ok(fx.mock.requests.every(row => !row.endpoint.startsWith('/file/getDownloadUrl')));
    await ui.quit();
  });
});

test('TUI-A13.directory 逐层按标识进入，临时故障和手动重试都保留当前页', async t => {
  await runCase(t, { nestedRead: true }, async (fx, session) => {
    const log = join(fx.logs, 'directory.log');
    const service = await headless(bin, fx, ['--log-file', log]);
    const ui = session('TUI-A13.directory');
    const { term } = ui;
    const lists = () => fx.mock.requests.filter(r => r.endpoint === '/file/list');
    await ui.run(bin, ['interactive', '--connect', service.address, '--token', service.token]);
    await see(term, '项目/');
    await term.press('Enter');
    await see(term, '114/');
    await term.press('Down', 'Enter');
    await see(term, '一个/');
    assert.deepEqual(lists().map(r => r.parent), ['/', 'project', 'folder-114', 'folder-114']);
    await term.press('Down', 'Enter');
    await see(term, '云端服务暂时不可用');
    await see(term, 'Enter 重试');
    await see(term, '退格 上一级');
    assert.deepEqual(lists().slice(4).map(r => r.parent), ['child', 'child', 'child']);
    await term.press('Enter');
    await see(term, '没有访问权限');
    assert.equal(lists().length, 8);
    await term.press('Enter');
    await see(term, '报告-001.txt');
    await see(term, '/项目/114/一个');
    assert.doesNotMatch((await term.state()).text, /没有访问权限|暂时不可用|重试/);
    await term.press('Down', 'Space', 'End');
    await see(term, '报告-002.txt');
    await see(term, '已选 1');
    assert.deepEqual(lists().slice(7).map(r => [r.parent, r.cursor]),
      [['child', ''], ['child', ''], ['child', 'next'], ['child', 'next']]);
    const diagnostics = readFileSync(log, 'utf8').split('\n')
      .filter(line => line.includes('event=directory_read_failed'));
    assert.equal(diagnostics.length, 6);
    assert.match(diagnostics[3], /by_id=true phase=list kind=service status=- code=04000015 retries=2 retry=false/);
    assert.match(diagnostics[4], /kind=forbidden status=403 code=- retries=0 retry=false/);
    assert.match(diagnostics[5], /page=2 .*retry=true/);
    assert.doesNotMatch(diagnostics.join('\n'), /模拟|项目|folder-114|一个|child/);
    await ui.quit();
  });
});

test('TUI-A13.sort 目录排序使用独立游标并保留各页方向', async t => {
  await runCase(t, {}, async (fx, session) => {
    const ui = session('TUI-A13.sort');
    const { term } = ui;
    await ui.run(bin, ['interactive', '-c', fx.config]);
    await see(term, '项目');
    await term.press('Enter');
    await see(term, '报告-001.txt');
    await see(term, '修改时间 ↓');
    await term.press('s');
    await see(term, '名称降序');
    await term.press('Up', 'Escape');
    await see(term, 'F10 更多');
    await term.press('F10');
    await see(term, '排序方式…');
    await term.press('s');
    await see(term, '名称降序');
    await term.getByText('名称降序').click();
    await see(term, '报告-230.txt');
    await see(term, '名称 ↓');
    await term.press('End');
    await see(term, '报告-130.txt');
    await term.getByText('名称 ↓').click();
    await see(term, '名称 ↑');
    await see(term, '报告-001.txt');
    assert.deepEqual(fx.mock.requests.filter(r => r.parent === 'project')
      .map(r => [r.orderBy, r.orderDirection, r.cursor]), [
      ['updated_at', 'DESC', ''], ['name', 'DESC', ''], ['name', 'DESC', 'page-2'], ['name', 'ASC', ''],
    ]);
    await ui.quit();
  });
});

for (const mouse of [false, true]) {
  const id = mouse ? 'TUI-A13.mouse' : 'TUI-A13.retry';
  test(`${id} 追加分页和保留选择`, async t => {
    await runCase(t, { failSecondPage: !mouse }, async (fx, session) => {
      const ui = session(id);
      const term = ui.term;
      await ui.run(bin, ['interactive', '-c', fx.config]);
      await see(term, '项目');
      await term.getByText('项目').click();
      await term.press('Enter');
      await see(term, '报告-001.txt');
      await term.press('Home', 'Down', 'Space', 'End');
      await see(term, '已选 1');
      if (!mouse) {
        await see(term, '重试加载更多');
        const failure = await frame(term, 'append-error');
        assert.match(failure, /报告-100.txt[\s\S]*重试加载更多.*\]  [^ ]/);
        assert.deepEqual(fx.mock.cursors(), ['', 'page-2']);
        await term.press('Enter');
      }
      await see(term, '报告-101.txt');
      await see(term, '已加载 200 项');
      await see(term, '已选 1');
      await term.press('End');
      await see(term, '报告-201.txt');
      await see(term, '230 项');
      assert.deepEqual(fx.mock.cursors(), mouse ? ['', 'page-2', 'page-3'] : ['', 'page-2', 'page-2', 'page-3']);
      await term.getByText('加载更多').wait({ state: 'hidden', timeout: 2_000 });
      await ui.quit();
    });
  });
}

test('TUI-A04.paste 成组路径直接预览上传，返回选择保留来源，取消无写入', {
  skip: process.platform === 'win32' ? 'Crossterm Windows 输入适配层不交付成组粘贴事件' : false,
}, async t => {
  await runCase(t, {}, async (fx, session) => {
    const first = join(fx.cwd, '上传 中文 1.txt');
    const second = join(fx.cwd, '上传 中文 2.txt');
    writeFileSync(first, 'first fixture');
    writeFileSync(second, 'second fixture');
    const ui = session('TUI-A04.paste');
    await ui.run(bin, ['interactive', '-c', fx.config]);
    await see(ui.term, '项目');
    await ui.term.write(`\x1b[200~"${first}" "${second}"\x1b[201~`);
    await see(ui.term, '确认上传');
    await see(ui.term, 'y 上传 2 项');
    await ui.term.press('Backspace');
    await see(ui.term, '选择上传来源');
    await see(ui.term, '已选 2 项');
    await see(ui.term, '上传 中文 1.txt');
    await ui.term.press('F9');
    await see(ui.term, '确认上传');
    await see(ui.term, 'y 上传 2 项');
    await ui.term.press('Right', 'Right', 'Enter');
    await see(ui.term, '更改上传位置');
    await see(ui.term, '项目/');
    await frame(ui.term, 'target');
    await see(ui.term, 'F9 选用此目录');
    await ui.term.press('Escape');
    await see(ui.term, 'y 上传 2 项');
    await ui.term.press('Escape');
    await ui.term.getByText('确认上传').wait({ state: 'hidden' });
    await see(ui.term, '项目');
    await ui.quit();
    const reads = new Set(['/user/status/query', '/user/disk/quota/detail', '/file/list']);
    assert.ok(fx.mock.requests.every(row => reads.has(row.endpoint)));
  });
});

test('TUI-A04.windows ConPTY 注入未成组的中文拖入路径', {
  skip: process.platform !== 'win32' ? '此用例只验证 Windows ConPTY 的路径输入' : false,
}, async t => {
  await runCase(t, {}, async (fx, session) => {
    const names = ['拖入 q 中文 1.txt', '拖入 u 中文 2.txt'];
    const sources = names.map(name => join(fx.cwd, name));
    for (const source of sources) writeFileSync(source, 'offline fixture');
    const ui = session('TUI-A04.windows');
    await ui.run(bin, ['interactive', '-c', fx.config]);
    await see(ui.term, '项目');
    await ui.term.write(`"${sources[0]}`);
    await see(ui.term, '无法识别拖入路径');
    // Windows Terminal 在交付拖入路径后可能紧接着报告焦点恢复和鼠标移动。
    await ui.term.write(`"${sources[0]}"\x1b[I\x1b[<35;20;5M`);
    await see(ui.term, '确认上传');
    await see(ui.term, 'y 上传 1 项');
    await ui.term.press('Escape');
    await ui.term.getByText('确认上传').wait({ state: 'hidden' });
    await ui.term.write(sources.map(source => `"${source}"`).join(' '));
    await see(ui.term, '确认上传');
    await see(ui.term, 'y 上传 2 项');
    const diagnostics = readFileSync(ui.log, 'utf8');
    assert.match(diagnostics, /event=windows_drop state=candidate trigger=timeout bytes=\d+ idle_ms=\d+/);
    assert.match(diagnostics, /event=drop_paths reason=invalid_format/);
    assert.match(diagnostics, /event=drop_paths outcome=ok count=1/);
    assert.match(diagnostics, /event=drop_paths outcome=ok count=2/);
    for (const name of names) assert.ok(!diagnostics.includes(name));
    await ui.term.press('Escape');
    await ui.term.getByText('确认上传').wait({ state: 'hidden' });
    await see(ui.term, '项目');
    await ui.quit();
    const reads = new Set(['/user/status/query', '/user/disk/quota/detail', '/file/list']);
    assert.ok(fx.mock.requests.every(row => reads.has(row.endpoint)));
  });
});

test('TUI-A04.selector 手动选择多个中文路径且取消无写入', async t => {
  await runCase(t, {}, async (fx, session) => {
    for (const name of ['上传 中文 1.txt', '上传 中文 2.txt']) {
      writeFileSync(join(fx.cwd, name), 'offline fixture');
    }
    const ui = session('TUI-A04.selector');
    await ui.run(bin, ['interactive', '-c', fx.config]);
    await see(ui.term, '项目');
    await ui.term.press('u');
    await see(ui.term, '选择上传来源');
    assert.doesNotMatch((await ui.term.state()).text, /已选 0 项/);
    await ui.term.press('F7');
    await see(ui.term, '尚未选择上传来源');
    await ui.term.press('Escape');
    await see(ui.term, '选择上传来源');
    for (const name of ['上传 中文 1.txt', '上传 中文 2.txt']) {
      await see(ui.term, name);
      await ui.term.getByText(name).click();
    }
    await see(ui.term, '已选 2 项');
    const picker = await frame(ui.term, 'picker');
    assert.match(picker, /Esc 取消 +Space 勾选 +F7 查看已选 +F8 输入路径 +F9 下一步/);
    await ui.term.press('F7');
    await see(ui.term, '已选来源');
    await frame(ui.term, 'chosen');
    await ui.term.press('Space');
    await see(ui.term, '已选 1 项');
    await ui.term.press('Escape');
    await see(ui.term, '选择上传来源');
    await ui.term.press('F9');
    await see(ui.term, 'y 上传 1 项');
    await see(ui.term, '退格 上一步');
    const review = await frame(ui.term, 'upload');
    assert.match(review, /来源.*cwd[\s\S]*上传到[\s\S]*上传 中文 2.txt/);
    assert.doesNotMatch(review, /Space (跳过|切换冲突处理)/);
    await ui.term.press('Space', 't');
    await see(ui.term, '更改上传位置');
    await see(ui.term, 'F9 选用此目录');
    await see(ui.term, 'Esc 上一步');
    assert.doesNotMatch(await frame(ui.term, 'target'), /Enter 进入目录|退格 上一级/);
    await ui.term.press('Escape');
    await see(ui.term, 'y 上传 1 项');
    await ui.term.press('Escape');
    await ui.term.getByText('确认上传').wait({ state: 'hidden' });
    await see(ui.term, '项目');
    await ui.quit();
    const reads = new Set(['/user/status/query', '/user/disk/quota/detail', '/file/list']);
    assert.ok(fx.mock.requests.every(row => reads.has(row.endpoint)));
  });
});

test('TUI-A15.limit 两个客户端观察并行任务数并拒绝非法值', async t => {
  await runCase(t, {}, async (fx, session) => {
    const service = await headless(bin, fx);
    const options = ['interactive', '--connect', service.address, '--token', service.token];
    const first = session('TUI-A15.limit.first');
    const second = session('TUI-A15.limit.second');
    await first.run(bin, options);
    await second.run(bin, options);
    await see(first.term, '项目');
    await see(second.term, '项目');
    await first.term.press('5');
    await second.term.press('2');
    await see(second.term, '并行任务数 5');
    async function setLimit(value) {
      await first.term.press('Enter');
      await see(first.term, 'F9 保存');
      await first.term.press('Home', 'Delete', 'Delete');
      await first.term.write(`\x1b[200~${value}\x1b[201~`);
      await first.term.press('Enter');
    }
    // 等两个客户端都应用新修订号。只匹配前缀会把 16 也当成 1。
    for (const value of ['16', '1']) {
      await setLimit(value);
      await see(first.term, '并行任务数已调整为 ' + value);
      await first.term.getByText(`并行任务数\\s+${value} 个\\s+›`, { regex: true }).expect({ timeout: 10_000 });
      await second.term.getByText(`并行任务数 ${value}\\b`, { regex: true }).expect({ timeout: 10_000 });
    }
    for (const invalid of ['0', '17', '1.5']) {
      await setLimit(invalid);
      await see(first.term, '请输入 1–16 的整数');
      await second.term.getByText('并行任务数 1\\b', { regex: true }).expect({ timeout: 10_000 });
      await first.term.press('Escape');
      await first.term.getByText('F9 保存').wait({ state: 'hidden' });
    }
    await first.quit();
    await second.quit();
    await service.process.stop();
    const restarted = await headless(bin, fx);
    const final = session('TUI-A15.limit.restarted');
    await final.run(bin, ['interactive', '--connect', restarted.address, '--token', restarted.token]);
    await see(final.term, '项目');
    await final.term.press('2');
    await final.term.getByText('并行任务数 1\\b', { regex: true }).expect({ timeout: 10_000 });
    await final.quit();
  });
});
