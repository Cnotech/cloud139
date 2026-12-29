import assert from 'node:assert/strict';
import { TuiTest } from '@microsoft/tui-test';
import { readFileSync, writeFileSync } from 'node:fs';
import { join } from 'node:path';
import test from 'node:test';
import { offlineBinary, fixture, pipe } from './fixture.mjs';
import { terminal } from './session.mjs';

const bin = offlineBinary();
const search = ['search', '报告'];
const row = '8 B\t2026-11-18 00:19:40\t/项目/报告-101.txt\n';
const entry = { name: '报告-101.txt', path: '/项目/报告-101.txt', type: 'file', size: 8, modified: '2026-11-17 16:19:40' };

async function setup(t, options) {
  const fx = await fixture(options);
  t.after(() => fx.close());
  return fx;
}

async function screen(fx, cols, args = search, pipeErrors = false) {
  const session = terminal(fx, 'search-' + cols, 'client', 0, [cols, 20]);
  try {
    if (pipeErrors) {
      // 只让 stdout 继承终端，独立核对 stderr。
      const driver = `
        const result = require('node:child_process').spawnSync(process.argv[1], process.argv.slice(2),
          { stdio: ['ignore', 'inherit', 'pipe'], timeout: 8000 });
        require('node:assert/strict').equal(result.stderr.length, 0);
        process.exit(result.status ?? 1);
      `;
      await session.run(process.execPath, ['-e', driver, bin, ...args]);
    } else await session.run(bin, args);
    await session.waitExit();
    return (await session.term.state()).text.trim();
  } finally {
    await session.close();
  }
}

function events(result, expected) {
  assert.ok(result.stdout.endsWith('\n'));
  const lines = result.stdout.trimEnd().split('\n').map(line => JSON.parse(line));
  assert.deepEqual(lines.map(line => line.event), ['command_started', ...expected, 'command_finished']);
  assert.ok(lines.every(line => line.command === 'search' && line.schema_version === 1));
  assert.equal(lines.at(-1).exit_code, result.code);
  return lines;
}

test('13.28 / output.pipe / output.export 搜索管道、结构化输出与导出', async t => {
  const fx = await setup(t);
  const paths = ['text', 'json', 'ndjson'].map(format => join(fx.cwd, format + '-results.json'));
  const text = await pipe(bin, fx, [...search, '-o', paths[0]]);
  assert.equal(text.code, 0);
  assert.equal(text.stdout, row);
  assert.equal(text.stderr, '');
  const result = await pipe(bin, fx, [...search, '-o', paths[1], '--format', 'json']);
  assert.equal(result.code, 0);
  assert.match(result.stdout, /^[^\n]+\n$/);
  const page = JSON.parse(result.stdout);
  assert.deepEqual(page, { path: '/', page: 1, page_size: 100, total: 1, items: [entry] });
  const ndjson = await pipe(bin, fx, [...search, '-o', paths[2], '--format', 'ndjson']);
  assert.equal(ndjson.code, 0);
  const lines = events(ndjson, ['search_page', 'search_entry']);
  assert.equal(lines[1].total, page.total);
  assert.equal(lines[1].page, page.page);
  assert.deepEqual(lines[2].entry, entry);
  for (const path of paths) assert.deepEqual(JSON.parse(readFileSync(path, 'utf8')), page);
  for (const format of ['text', 'json', 'ndjson']) {
    const failure = await pipe(bin, fx, [...search, '-o', 'missing/results.json', '--format', format]);
    assert.equal(failure.code, 1);
    assert.match(failure.stderr, /无法写入搜索结果.*results\.json.*路径不存在/);
    if (format === 'ndjson') events(failure, []);
    else assert.equal(failure.stdout, '');
  }
});

