import assert from 'node:assert/strict';
import { mkdirSync, mkdtempSync, readdirSync, readFileSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import test from 'node:test';
import { main } from './request_logs.mjs';

const name = `cloud139-e2e-${'a'.repeat(32)}-personal`;
const first = Array.from({ length: 100 }, (_, n) => ({ name: `private-${n}`, type: 'file' }));
const page = (page, items, total = 101) => JSON.stringify({ path: '/', page, page_size: 100, total, items });
const read = path => JSON.parse(readFileSync(path, 'utf8'));

function workspace(t) {
  const dir = mkdtempSync(join(tmpdir(), 'cloud139-e2e-'));
  t.after(() => rmSync(dir, { recursive: true, force: true }));
  return dir;
}

// 用虚构输出替代 CLI，检查传给进程的参数和流重定向。
function run(t, caseId, args, results) {
  const dir = workspace(t);
  const calls = [];
  const messages = [];
  const output = [];
  const mocks = [
    t.mock.method(console, 'log', message => messages.push(message)),
    t.mock.method(console, 'error', (...parts) => messages.push(parts.join(' '))),
    t.mock.method(process.stdout, 'write', data => output.push(data)),
  ];
  let code;
  try {
    const [action, ...rest] = args;
    code = main([action, '--directory', dir, '--bin', 'cloud139', '--config', 'test.toml',
      '--case', caseId, ...rest], (bin, argv, options) => {
      const result = results[calls.length];
      calls.push({ bin, argv, options });
      if (result.log !== null) writeFileSync(argv[3], result.log ?? '');
      return { status: 0, ...result };
    });
  } finally {
    for (const mock of mocks) mock.mock.restore();
  }
  assert.equal(calls.length, results.length);
  for (const { bin, argv } of calls) {
    assert.equal(bin, 'cloud139');
    assert.deepEqual(argv.slice(0, 3), ['--config', 'test.toml', '--log-file']);
  }
  const records = readdirSync(dir).map(d => read(join(dir, d, 'invocation.json')));
  assert.equal(records.length, results.length);
  return { dir, code, calls, records, messages: messages.join('\n'), output: Buffer.concat(output).toString() };
}

function checkRoot(t, pages, expect, code) {
  const results = pages.map(data => data === null ? { status: 1 } : { stdout: Buffer.from(data) });
  const result = run(t, '12.3', ['check-root', '--name', name, '--expect', expect], results);
  assert.equal(result.code, code);
  assert.doesNotMatch(result.messages + result.output + JSON.stringify(result.records), /private-/);
  assert.ok(result.records.every(record => record.purpose === 'poll'));
  for (const [i, call] of result.calls.entries()) {
    assert.deepEqual(call.argv.slice(4), ['ls', '--format', 'json', '-p', String(i + 1), '-s', '100', '/']);
    assert.deepEqual(call.options.stdio, ['inherit', 'pipe', 'inherit']);
  }
}

test('根目录查重检查末页并区分预期相反', t => {
  const pages = [page(1, first), page(2, [{ name, type: 'folder' }])];
  checkRoot(t, pages, 'absent', 1);
  checkRoot(t, pages, 'present', 0);
});

test('完整读取才能确认根目录不存在', t => {
  checkRoot(t, [page(1, [], 0)], 'absent', 0);
  checkRoot(t, [page(1, first, 100)], 'present', 1);
  checkRoot(t, [page(1, first), page(2, [{ name: 'other', type: 'file' }])], 'absent', 0);
});

test('读取失败、缺页、重复项目、总数变化或同名文件均返回状态不明', t => {
  for (const last of [null, 'private-invalid', page(2, []), page(2, [first[0]]),
    page(2, [], 100), page(2, [{ name, type: 'file' }])]) {
    checkRoot(t, [page(1, first), last], 'absent', 2);
  }
});

function analyze(dir, ...args) {
  assert.equal(main(['analyze', '--directory', dir, ...args]), 0);
  return read(join(dir, 'analysis.json'));
}

function removal(t, id, args, stdout, status = 0) {
  const result = run(t, id, ['run', '--', ...args], [{ status, stdout: Buffer.from(stdout) }]);
  assert.equal(result.code, status);
  assert.equal(result.output, stdout);
  assert.deepEqual(result.calls[0].options.stdio, ['inherit', 'pipe', 'inherit']);
  const report = analyze(result.dir);
  assert.equal(report.invocations[0].exit, status);
  return { record: report.invocations[0], findings: report.findings.map(f => f.kind) };
}

test('完整转发并归档三种回收成功行', t => {
  for (const [id, args] of [
    ['10.2', ['rm', '/files/a.txt']], ['10.9', ['rm', '-r', '-y', '/empty']],
    ['10.12', ['rm', '-r', '--yes', '/tree']],
  ]) {
    const line = `已移入回收站  ${args.at(-1)}`;
    const { record, findings } = removal(t, id, args, line + (id === '10.9' ? '\r\n' : '\n'));
    assert.equal(record.rm_stdout, line);
    assert.deepEqual(findings, []);
  }
});

test('区分缺失和错误的成功行，不归档意外输出', t => {
  for (const stdout of ['', '已移入回收站  /wrong\n', '已移入回收站  /file\nextra\n']) {
    const { record, findings } = removal(t, '10.2', ['rm', '/file'], stdout);
    assert.equal(record.rm_stdout, undefined);
    assert.doesNotMatch(JSON.stringify(record), /wrong|extra/);
    assert.deepEqual(findings, [stdout ? 'unexpected_rm_stdout' : 'missing_rm_stdout']);
  }
});

test('保留失败退出码和信号退出码', t => {
  const { findings } = removal(t, '10.2', ['rm', '/file'], '', 1);
  assert.deepEqual(findings, ['unexpected_exit', 'missing_rm_stdout']);
  const interrupted = run(t, '10.1', ['run', '--', 'rm', '/file'], [{ status: null, signal: 'SIGINT' }]);
  assert.equal(interrupted.code, 130);
  assert.equal(interrupted.records[0].exit, 130);
});

test('其他命令继承终端且不记录登录参数', t => {
  for (const [id, args] of [
    ['10.1', ['rm', '/file']], ['10.2', ['ls', '/files']], ['1.2', ['login', 'qrcode']],
    ['1.2', ['login', '--token', 'private-credential']],
  ]) {
    const result = run(t, id, ['run', '--', ...args], [{}]);
    assert.deepEqual(result.calls[0].options.stdio, ['inherit', 'inherit', 'inherit']);
    assert.deepEqual(result.calls[0].argv.slice(4), args);
    assert.doesNotMatch(JSON.stringify(result.records), /rm_stdout|private-credential/);
  }
});

test('子命令之后的参数原样传递，不受运行器选项影响', t => {
  const args = ['rm', '-r', '--help'];
  const result = run(t, 'help', ['run', ...args], [{}]);
  assert.deepEqual(result.calls[0].argv.slice(4), args);
});

test('分析同步请求预算、滑动窗口峰值、限流、持续时间和缺失阶段', t => {
  const log = ['ts_ms=9 debug 开始同步 event=sync_phase_start phase=execute'];
  for (let i = 1; i <= 20; i++) {
    const start = i * 500;
    const fields = `request_id=${i} endpoint=/file/list`;
    log.push(`ts_ms=${start} debug 开始 API 请求 event=http_request_start ${fields}`);
    log.push(`ts_ms=${start+i} debug 结束 API 请求 event=http_request_end ${fields} ` +
      `elapsed_ms=${i} status=${i === 20 ? '429' : '200'} outcome=ok`);
  }
  log.push('ts_ms=12000 debug 结束同步 event=sync_phase_end phase=execute');
  const { dir } = run(t, '11.1', ['run', '--request-limit', '/file/list=20',
    '--request-limit', 'scan:/file/list=0', '--execute-list-limit', '19', '--', 'sync', '-r'],
  [{ log: log.join('\r\n') }]);
  const setup = join(dir, 'cmd-setup');
  mkdirSync(setup);
  writeFileSync(join(setup, 'invocation.json'), JSON.stringify({
    started_ms: 0, case: '11.1', purpose: 'setup', command: 'ls', exit: 0,
  }));
  writeFileSync(join(setup, 'cli.log'), log[1] + '\n');
  const report = analyze(dir, '--peak-limit', '1');
  assert.deepEqual(report.capture.by_purpose, { case: 1, setup: 1 });
  assert.match(readFileSync(join(dir, 'combined.log'), 'utf8'), /purpose=setup/);
  assert.equal(report.invocations.length, 1);
  assert.deepEqual(report.invocations[0].request_budget_results.map(r => r.status),
    ['passed', 'unverified', 'exceeded']);
  assert.deepEqual(report.endpoints['/file/list'], {
    attempts: 20, status: { 200: 19, 429: 1 }, outcomes: { ok: 20 },
    p95_ms: 19, max_ms: 20, peak_requests_in_one_second: 2,
  });
  assert.deepEqual(report.findings.map(f => f.kind),
    ['http_429', 'missing_budget_phase', 'request_limit', 'peak_limit']);
});

test('错误的请求预算在启动进程前被拒绝', t => {
  const result = run(t, '2.1', ['run', '--request-limit', '/file/list=-1', '--', 'ls'], []);
  assert.equal(result.code, 2);
});

test('交互同步按请求区分并发阶段，提前结束单独记录', t => {
  const log = [
    'ts_ms=1 debug 开始 API 请求 event=http_request_start request_id=1 endpoint=/file/list operation=sync phase=scan direction=upload',
    'ts_ms=2 debug 开始 API 请求 event=http_request_start request_id=2 endpoint=/file/list operation=sync phase=confirm direction=download',
    'ts_ms=3 debug 结束 API 请求 event=http_request_end request_id=2 endpoint=/file/list status=200 outcome=ok elapsed_ms=1',
    'ts_ms=4 debug 结束 API 请求 event=http_request_end request_id=1 endpoint=/file/list status=- outcome=dropped elapsed_ms=3',
  ];
  const { dir } = run(t, 'A07', ['run', '--', 'interactive', '--server'], [{ log: log.join('\n') }]);
  const report = analyze(dir);
  assert.deepEqual(report.invocations[0].requests.map(r => [r.phase, r.direction, r.count]),
    [['confirm', 'download', 1], ['scan', 'upload', 1]]);
  assert.deepEqual(report.findings.map(f => f.kind), ['request_dropped']);
});

test('日志豁免逐次核对 Clap 诊断，业务退出 2 仍须有日志', t => {
  t.mock.method(process.stderr, 'write', () => true);
  const args = ['run', '--expected-exit', '2', '--expect-clap-error', '--', 'sync', '--replace-directories', 'a', 'cloud:/b'];
  const error = { status: 2, log: null, stderr: Buffer.from('error: required --recursive\nUsage: cloud139 sync ...') };
  const valid = run(t, '11.11a', args, [error]);
  assert.deepEqual(analyze(valid.dir).findings, []);
  assert.ok(!JSON.stringify(valid.records).includes('recursive'));
  const invalid = run(t, '11.11a', args, [{ ...error, stderr: Buffer.from('仅递归上传支持替换同名云端目录') }]);
  assert.ok(analyze(invalid.dir).findings.some(row => row.kind === 'unexpected_clap_error'));
  const normal = run(t, '11.11a', args.filter(s => s !== '--expect-clap-error'), [error]);
  assert.ok(analyze(normal.dir).findings.some(row => row.kind === 'missing_log'));
  for (const argv of [['--help'], ['--version'], ['sync', '-h']]) {
    const result = run(t, '13.entry', ['run', '--', ...argv], [{ log: null }]);
    assert.deepEqual(analyze(result.dir).findings, []);
  }
});
