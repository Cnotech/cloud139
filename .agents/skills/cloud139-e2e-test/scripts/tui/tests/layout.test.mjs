import assert from 'node:assert/strict';
import test from 'node:test';
import { mkdirSync, readFileSync } from 'node:fs';
import { join, resolve } from 'node:path';
import { createConnection, createServer } from 'node:net';
import { headless, pipe } from '../fixture.mjs';
import { until } from '../mock.mjs';
import { see } from '../session.mjs';
import { bin, checkRows, frame, runCase } from '../suite.mjs';

test('TUI-A10.interrupt 终端缩放与 Ctrl+C', async t => {
  await runCase(t, { latestRelease: () => 'v999.1.2' }, async (fx, session) => {
    const ui = session('TUI-A10.interrupt', 'client', 130, [80, 24]);
    await ui.run(bin, ['interactive', '-c', fx.config]);
    await see(ui.term, '项目');
    await until(async () => (await ui.term.state()).title.includes('有新版本'), '中断前已检测到新版');
    await ui.term.resize(120, 36);
    // 侧栏只在宽屏自动出现，确保缩放重绘已完成。
    await see(ui.term, '>cloud139');
    await see(ui.term, '我的文件');
    // 再次缩放后立即中断，覆盖按键和尺寸变化同时就绪的情况。
    if (process.platform !== 'win32') await ui.term.resize(100, 30);
    await ui.term.press('Ctrl+C');
    await ui.waitExit();
    const { text } = await ui.term.state();
    assert.doesNotMatch(text, /下次见|别忘了更新到/);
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

const releaseRequests = fx => fx.mock.requests
  .filter(row => row.endpoint.endsWith('/releases/latest')).map(row => row.method);

test('TUI-A10.version 启动时异步检查一次，关闭详情不取消，失败和超时静默', async t => {
  for (const scenario of ['newer', 'current', 'failure', 'timeout', 'pending']) {
    const api = Promise.withResolvers();
    const redirect = Promise.withResolvers();
    let started, fallback;
    const options = {
      latestRelease: () => { started = performance.now(); return api.promise; },
      releaseRedirect: () => { fallback = performance.now(); return redirect.promise; },
    };
    await runCase(t, options, async (fx, session) => {
      fx.env.GH_TOKEN = 'mock-version-primary';
      fx.env.GITHUB_TOKEN = 'mock-version-secondary';
      if (scenario === 'newer') {
        const result = await pipe(bin, fx, ['quota', '-c', fx.config]);
        assert.equal(result.code, 0);
        assert.deepEqual(releaseRequests(fx), []);
      }
      const ui = session('TUI-A10.version', 'client', 0, [80, 24]);
      const { term } = ui;
      await ui.run(bin, ['interactive', '-c', fx.config]);
      await see(term, '项目/');
      await until(() => releaseRequests(fx).length, '首次按键前已发起版本查询');
      if (scenario === 'pending') {
        await ui.quit();
        api.resolve('v999.1.2');
        assert.equal((await term.state()).text.trim(), '👋 下次见！');
        assert.deepEqual(releaseRequests(fx), ['GET']);
        return;
      }
      const initial = await term.state();
      const current = initial.title.match(/^cloud139 (v\S+)$/)[1];
      assert.doesNotMatch(initial.text, /检查更新|版本更新|有新版本/);
      if (scenario === 'newer') {
        api.resolve('v999.1.2');
        await until(async () => (await term.state()).title === initial.title + ' · 有新版本 v999.1.2',
          '未进入设置时标题自动刷新');
        const files = await frame(term, 'version-files');
        assert.match(files, /项目\//);
        assert.doesNotMatch(files, /检查更新|版本更新|有新版本/);
      }
      await term.press('6', 'End', 'Up', 'Up');
      await see(term, 'Enter 版本详情');
      const settings = await frame(term, 'version-settings-' + scenario);
      assert.ok(settings.includes(current));
      if (scenario === 'newer') assert.match(settings, /当前版本 +v\S+ +有新版本 v999\.1\.2 +›/);
      else assert.doesNotMatch(settings, /有新版本|正在检查更新/);
      await term.press('Enter');
      await see(term, '版本更新');
      if (scenario !== 'newer') await see(term, '正在检查更新…');
      if (scenario === 'current') {
        await term.press('Escape');
        await see(term, 'Enter 版本详情');
        api.resolve(403);
        await until(() => releaseRequests(fx).includes('HEAD'), '关闭弹窗后继续查询发布页');
        await term.getByText('当前版本').click();
        await see(term, '正在检查更新…');
        redirect.resolve(current);
        await see(term, '当前已是最新版本');
      } else if (scenario === 'failure') {
        api.resolve(null);
        redirect.resolve(null);
      }
      await term.getByText('正在检查更新…').wait({ state: 'hidden', timeout: 8000 });
      if (scenario === 'timeout') {
        // 为进程调度和终端重绘留出余量，核对备用请求共用总时限。
        const elapsed = performance.now() - started;
        assert.ok(fallback - started >= 2500 && fallback - started < 4000, `切换发布页耗时 ${fallback - started} ms`);
        assert.ok(elapsed >= 4500 && elapsed < 6500, `检查总耗时 ${elapsed} ms`);
      }
      const details = await frame(term, 'version-details-' + scenario);
      for (const label of ['客户端版本', '服务端版本']) {
        assert.equal(details.match(new RegExp(label + ' +(v\\S+)'))?.[1], current);
      }
      assert.match(details, /版本更新[\s\S]*Esc 关闭/);
      assert.doesNotMatch(details, /版本不一致|版本较旧|失败|超时|错误/);
      if (scenario === 'newer') {
        assert.match(details, /最新版本 +v999\.1\.2[\s\S]*↑ 有新版本可用[\s\S]*建议升级客户端和服务端/);
      } else {
        assert.equal((await term.state()).title, initial.title);
        if (scenario === 'current') assert.equal(details.match(/最新版本 +(v\S+)/)[1], current);
        else assert.doesNotMatch(details, /最新版本|有新版本/);
      }
      api.resolve('v999.1.3');
      redirect.resolve('v999.1.3');
      await term.getByText('Esc 关闭').click();
      await see(term, 'Enter 版本详情');
      await term.press('Enter');
      await see(term, '版本更新');
      assert.equal((await term.state()).text, details);
      await term.press('Escape');
      await see(term, 'Enter 版本详情');
      await ui.quit();
      assert.equal((await term.state()).text.trim(), scenario === 'newer'
        ? '👋 下次见！ 别忘了更新到 v999.1.2 哦～' : '👋 下次见！');
      assert.deepEqual(releaseRequests(fx), scenario === 'newer' ? ['GET'] : ['GET', 'HEAD']);
      assert.doesNotMatch(readFileSync(ui.log, 'utf8'), /mock-version-(primary|secondary)/);
    });
  }
});

test('TUI-A10.mismatch 版本差异写入标题和日志，断线和同版本重连清除警告', async t => {
  await runCase(t, { latestRelease: () => 'v999.1.2' }, async (fx, session) => {
    const service = await headless(bin, fx);
    assert.deepEqual(releaseRequests(fx), []);
    const host = '127.0.0.1';
    let first, current;
    const gate = createServer(client => {
      const upstream = createConnection({ host, port: Number(service.address.split(':')[1]) });
      client.on('error', () => upstream.destroy());
      client.on('close', () => upstream.destroy());
      upstream.on('error', () => client.destroy());
      client.pipe(upstream);
      if (first) return upstream.pipe(client);
      first = client;
      // 仅为首次握手模拟旧服务版本。后续帧和重连原样转发。
      let buffer = Buffer.alloc(0);
      upstream.on('data', function welcome(chunk) {
        buffer = Buffer.concat([buffer, chunk]);
        if (buffer.length < 4 || buffer.length < 4 + buffer.readUInt32BE()) return;
        upstream.off('data', welcome);
        const end = 4 + buffer.readUInt32BE();
        const reply = JSON.parse(buffer.subarray(4, end));
        current = 'v' + reply.server_version;
        const data = Buffer.from(JSON.stringify({ ...reply, server_version: '0.0.1' }));
        const header = Buffer.alloc(4);
        header.writeUInt32BE(data.length);
        client.write(Buffer.concat([header, data, buffer.subarray(end)]));
        upstream.pipe(client);
      });
    });
    t.after(() => { first?.destroy(); gate.close(); });
    await new Promise((resolve, reject) => gate.on('error', reject).listen(0, host, resolve));
    fx.env.NO_EMOJI = '1';
    const ui = session('TUI-A10.mismatch');
    const { term } = ui;
    await ui.run(bin, ['interactive', '--connect', host + ':' + gate.address().port, '--token', service.token]);
    await see(term, '服务端版本较旧');
    await until(async () => (await term.state()).title.includes('有新版本'), '显式连接自动检查更新');
    assert.equal((await term.state()).title, `cloud139 ⚠ 客户端 ${current} / 服务端 v0.0.1 · 有新版本 v999.1.2`);
    first.destroy();
    await see(term, '连接已断开');
    assert.equal((await term.state()).title, `cloud139 ${current} · 有新版本 v999.1.2`);
    await see(term, '已重新连接');
    assert.equal((await term.state()).title, `cloud139 ${current} · 有新版本 v999.1.2`);
    const log = readFileSync(ui.log, 'utf8');
    assert.equal(log.match(/event=version_mismatch /g).length, 1);
    assert.ok(log.includes(`版本不一致 event=version_mismatch client_version=${current} server_version=v0.0.1`));
    await ui.quit();
    assert.equal((await term.state()).text.trim(), '下次见！ 别忘了更新到 v999.1.2 哦～');
    assert.deepEqual(releaseRequests(fx), ['GET']);
  });
});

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
    checkRows(menu, '下载', '创建分享链接', 2);
    checkRows(menu, '创建分享链接', '复制路径', 2);
    assert.doesNotMatch(menu, /已发出|打开链接/);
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
    await term.press('6');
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
