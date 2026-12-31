import assert from 'node:assert/strict';
import test from 'node:test';
import { join } from 'node:path';
import { headless, pipe } from '../fixture.mjs';
import { readFileSync } from 'node:fs';
import { see } from '../session.mjs';
import { bin, runCase } from '../suite.mjs';

const url = 'https://caiyun.139.com/w/i/Demo';
const options = { shareFixture: true };

function checkMoreAlignment(text) {
  const transfer = text.match(/│ +🚀 传输 +│/);
  assert.ok(transfer);
  assert.ok(text.includes(transfer[0].replace('🚀 传输', '✨ 更多')), '更多与传输的图标、文字和边框应对齐');
}

test('TSH.open 显示链接，遮蔽单独输入的提取码，浏览后退回原列表', async t => {
  await runCase(t, options, async (fx, session) => {
    const ui = session('TSH.open');
    const { term } = ui;
    await ui.run(bin, ['interactive']);
    await see(term, '项目');
    checkMoreAlignment((await term.state()).text);
    await term.press('5', 'Enter', 'o');
    await see(term, '打开分享链接');
    assert.doesNotMatch((await term.state()).text, /输入四位提取码/);
    await term.type(url);
    await see(term, url);
    await term.press('F9');
    await see(term, '输入四位提取码');
    assert.ok(!(await term.state()).text.includes(url));
    await term.type('0ab1');
    await see(term, '••••');
    assert.ok(!(await term.state()).text.includes('0ab1'));
    await term.press('F9');
    await see(term, '分享文档.txt');
    await term.press('Space');
    await see(term, '已选 1 项');
    await term.press('Enter');
    await see(term, '文件详情');
    await term.press('d');
    await see(term, '开始下载');
    await see(term, '更换目录');
    await term.press('Escape');
    await see(term, '文件详情');
    await term.press('Escape');
    await see(term, '已选 1 项');
    await term.press('s');
    await see(term, '转存到我的云盘');
    await see(term, '新建文件夹');
    await see(term, '转存到此处');
    await term.press('Escape');
    await see(term, '已选 1 项');
    await term.press('Escape');
    await term.getByText('查看分享').wait({ state: 'hidden' });
    await see(term, '发出文档');
    await term.press('o');
    await see(term, '打开分享链接');
    await term.type('https://yun.139.com/shareweb/#/w/i/DirectDemo');
    await term.press('Enter');
    await see(term, '分享文档.txt');
    assert.doesNotMatch((await term.state()).text, /输入四位提取码|DirectDemo/);
    await term.press('Escape');
    await term.getByText('查看分享').wait({ state: 'hidden' });
    await ui.quit();
    assert.equal(fx.mock.requests.filter(r => r.endpoint.endsWith('getOutLinkInfoV6')).length, 4);
    assert.ok(!fx.mock.requests.some(r => /dlFromOutLinkV3|createOuterLinkBatchOprTask/.test(r.endpoint)));
    assert.doesNotMatch(readFileSync(ui.log, 'utf8'), /0ab1|w\/i\/Demo/);
  });
});

