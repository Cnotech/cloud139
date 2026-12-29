#!/usr/bin/env node
// 用例归属来自任务表，执行结果来自本轮的子代理回执或终端测试事件。
import assert from 'node:assert/strict';
import { execFileSync } from 'node:child_process';
import { existsSync, mkdirSync, readFileSync, readdirSync, realpathSync, statSync, writeFileSync } from 'node:fs';
import { join, relative, resolve, isAbsolute } from 'node:path';
import { fileURLToPath } from 'node:url';
import { parseArgs } from 'node:util';

const root = fileURLToPath(new URL('../', import.meta.url));
const read = file => JSON.parse(readFileSync(file, 'utf8'));
const save = (file, data, flag = 'w') => writeFileSync(file, JSON.stringify(data, null, 2) + '\n', { flag });
const tasks = read(join(root, 'cases/tasks.json'));
const cli = read(join(root, 'cases/cli.json'));
const statuses = ['PASS', 'FAIL', 'BLOCKED', 'NOT_RUN', 'MISSING_ASSERTION', 'MANUAL_REQUIRED', 'NOT_APPLICABLE'];

export function audit(catalog = tasks, matrix = cli) {
  const ids = new Set();
  const groups = [];
  const documented = new Set();
  for (const [task, item] of Object.entries(catalog)) {
    const doc = readFileSync(join(root, 'references', item.doc), 'utf8');
    assert.ok(item.checks.length && item.checks.every(Boolean), task + ' 缺少断言');
    for (const id of [...item.cases, ...item.special ?? [], ...item.tests ?? []]) {
      assert.ok(/^[\w-]+(?:[.][\w-]+)+$/.test(id) && !ids.has(id), '重复或无效编号 ' + id);
      ids.add(id);
    }
    for (const [, id] of doc.matchAll(/^\| (\d+\.\d+[a-z]?) \|/gm)) documented.add(id);
    for (const id of item.cases.filter(value => /^\d+\.\d+[a-z]?$/.test(value))) {
      assert.ok(doc.includes(id), task + ' 文档未提及 ' + id);
    }
    if (item.group) {
      groups.push(item.group + '.test.mjs');
      const source = readFileSync(join(root, 'scripts/tui/tests', item.group + '.test.mjs'), 'utf8');
      for (const [, id] of source.matchAll(/^\s*test\(['"]([^ ]+) /gm)) {
        assert.ok(item.tests.includes(id), task + ' 缺少终端用例 ' + id);
      }
    }
  }
  const files = readdirSync(join(root, 'scripts/tui/tests')).filter(name => name.endsWith('.test.mjs'));
  assert.deepEqual(groups.sort(), files.sort(), '终端文件与任务表不一致');
  // 这些行将准备阶段或危险输入指向离线用例。
  const links = { '1.4': '1.4.read', '1.7': '1.7.json', '10.6': '13.1' };
  for (const id of documented) assert.ok(ids.has(links[id] ?? id), '矩阵缺少 ' + id);
  for (const [command, args] of Object.entries(matrix)) {
    assert.ok(args['@']?.length, command + ' 缺少用例');
    for (const [option, refs] of Object.entries(args)) {
      assert.ok(Array.isArray(refs) && refs.length && refs.every(id => ids.has(id)), command + ' ' + option + ' 引用了无效用例');
    }
  }
  return ids.size;
}

export function platformExclusion(id, platform = process.platform) {
  if (platform === 'win32' && id === 'TUI-A04.paste') return 'Windows 使用 ConPTY 路径输入';
  if (platform !== 'win32' && id === 'TUI-A04.windows') return '仅适用 Windows ConPTY';
}

export function plan(scope = 'full', selected = [], platform = process.platform) {
  const scopes = { full: 'ROT', real: 'R', offline: 'OT', interactive: 'T', cli: 'O', automation: 'T', special: 'T' };
  assert.ok(Object.hasOwn(scopes, scope), '未知范围 ' + scope);
  const available = Object.keys(tasks).filter(key => scopes[scope].includes(key[0])
    && (scope !== 'special' || tasks[key].special?.length));
  const keys = new Set(selected.length ? selected : available);
  if (scope === 'full' && selected.length) {
    for (const task of available.filter(key => !key.startsWith('R'))) keys.add(task);
  }
  assert.equal(new Set(selected).size, selected.length, '任务重复');
  for (const key of keys) assert.ok(available.includes(key), '任务不在范围内 ' + key);
  const cloud = [...keys].filter(key => key.startsWith('R'));
  const tree = cloud.some(key => !['R01', 'RQ', 'R12'].includes(key));
  if (cloud.length) {
    keys.add('R01');
    keys.add('R12');
  }
  const rows = [];
  const excluded = [];
  for (const [task, item] of Object.entries(tasks)) {
    if (!keys.has(task)) continue;
    if (scope === 'special') {
      for (const id of item.special) rows.push({ task, id, checks: item.checks });
      continue;
    }
    if (scope !== 'automation') {
      for (const id of item.special ?? []) excluded.push({ task, id, reason: '可选环境专项' });
      for (const id of item.cases) {
        if (!tree && ['1.5', '1.6', '12.1', '12.2', '12.3'].includes(id)) continue;
        rows.push({ task, id, checks: item.checks });
      }
    }
    for (const id of item.tests ?? []) {
      const reason = platformExclusion(id, platform);
      if (reason) excluded.push({ task, id, reason });
      else rows.push({ task, id, group: item.group });
    }
  }
  assert.ok(rows.length, '范围内没有用例');
  return { scope, selected, platform, rows, excluded };
}

function validEvidence(directory, path) {
  if (typeof path !== 'string' || !path || isAbsolute(path)) return false;
  const file = join(directory, path);
  if (!existsSync(file)) return false;
  const local = relative(realpathSync(directory), realpathSync(file));
  if (local.startsWith('..') || isAbsolute(local) || !/^(evidence|cmd-[\w-]+)[/\\]/.test(local)) return false;
  const stat = statSync(file);
  return stat.isFile() && stat.size > 0;
}

function collectInvocations(directory) {
  const groups = new Map();
  for (const name of readdirSync(directory).filter(name => /^cmd-[\w-]+$/.test(name))) {
    const path = join(name, 'invocation.json');
    if (!validEvidence(directory, path)) continue;
    const row = read(join(directory, path));
    if (!groups.has(row.case)) groups.set(row.case, []);
    groups.get(row.case).push(row);
  }
  return groups;
}

function evaluate(directory, planned, result, invocations, findings) {
  if (!result) return 'NOT_RUN';
  const { id, group, checks } = planned;
  if (group) {
    if (['BLOCKED', 'NOT_RUN'].includes(result.status) && result.reason?.trim()) return result.status;
    if (result.status === 'SKIP') return 'BLOCKED';
    if (!['PASS', 'FAIL'].includes(result.status) || !Number.isFinite(result.duration_ms)) return 'MISSING_ASSERTION';
    return result.status;
  }
  assert.ok(statuses.includes(result.status), '状态无效 ' + id);
  if (!['PASS', 'FAIL'].includes(result.status)) {
    assert.ok(result.reason?.trim(), '缺少原因 ' + id);
    return result.status;
  }
  if (!Array.isArray(result.evidence) || !result.evidence.length ||
      !result.evidence.every(path => validEvidence(directory, path))) return 'MISSING_ASSERTION';
  if (result.status === 'FAIL') return 'FAIL';
  if (Object.values(result.assertions ?? {}).some(value => value === false)) return 'FAIL';
  if (checks.some(key => result.assertions?.[key] !== true)) return 'MISSING_ASSERTION';
  // 真实业务命令须与运行器的实际调用相符，保留预期的非零退出。
  if (planned.task.startsWith('R') && (checks.includes('exit') || ['1.2', '1.5', '1.6', '12.2', '12.3'].includes(id))) {
    if (!invocations.length || invocations.some(row => !Number.isInteger(row.exit))) return 'MISSING_ASSERTION';
    if (invocations.some(row => row.expected_exit !== row.exit)) return 'FAIL';
    if (id === '1.2' && (invocations.length !== 1 || invocations[0].command !== 'login' ||
        invocations[0].exit !== 0)) return 'FAIL';
    if (findings.some(row => row.case === id && ['request_limit', 'unexpected_rm_stdout', 'unexpected_clap_error'].includes(row.kind))) return 'FAIL';
    if (findings.some(row => row.case === id && ['missing_log', 'missing_rm_stdout', 'missing_budget_phase'].includes(row.kind))) return 'MISSING_ASSERTION';
  }
  return 'PASS';
}

export function verify(directory) {
  const saved = read(join(directory, 'plan.json'));
  const expected = plan(saved.scope, saved.selected, saved.platform);
  assert.deepEqual(saved, expected, '计划或用例定义已变化，请核对本轮快照');
  const byId = new Map(saved.rows.map(row => [row.id, row]));
  const results = new Map();
  for (const folder of ['results', 'tui']) {
    const path = join(directory, folder);
    if (!existsSync(path)) continue;
    for (const file of readdirSync(path).filter(name => name.endsWith('.json'))) {
      const data = read(join(path, file));
      const terminal = folder === 'tui';
      const task = file.slice(0, -5);
      if (!terminal) assert.ok(data.task === task && Array.isArray(data.results), '任务回执无效 ' + file);
      for (const row of terminal ? [data] : data.results) {
        const item = byId.get(row.id);
        assert.ok(item && !results.has(row.id), '重复或计划外用例 ' + row.id);
        assert.ok(terminal ? item.group && task === row.id : item.task === task, '用例归属错误 ' + row.id);
        if (!terminal && item.group) assert.ok(['BLOCKED', 'NOT_RUN'].includes(row.status), '终端结果须来自运行器');
        results.set(row.id, row);
      }
    }
  }
  const invocations = collectInvocations(directory);
  const analysis = join(directory, 'analysis.json');
  const findings = existsSync(analysis) ? read(analysis).findings : [];
  const rows = saved.rows.map(item => {
    const result = results.get(item.id);
    const status = evaluate(directory, item, result, invocations.get(item.id) ?? [], findings);
    return { task: item.task, id: item.id, status, reason: result?.reason };
  });
  const applicable = rows.filter(row => row.status !== 'NOT_APPLICABLE');
  const executed = applicable.filter(row => ['PASS', 'FAIL'].includes(row.status));
  const gaps = applicable.filter(row => row.status !== 'PASS');
  return { scope: saved.scope, platform: saved.platform, excluded: saved.excluded, total: rows.length, applicable: applicable.length,
    executed: executed.length, passed: executed.filter(row => row.status === 'PASS').length,
    gaps, rows };
}

export function checkCommandSchema(output, matrix = cli) {
  const schema = output.match(/^CLOUD139_CLI_SCHEMA=(.+)$/m);
  assert.ok(schema, '未取得 Clap 命令定义');
  const actual = JSON.parse(schema[1]);
  assert.deepEqual(Object.keys(actual).sort(), Object.keys(matrix).sort(), '命令变化后请同步 cases/cli.json');
  for (const [command, fields] of Object.entries(actual)) {
    const expected = Object.keys(matrix[command]).filter(key => key !== '@');
    assert.deepEqual(fields.sort(), expected.sort(), command + ' 参数变化后请同步 cases/cli.json');
  }
}

function main() {
  const { positionals: [action], values } = parseArgs({ allowPositionals: true, options: {
    'run-dir': { type: 'string' }, scope: { type: 'string' }, tasks: { type: 'string' },
  } });
  const total = audit();
  if (action === 'check') {
    const output = execFileSync('cargo', ['test', '--locked', '--offline', '-p', 'cloud139-cli', '--bin', 'cloud139',
      'tests::command_schema_test::command_schema', '--', '--exact', '--show-output'], { cwd: resolve(root, '../../..'), encoding: 'utf8' });
    checkCommandSchema(output);
    console.log(`登记 ${total} 个场景，${Object.keys(tasks).length} 个任务。`);
    return;
  }
  assert.ok(values['run-dir'], '需要 --run-dir');
  const directory = resolve(values['run-dir']);
  if (action === 'plan') {
    const data = plan(values.scope, values.tasks?.split(','));
    mkdirSync(directory, { recursive: true });
    for (const name of ['results', 'tui', 'evidence']) {
      const path = join(directory, name);
      assert.ok(!existsSync(path) || !readdirSync(path).length, '请使用本轮新目录');
      mkdirSync(path, { recursive: true });
    }
    save(join(directory, 'plan.json'), data, 'wx');
    console.log(`计划 ${data.rows.length} 个场景，另列 ${data.excluded.length} 个平台或环境专项。`);
    return;
  }
  assert.ok(['verify', 'missing', 'report'].includes(action), '使用 check、plan、verify、missing 或 report');
  const result = verify(directory);
  const rate = result.applicable ? (100 * result.executed / result.applicable).toFixed(1) + '%' : '无适用项';
  const summary = `范围 ${result.scope}（${result.platform}），另列 ${result.excluded.length}，计划 ${result.total}，适用 ${result.applicable}，执行 ${result.executed}（${rate}），通过 ${result.passed}`;
  console.log(summary);
  for (const row of result.gaps) console.log(row.task, row.id, row.status);
  if (action !== 'missing') {
    save(join(directory, 'coverage.json'), result);
    writeFileSync(join(directory, 'report.md'), ['# E2E 回归', '', summary, '',
      '| 任务 | 用例 | 状态 |', '| --- | --- | --- |',
      ...result.rows.map(row => `| ${row.task} | ${row.id} | ${row.status} |`), '',
      ...(result.excluded.length ? ['## 未纳入本轮计划', '',
        ...result.excluded.map(row => `- ${row.task} ${row.id}（${row.reason}）`), ''] : [])].join('\n'));
  }
  if (result.gaps.length || !result.executed) process.exitCode = 1;
}

if (process.argv[1] && existsSync(process.argv[1]) && realpathSync(process.argv[1]) === fileURLToPath(import.meta.url)) {
  try { main(); } catch (error) {
    console.error(error.message);
    process.exitCode = 2;
  }
}
