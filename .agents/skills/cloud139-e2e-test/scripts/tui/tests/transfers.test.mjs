import assert from 'node:assert/strict';
import test from 'node:test';
import { existsSync, mkdirSync, readFileSync } from 'node:fs';
import { join } from 'node:path';
import { headless } from '../fixture.mjs';
import { until } from '../mock.mjs';
import { see } from '../session.mjs';
import { bin, frame, runCase } from '../suite.mjs';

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
