import assert from 'node:assert/strict';
import test from 'node:test';
import { mkdirSync, readFileSync, writeFileSync } from 'node:fs';
import { join } from 'node:path';
import { headless } from '../fixture.mjs';
import { see } from '../session.mjs';
import { bin, frame, runCase } from '../suite.mjs';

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
