import assert from 'node:assert/strict';
import test from 'node:test';
import { readFileSync } from 'node:fs';
import { see } from '../session.mjs';
import { bin, runCase } from '../suite.mjs';

const url = 'https://caiyun.139.com/w/i/Demo';
const options = { shareFixture: true };

test('TSH.open 链接和提取码不回显，浏览后退回原列表', async t => {
  await runCase(t, options, async (fx, session) => {
    const ui = session('TSH.open');
    const { term } = ui;
    await ui.run(bin, ['interactive']);
    await see(term, '项目');
    await term.press('o');
    await see(term, '打开分享链接');
    await term.type(url);
    await see(term, '••••');
    assert.ok(!(await term.state()).text.includes(url));
    await term.press('F9');
    await see(term, '输入四位提取码');
    await term.type('0ab1');
    await see(term, '••••');
    assert.ok(!(await term.state()).text.includes('0ab1'));
    await term.press('F9');
    await see(term, '分享文档.txt');
    await term.press('Escape');
    await see(term, '项目');
    await ui.quit();
    assert.equal(fx.mock.requests.filter(r => r.endpoint.endsWith('getOutLinkInfoV6')).length, 2);
    assert.doesNotMatch(readFileSync(ui.log, 'utf8'), /0ab1|w\/i\/Demo/);
  });
});

test('TSH.manage 列表隐藏提取信息，查看详情和放弃撤销均不写入', async t => {
  await runCase(t, options, async (fx, session) => {
    const ui = session('TSH.manage');
    const { term } = ui;
    await ui.run(bin, ['interactive']);
    await see(term, '项目');
    await term.press('h');
    await see(term, '发出文档');
    assert.doesNotMatch((await term.state()).text, /0ab1|w\/i\/Demo/);
    await term.press('i');
    await see(term, '分享详情');
    await see(term, '0ab1');
    await term.press('Escape');
    await see(term, '发出的分享');
    await term.press('Delete');
    await see(term, '确认取消分享');
    await term.press('Escape');
    await see(term, '发出的分享');
    await term.press('Escape');
    await see(term, '项目');
    await ui.quit();
    assert.ok(!fx.mock.requests.some(r => r.endpoint.endsWith('delOutLink')));
    assert.doesNotMatch(readFileSync(ui.log, 'utf8'), /0ab1|w\/i\/Demo/);
  });
});

test('TSH.prompt 命令行隐藏提取码，错码重试和中断', async t => {
  await runCase(t, options, async (fx, session) => {
    for (const exit of [0, 130]) {
      const ui = session('TSH.prompt', 'client', exit);
      await ui.run(bin, ['share', 'open', url]);
      await see(ui.term, '请输入提取码');
      for (const ch of 'bad1') await ui.term.press(ch);
      await ui.term.press('Enter');
      await see(ui.term, '提取码错误');
      if (exit) await ui.term.press('Ctrl+C');
      else {
        for (const ch of '0ab1') await ui.term.press(ch);
        await ui.term.press('Enter');
      }
      await ui.waitExit();
      const { text } = await ui.term.state();
      if (!exit) assert.match(text, /分享文档.txt/);
      assert.doesNotMatch(text + readFileSync(ui.log, 'utf8'), /0ab1|bad1|w\/i\/Demo/);
    }
    assert.equal(fx.mock.requests.filter(r => r.endpoint.endsWith('getOutLinkInfoV6')).length, 5);
  });
});
