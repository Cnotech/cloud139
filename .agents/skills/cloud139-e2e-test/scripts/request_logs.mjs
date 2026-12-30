#!/usr/bin/env node
// 每次调用独立登记，保留 CLI 的终端交互和退出码。
import { spawnSync } from 'node:child_process';
import { mkdtempSync, realpathSync } from 'node:fs';
import { constants } from 'node:os';
import { join } from 'node:path';
import { fileURLToPath } from 'node:url';
import { parseArgs } from 'node:util';
import { analyze, rmSuccessCases, saveJson } from './analysis.mjs';

const commands = new Set([
  'interactive', 'login', 'share', 'quota', 'ls', 'search', 'upload', 'download', 'rm', 'mkdir', 'mv', 'cp', 'rename', 'sync',
]);

const usage = `用法
  node request_logs.mjs run --directory DIR --bin BIN --config FILE --case ID
    [--purpose case|setup|poll|verify|cleanup] [--expected-exit N] [--expect-clap-error]
    [--execute-list-limit N] [--request-limit [PHASE:]ENDPOINT=N]... -- COMMAND [ARGS...]
  node request_logs.mjs check-root --directory DIR --bin BIN --config FILE --case ID
    --name NAME --expect present|absent
  node request_logs.mjs analyze --directory DIR [--peak-limit N]`;

function nonnegative(value) {
  if (value === undefined) return null;
  if (!/^\d+$/.test(value) || !Number.isSafeInteger(Number(value))) {
    throw new Error('数值须为非负整数');
  }
  return Number(value);
}

function requestLimit(value) {
  const match = /^(?:(scan|execute|command):)?([/a-zA-Z0-9_.-]+)=(\d+)$/.exec(value);
  if (!match) throw new Error('请求预算须为 ENDPOINT=N 或 PHASE:ENDPOINT=N');
  return { phase: match[1] ?? null, endpoint: match[2], limit: nonnegative(match[3]) };
}

function parse(action, args) {
  const string = { type: 'string' };
  const common = { directory: string, help: { type: 'boolean', short: 'h' } };
  const invocation = { ...common, bin: string, config: string, case: string };
  const options = {
    run: {
      ...invocation, purpose: string, 'expected-exit': string, 'execute-list-limit': string,
      'expect-clap-error': { type: 'boolean' },
      'request-limit': { ...string, multiple: true },
    },
    'check-root': { ...invocation, name: string, expect: string },
    analyze: { ...common, 'peak-limit': string },
  };
  if (!Object.hasOwn(options, action)) throw new Error(usage);
  // 从子命令或分隔符开始原样转发，避免将 CLI 的选项误当成运行器参数。
  let argv = [];
  if (action === 'run') {
    const { tokens } = parseArgs({ args, options: options.run, strict: false, tokens: true });
    const start = tokens.find(token => token.kind === 'positional' || token.kind === 'option-terminator');
    if (start) {
      argv = args.slice(start.index + (start.kind === 'option-terminator' ? 1 : 0));
      args = args.slice(0, start.index);
    }
  }
  const { values } = parseArgs({ args, options: options[action] });
  if (values.help) return null;
  if (!values.directory) throw new Error('需要 --directory');
  if (action === 'analyze') return { directory: values.directory, peakLimit: nonnegative(values['peak-limit']) };
  if (!values.bin || !values.config || !/^[a-zA-Z0-9_.-]+$/.test(values.case ?? '')) {
    throw new Error('需要 --bin、--config 和有效的 --case 编号');
  }
  if (action === 'check-root') {
    if (!/^cloud139-e2e-[0-9a-f]{32}-personal$/.test(values.name ?? '')) {
      throw new Error('须提供本轮 UUID 目录名');
    }
    if (!['present', 'absent'].includes(values.expect)) throw new Error('需要 --expect present 或 absent');
  } else if (!argv.length) {
    throw new Error('需要 cloud139 命令参数');
  }

  if (values['expect-clap-error'] && (values['expected-exit'] !== '2' || argv.includes('login') ||
      values['request-limit'] || values['execute-list-limit'])) {
    throw new Error('参数解析拒绝仅适用于预期退出 2 且无请求预算的非登录命令');
  }
  const purpose = action === 'check-root' ? 'poll' : values.purpose ?? 'case';
  if (!['case', 'setup', 'poll', 'verify', 'cleanup'].includes(purpose)) throw new Error('调用用途无效');
  return {
    ...values, argv, purpose,
    expected_exit: nonnegative(values['expected-exit']) ?? 0,
    execute_list_limit: nonnegative(values['execute-list-limit']),
    request_limits: (values['request-limit'] ?? []).map(requestLimit),
  };
}

