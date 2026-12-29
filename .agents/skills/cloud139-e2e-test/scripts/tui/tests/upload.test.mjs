import assert from 'node:assert/strict';
import test from 'node:test';
import { readFileSync, writeFileSync } from 'node:fs';
import { join } from 'node:path';
import { see } from '../session.mjs';
import { bin, frame, runCase } from '../suite.mjs';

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
