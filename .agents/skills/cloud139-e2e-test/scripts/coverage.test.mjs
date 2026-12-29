import test from 'node:test';
import assert from 'node:assert/strict';
import { execFileSync } from 'node:child_process';
import { fileURLToPath } from 'node:url';
import { mkdirSync, mkdtempSync, readFileSync, readdirSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { audit, checkCommandSchema, plan, verify } from './coverage.mjs';

test('命令矩阵核对实际子命令、参数和默认值，缺少导出时拒绝通过', () => {
  const matrix = { sync: { '@': ['1'], '--wait=15': ['1'], 'src!': ['1'] } };
  const check = schema => checkCommandSchema('running 1 test\nCLOUD139_CLI_SCHEMA=' + JSON.stringify(schema) + '\r\n', matrix);
  check({ sync: ['src!', '--wait=15'] });
  assert.throws(() => checkCommandSchema('running 0 tests', matrix), /未取得/);
  assert.throws(() => check({}), /命令变化/);
  assert.throws(() => check({ sync: [], ls: [] }), /命令变化/);
  assert.throws(() => check({ sync: ['src!', '--wait=0'] }), /sync 参数变化/);
  assert.throws(() => check({ sync: ['--wait=15'] }), /sync 参数变化/);
  assert.throws(() => check({ sync: ['src!', '--wait=15', '--new'] }), /sync 参数变化/);
});

function fixture(t, scope, tasks) {
  const dir = mkdtempSync(join(tmpdir(), 'cloud139-coverage-'));
  t.after(() => rmSync(dir, { recursive: true, force: true }));
  function put(path, value) {
    writeFileSync(join(dir, path), JSON.stringify(value));
  }
  for (const folder of ['results', 'tui', 'evidence', 'cmd-demo']) mkdirSync(join(dir, folder));
  put('plan.json', plan(scope, tasks));
  return { dir, put, verifyRun: () => verify(dir) };
}

test('不指定范围的命令行计划覆盖当前平台常规用例，包含真实登录、交互、性能与清理', t => {
  const dir = mkdtempSync(join(tmpdir(), 'cloud139-default-plan-'));
  t.after(() => rmSync(dir, { recursive: true, force: true }));
  const script = fileURLToPath(new URL('./coverage.mjs', import.meta.url));
  execFileSync(process.execPath, [script, 'plan', '--run-dir', dir]);
  const saved = JSON.parse(readFileSync(join(dir, 'plan.json'), 'utf8'));
  assert.deepEqual(saved, plan('full'));
  assert.equal(new Set([...saved.rows, ...saved.excluded].map(row => row.id)).size, audit());
  assert.equal(new Set(saved.rows.map(row => row.id)).size, saved.rows.length);
  for (const id of ['1.2', '1.8.text', 'real.tui.sync', 'perf.idle', 'perf.downloads', '12.5']) {
    assert.ok(saved.rows.some(row => row.id === id), id);
  }
  assert.deepEqual(readdirSync(dir).sort(), ['evidence', 'plan.json', 'results', 'tui']);
});

test('专项与平台互斥场景在计划前分流，不掩盖上传、受保护路径或真实交互', () => {
  const optional = ['A11.non-loopback', 'A12.remote', 'A04.drop'];
  assert.deepEqual(plan('special').rows.map(row => row.id), optional);
  assert.deepEqual(plan('special', ['T04']).rows.map(row => row.id), ['A04.drop']);
  assert.throws(() => plan('special', ['T02']));
  for (const platform of ['win32', 'darwin', 'linux']) {
    const { rows, excluded } = plan('full', [], platform);
    const [required, other] = platform === 'win32' ? ['windows', 'paste'] : ['paste', 'windows'];
    assert.deepEqual(excluded.map(row => row.id), [...optional, 'TUI-A04.' + other]);
    assert.ok(excluded.every(row => row.reason && !rows.some(item => item.id === row.id)));
    for (const id of ['TUI-A04.' + required, 'A04.upload', 'A12.protected', 'real.tui.sync']) {
      assert.ok(rows.some(row => row.id === id), id);
    }
  }
});

test('从标准输入导入覆盖模块只读取计划，不触发命令行入口', () => {
  const url = new URL('./coverage.mjs', import.meta.url);
  const output = execFileSync(process.execPath, ['--input-type=module', '-'], {
    input: `import { plan } from ${JSON.stringify(url.href)}; console.log(plan().rows.length)`,
    encoding: 'utf8',
  });
  assert.equal(Number(output), plan().rows.length);
});

test('跳过真实环境只去除真实任务，保留全部离线与终端场景', () => {
  const all = plan().rows;
  assert.deepEqual(plan('offline').rows, all.filter(row => !row.task.startsWith('R')));
  assert.deepEqual(plan('real').rows, all.filter(row => row.task.startsWith('R')));
  assert.throws(() => plan('offline', ['R04']));
  assert.throws(() => plan('cli', ['O01', 'O01']));
  assert.throws(() => audit(undefined, { ls: { '@': ['missing.id'] } }));
});

test('容量专项只初始化身份和本地收尾，上传和基线同组', () => {
  const ids = plan('real', ['RQ']).rows.map(row => row.id);
  assert.deepEqual(ids, ['1.1', '1.2', '1.8.text', '1.8.json', '1.8.ndjson', '12.4', '12.5']);
  const upload = plan('real', ['R03']).rows;
  assert.ok(['3.1', '4.3'].every(id => upload.some(row => row.task === 'R03' && row.id === id)));
  assert.ok(['1.5', '1.6', '12.2'].every(id => upload.some(row => row.id === id)));
});

test('缺少证据、缺少断言、错组、重复和计划外结果均不能通过', t => {
  const { put, verifyRun } = fixture(t, 'cli', ['O09']);
  const row = { id: 'clean.startup', status: 'PASS', assertions: { matched: true }, evidence: ['evidence/exit.log'] };
  const save = (...results) => put('results/O09.json', { task: 'O09', results });
  save(row);
  assert.equal(verifyRun().executed, 0);
  put('evidence/exit.log', { exit: 0 });
  assert.equal(verifyRun().rows[0].status, 'MISSING_ASSERTION');
  row.assertions.state = true;
  save(row);
  assert.equal(verifyRun().passed, 1);
  save(row, row);
  assert.throws(verifyRun, /重复/);
  save({ ...row, id: '13.2' });
  assert.throws(verifyRun, /计划外/);
  save({ ...row, evidence: ['../secret'] });
  assert.equal(verifyRun().passed, 0);
  save();
  put('results/O08.json', { task: 'O08', results: [row] });
  assert.throws(verifyRun, /归属/);
});

test('真实回执逐条检查退出码，不能隐去同一用例中的失败', t => {
  const { put, verifyRun } = fixture(t, 'real', ['RQ']);
  const id = '1.8.text';
  const row = { id, status: 'PASS', assertions: { exit: true, output: true, requests: true },
    evidence: ['cmd-demo/invocation.json'] };
  put('results/RQ.json', { task: 'RQ', results: [row] });
  put('cmd-demo/invocation.json', { case: id, expected_exit: 0, exit: 1 });
  assert.equal(verifyRun().executed, 1);
  assert.equal(verifyRun().passed, 0);
  put('cmd-demo/invocation.json', { case: id, expected_exit: 0, exit: 0 });
  assert.equal(verifyRun().passed, 1);
  put('analysis.json', { findings: [{ case: id, kind: 'request_limit' }] });
  assert.equal(verifyRun().passed, 0);
});

test('全量离线加真实容量不派发任何云端写操作', () => {
  const rows = plan('full', ['RQ']).rows;
  assert.deepEqual(rows.filter(row => !row.task.startsWith('R')), plan('offline').rows);
  assert.deepEqual(rows.filter(row => row.task.startsWith('R')), plan('real', ['RQ']).rows);
});

test('终端测试直接消费运行器事件，漏跑和意外跳过不会通过', t => {
  const { put, verifyRun } = fixture(t, 'automation', ['T04']);
  put('tui/TUI-A04.selector.json', { id: 'TUI-A04.selector', status: 'SKIP', duration_ms: 1 });
  assert.equal(verifyRun().executed, 0);
  assert.equal(verifyRun().rows.at(-1).status, 'BLOCKED');
  put('tui/TUI-A04.selector.json', { id: 'TUI-A04.selector', status: 'PASS', duration_ms: 44 });
  assert.equal(verifyRun().passed, 1);
  assert.equal(verifyRun().gaps.length, 1);
  put('results/T04.json', { task: 'T04', results: [{ id: verifyRun().gaps[0].id, status: 'PASS' }] });
  assert.throws(verifyRun, /运行器/);
});

test('登录准备不能接受重复登录或预期失败的凭据', t => {
  const { dir, put, verifyRun } = fixture(t, 'real', ['RQ']);
  const row = { id: '1.2', status: 'PASS', assertions: { isolation: true, result: true },
    evidence: ['cmd-demo/invocation.json'] };
  put('results/R01.json', { task: 'R01', results: [row] });
  const login = { case: row.id, command: 'login', expected_exit: 0, exit: 0 };
  put('cmd-demo/invocation.json', { ...login, expected_exit: 1, exit: 1 });
  assert.equal(verifyRun().passed, 0);
  put('cmd-demo/invocation.json', login);
  assert.equal(verifyRun().passed, 1);
  mkdirSync(join(dir, 'cmd-repeat'));
  put('cmd-repeat/invocation.json', login);
  assert.equal(verifyRun().passed, 0);
});