function invoke(options, argv, spawn) {
  const directory = mkdtempSync(join(options.directory, 'cmd-'));
  const metadata = {
    case: options.case, purpose: options.purpose,
    command: argv.find(value => commands.has(value)) ?? 'unknown',
    expected_exit: options.expected_exit,
    execute_list_limit: options.execute_list_limit,
    request_limits: options.request_limits,
    started_ms: Date.now(), exit: null,
  };
  const path = join(directory, 'invocation.json');
  saveJson(path, metadata);

  // 登录参数仅传给子进程。确认框和扫码始终沿用原来的 stdin 和 stderr。
  const clap = options['expect-clap-error'];
  const captureRm = options.purpose === 'case' && rmSuccessCases.has(options.case) && argv[0] === 'rm';
  const capture = captureRm || options.expect !== undefined;
  const result = spawn(options.bin, [
    '--config', options.config, '--log-file', join(directory, 'cli.log'), ...argv,
  ], { stdio: ['inherit', capture ? 'pipe' : 'inherit', clap ? 'pipe' : 'inherit'], maxBuffer: Infinity });
  if (result.error) throw new Error(`执行 cloud139 失败 (${result.error.code})`);
  metadata.exit = result.status ?? 128 + constants.signals[result.signal];
  if (clap) {
    // 保留原始诊断给调用方核对具体参数，台账只记是否确认 Clap 在初始化前退出。
    const text = result.stderr.toString('utf8');
    metadata.clap_error = metadata.exit === 2 && /^error: /m.test(text) && /^Usage: cloud139\b/m.test(text);
    process.stderr.write(result.stderr);
  } else if (metadata.exit === 0 && options.expected_exit === 0 &&
      /^(?:[a-z]+ )*(?:-h|--help|-V|--version)$/.test(argv.join(' '))) {
    metadata.clap_display = true;
  }
  if (captureRm) {
    // 只留存与本次目标完整匹配的单行结果，意外输出不写入台账。
    const line = `已移入回收站  ${argv.at(-1)}`;
    const output = result.stdout.toString('utf8');
    if (output === line + '\n' || output === line + '\r\n') metadata.rm_stdout = line;
    else if (output.length) metadata.rm_stdout_mismatch = true;
  }
  saveJson(path, metadata);
  if (captureRm) process.stdout.write(result.stdout);
  return { code: metadata.exit, output: result.stdout };
}

function checkRoot(options, spawn) {
  // 根目录条目只在内存中检查，解析错误也不能泄露响应片段。
  const seen = new Set();
  let total;
  for (let page = 1; ; page++) {
    const { code, output } = invoke(options, [
      'ls', '--format', 'json', '-p', String(page), '-s', '100', '/',
    ], spawn);
    if (code !== 0) throw new Error('读取根目录失败，无法确认目录状态');
    let data;
    try {
      data = JSON.parse(output);
    } catch {
      throw new Error('无法解析根目录分页结果');
    }
    if (data?.path !== '/' || data.page !== page || data.page_size !== 100 ||
        !Number.isSafeInteger(data.total) || data.total < 0 || !Array.isArray(data.items)) {
      throw new Error('根目录分页结果无效');
    }
    total ??= data.total;
    if (data.total !== total || data.items.length !== Math.min(100, total - seen.size)) {
      throw new Error('根目录总数变化或分页不完整');
    }
    for (const item of data.items) {
      const name = item?.name;
      if (typeof name !== 'string' || !name || seen.has(name)) {
        throw new Error('根目录条目缺少名称或重复，无法确认目录状态');
      }
      if (name === options.name && item.type !== 'folder') throw new Error('本轮目录名被非目录条目占用');
      seen.add(name);
    }
    if (seen.size === total) {
      const found = seen.has(options.name);
      console.log(`已核对根目录 ${page} 页，本轮目录${found ? '存在' : '不存在'}。`);
      return found === (options.expect === 'present') ? 0 : 1;
    }
  }
}

export function main([action, ...args], spawn = spawnSync) {
  let options;
  try {
    options = ['--help', '-h'].includes(action) ? null : parse(action, args);
    if (!options) {
      console.log(usage);
      return 0;
    }
    if (action === 'check-root') return checkRoot(options, spawn);
    if (action === 'run') return invoke(options, options.argv, spawn).code;
    analyze(options.directory, options.peakLimit);
    return 0;
  } catch (error) {
    console.error('请求日志处理失败', error.message);
    return !options || action === 'check-root' ? 2 : 1;
  }
}

if (process.argv[1] && realpathSync(process.argv[1]) === fileURLToPath(import.meta.url)) {
  process.exitCode = main(process.argv.slice(2));
}