test('13.28 / output.tty 搜索终端按宽度收缩时间列', async t => {
  const fx = await setup(t);
  for (const cols of [48, 80, 120]) {
    const text = await screen(fx, cols, search, cols === 80);
    assert.match(text, /^╭.*🔎 搜索结果.*╮/);
    assert.ok(text.includes('📝 /项目/报告-101.txt'));
    assert.equal(text.includes('修改时间 (UTC+8)'), cols >= 80);
    assert.equal(text.includes('2026-11-18 00:19:40'), cols >= 80);
  }
});

test('13.28 / output.tty / output.pipe 搜索零命中与越过末页', async t => {
  for (const emptySearch of [true, false]) {
    const fx = await setup(t, { emptySearch });
    const args = emptySearch ? search : [...search, '--page', '2'];
    const text = await pipe(bin, fx, args);
    assert.equal(text.code, 0);
    assert.equal(text.stdout, '');
    const result = await pipe(bin, fx, [...args, '--format', 'ndjson']);
    assert.equal(result.code, 0);
    const page = events(result, ['search_page'])[1];
    assert.equal(page.total, emptySearch ? 0 : 1);
    assert.equal(page.page, emptySearch ? 1 : 2);
    if (emptySearch) {
      assert.equal(await screen(fx, 80), '🔎 未找到匹配项');
      fx.env.NO_EMOJI = '1';
      assert.equal(await screen(fx, 80), '未找到匹配项');
    } else assert.match(await screen(fx, 80, args), /第 2 页为空，共 1 项/);
  }
});

test('离线命令在续期前拒绝非夹具地址', async t => {
  const fx = await setup(t, { config: 'due' });
  writeFileSync(fx.config, readFileSync(fx.config, 'utf8').replace(fx.mock.origin, 'http://127.0.0.1:1'));
  const result = await pipe(bin, fx, search);
  assert.equal(result.code, 1);
  assert.match(result.stderr, /离线构建拒绝外部地址/);
  assert.equal(fx.mock.requests.length, 0);
});

test('progress.native 慢搜索与容量仅在终端 stderr 报告忙碌和清除', {
  skip: process.platform === 'win32' && '需用 ConPTY 捕获原始 OSC',
}, async t => {
  const fx = await setup(t, { listingDelayMs: 450, quotaDelayMs: 450 });
  // 终端屏幕会消费 OSC，单独捕获原始字节。路径只从环境变量传入。
  const env = { ...fx.env, TERM: 'xterm-ghostty', TERM_PROGRAM: 'ghostty', CLI: bin };
  for (const name of ['search', 'quota']) {
    const command = name === 'search' ? 'search 报告' : 'quota';
    const run = 'exec "$CLI" ' + command + ' --log-file ' + name + '.log >stdout';
    const args = process.platform === 'darwin'
      ? ['-q', 'session.raw', '/bin/sh', '-c', run]
      : ['-qec', run, 'session.raw'];
    const term = TuiTest.ephemeral(name, { recording: { mode: 'disabled' }, trace: { mode: 'off' },
      artifacts: { dir: fx.logs, onFailure: 'none' } });
    try {
      await term.run('/usr/bin/script', args, { cwd: fx.cwd, env, cols: 80, rows: 20, retries: 0 });
      await term.waitExit({ timeout: 10000 });
      assert.equal((await term.state()).exited, 0);
    } finally {
      await term.closeQuiet();
    }
    const stdout = readFileSync(join(fx.cwd, 'session.raw'), 'utf8');
    assert.deepEqual([...stdout.matchAll(/\x1b\]9;4;(\d+);(\d+)\x07/g)].map(m => m.slice(1)),
      [['3', '0'], ['0', '0']]);
    const data = readFileSync(join(fx.cwd, 'stdout'), 'utf8');
    if (name === 'search') assert.equal(data, row);
    else assert.match(data, /10\.00%/);
    assert.ok(!data.includes('\x1b'));
    assert.ok(!readFileSync(join(fx.cwd, name + '.log'), 'utf8').includes('\x1b]9;4;'));
  }
});