test('TSH.manage 列表隐藏提取信息，查看详情和放弃撤销均不写入', async t => {
  await runCase(t, options, async (fx, session) => {
    fx.env.NO_COLOR = '1';
    const ui = session('TSH.manage', 'client', 0, [80, 24]);
    const { term } = ui;
    await ui.run(bin, ['interactive']);
    await see(term, '项目');
    const lists = () => fx.mock.requests.filter(r => r.endpoint.endsWith('getOutLinkList')).length;
    await term.press('Left');
    await see(term, '回收站');
    const menu = (await term.state()).text;
    assert.match(menu, /回收站[\s\S]*更多[\s\S]*设置/);
    assert.doesNotMatch(menu, /分享管理|更多 +[▸▾]/);
    checkMoreAlignment(menu);
    await term.press('5');
    await see(term, 'Enter 进入');
    await see(term, '分享管理');
    const rows = (await term.state()).text.split('\n');
    const title = rows.findIndex(row => row.includes('分享管理'));
    assert.match(rows[title], /┃ +🔗 +分享管理 +› +┃/);
    assert.match(rows[title - 2], /┏━+┓/);
    assert.match(rows[title + 2], /┗━+┛/);
    await term.press('Tab');
    await see(term, '╭───');
    assert.match((await term.state()).text.split('\n')[title - 2], /╭─+╮/);
    await term.press('Up');
    await see(term, '┏━━━');
    assert.equal(lists(), 0);
    await term.getByText('分享管理').click();
    await see(term, '发出文档');
    await see(term, 'o 打开分享链接');
    assert.equal(lists(), 1);
    await see(term, '长期有效');
    await see(term, '2026-12-30 12:34');
    assert.doesNotMatch((await term.state()).text, /0ab1|w\/i\/Demo|Del|浏览|下载|转存/);
    await term.press('?');
    await see(term, '删除分享，优先处理勾选项');
    await term.press('Escape');
    await term.getByText('快捷键 · 分享管理').wait({ state: 'hidden' });
    await see(term, 'o 打开分享链接');
    await term.press('i');
    await see(term, '分享详情');
    await see(term, '0ab1');
    await see(term, '访问统计');
    assert.equal(lists(), 2, '详情按分享 ID 重新读取一次');
    assert.match((await term.state()).text, /浏览 +0 +下载 +3 +转存 +1/);
    const detail = (await term.state()).text;
    assert.match(detail, /提取方式 +未知/);
    assert.match(detail, /Esc 关闭 +c 复制链接及提取码 +Del 删除分享/);
    assert.equal(detail.match(/复制链接/g)?.length, 1);
    await term.getByText('Del 删除分享').click();
    await see(term, '确认删除分享');
    await term.press('Escape');
    await see(term, '分享详情');
    await term.press('Escape');
    await term.getByText('分享详情').wait({ state: 'hidden' });
    await see(term, '发出文档.pdf');
    await term.press('Delete');
    await see(term, '确认删除分享');
    await term.press('Escape');
    await term.getByText('确认删除分享').wait({ state: 'hidden' });
    await see(term, '发出文档.pdf');
    await term.press('Escape');
    await see(term, 'Enter 进入');
    assert.equal(lists(), 2, '返回更多不重新读取分享列表');
    await term.press('6');
    await see(term, '重新登录');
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

const rootEntries = [{ parentFileId: '/', fileId: 'F1', type: 'file', name: '分享文档.txt', size: 21 }];

test('TSH.output 提取方式控制创建及详情的文本、JSON 和 NDJSON', async t => {
  await runCase(t, { ...options, rootEntries }, async fx => {
    async function check(args, format, noCode) {
      const { code, stdout, stderr } = await pipe(bin, fx, ['share', ...args, '--format', format]);
      assert.equal(code, 0, stderr);
      assert.doesNotMatch(stderr, /0ab1|w\/i\//);
      if (noCode) assert.doesNotMatch(stdout, /0ab1/);
      if (format === 'text') {
        const method = noCode === null ? '未知' : noCode ? '无需提取码' : '需要提取码';
        assert.ok(stdout.includes('提取方式  ' + method), stdout);
        if (!noCode) assert.match(stdout, /提取码 +0ab1/);
        return;
      }
      const rows = stdout.trim().split('\n').map(line => JSON.parse(line));
      if (format === 'ndjson') {
        assert.deepEqual(rows.map(r => r.event), ['command_started', 'result', 'command_finished']);
      } else assert.equal(rows.length, 1);
      const result = format === 'json' ? rows[0] : rows[1].result;
      assert.equal(result.action, args[0]);
      assert.equal(result.no_code, noCode);
      assert.equal(result.code, noCode ? null : '0ab1');
      return result.id;
    }
    for (const noCode of [false, true]) {
      const args = ['create', '/分享文档.txt', ...(noCode ? ['--no-code'] : [])];
      const id = await check(args, 'json', noCode);
      await check(args, 'ndjson', noCode);
      await check(args, 'text', noCode);
      for (const format of ['text', 'json', 'ndjson']) await check(['show', id], format, noCode);
    }
    for (const format of ['text', 'json', 'ndjson']) await check(['show', 'Demo'], format, null);
    assert.equal(fx.mock.requests.filter(r => r.endpoint.endsWith('/getOutLink')).length, 6);
  });
});

test('TSH.clients 创建只提交一次，详情只送达发起连接', async t => {
  await runCase(t, { ...options, rootEntries }, async (fx, session) => {
    const log = join(fx.logs, 'headless.log');
    const service = await headless(bin, fx, ['--log-file', log]);
    const first = session('TSH.clients');
    const second = session('TSH.clients');
    for (const ui of [first, second]) {
      await ui.run(bin, ['interactive', '--connect', service.address, '--token', service.token]);
      await see(ui.term, '分享文档.txt');
    }
    const writes = () => fx.mock.requests.filter(r => r.endpoint.endsWith('/getOutLink')).length;
    const { term } = first;
    await term.press('F10');
    await see(term, '创建分享链接');
    await term.getByText('创建分享链接').click();
    await see(term, '将分享 1 个文件');
    await see(term, '创建分享链接');
    await see(term, '› 有效期');
    await see(term, '✓ 长期有效');
    await see(term, 'F9 创建链接');
    await term.press('Down', 'Enter');
    await see(term, '› 提取码');
    await see(term, '[✓] 无需提取码');
    await term.press('Tab', 'Tab', 'Tab');
    await see(term, '› 提取码');
    await term.press('Up', 'Right');
    await see(term, '✓ 7 天');
    assert.doesNotMatch((await term.state()).text, /F9 下一步|确认生成链接/);
    await term.press('Escape');
    await term.getByText('创建分享链接').wait({ state: 'hidden' });
    assert.equal(writes(), 0);
    await term.press('F10', 'g');
    await see(term, '✓ 长期有效');
    await see(term, '[ ] 无需提取码');
    await term.getByText('7 天').click();
    await see(term, '✓ 7 天');
    await term.getByText('无需提取码').click();
    await see(term, '[✓] 无需提取码');
    await term.press('F9', 'F9');
    await see(term, 'c 复制链接');
    const detail = (await term.state()).text;
    assert.match(detail, /提取方式 +无需提取码/);
    assert.match(detail, /Created0/);
    assert.doesNotMatch(detail, /0ab1|复制链接及提取码|Del 删除分享|p 复制链接/);
    assert.equal(writes(), 1);
    assert.doesNotMatch((await second.term.state()).text, /分享详情|0ab1|Created0/);
    await term.press('Escape');
    await term.getByText('分享详情').wait({ state: 'hidden' });
    await see(term, '分享文档.txt');
    await first.quit();
    await second.quit();
    for (const file of [log, first.log, second.log]) {
      assert.doesNotMatch(readFileSync(file, 'utf8'), /0ab1|Created0/);
    }
  });
});
