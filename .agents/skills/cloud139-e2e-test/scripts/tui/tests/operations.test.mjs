import assert from 'node:assert/strict';
import test from 'node:test';
import { readFileSync } from 'node:fs';
import { join } from 'node:path';
import { headless } from '../fixture.mjs';
import { until } from '../mock.mjs';
import { see } from '../session.mjs';
import { bin, frame, runCase } from '../suite.mjs';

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
