// 合并所有用途的日志，仅统计被测命令的请求和预算。
import {
  closeSync, openSync, readdirSync, readFileSync, statSync, writeFileSync,
} from 'node:fs';
import { join } from 'node:path';

export const rmSuccessCases = new Set(['10.2', '10.9', '10.12']);

export function saveJson(path, data) {
  writeFileSync(path, JSON.stringify(data, null, 2) + '\n');
}

function increment(counts, key) {
  counts[key] = (counts[key] ?? 0) + 1;
}

function peakPerSecond(timestamps) {
  timestamps.sort((a, b) => a - b);
  let first = 0;
  let peak = 0;
  for (const [last, current] of timestamps.entries()) {
    while (current - timestamps[first] >= 1000) first++;
    peak = Math.max(peak, last - first + 1);
  }
  return peak;
}

function checkBudgets(metadata, requests, completed, hasLog, flag) {
  const limits = [...(metadata.request_limits ?? [])];
  if (metadata.execute_list_limit != null) {
    limits.push({ phase: 'execute', endpoint: '/file/list', limit: metadata.execute_list_limit });
  }
  return limits.map(limit => {
    const { phase, endpoint } = limit;
    const count = requests
      .filter(r => r.endpoint === endpoint && (phase === null || r.phase === phase))
      .reduce((sum, r) => sum + r.count, 0);
    let status = 'passed';
    if (count > limit.limit) {
      flag('request_limit', { ...limit, count });
      status = 'exceeded';
    } else if (!hasLog || metadata.exit === null) {
      status = 'unverified';
    } else if (metadata.command === 'interactive'
      ? ['scan', 'execute', 'confirm'].includes(phase) && !requests.some(r => r.phase === phase)
      : ['scan', 'execute'].includes(phase) && !completed.has(phase)) {
      flag('missing_budget_phase', limit);
      status = 'unverified';
    }
    return { ...limit, count, status };
  });
}

function fields(message) {
  const event = Object.create(null);
  for (const field of message.split(/\s+/)) {
    const index = field.indexOf('=');
    if (index > 0) event[field.slice(0, index)] = field.slice(index + 1);
  }
  return event;
}

function readCase(invocation, metadata, log, stats, findings) {
  function flag(kind, details) {
    findings.push({ invocation, case: metadata.case, kind, ...details });
  }
  if (metadata.exit !== metadata.expected_exit) {
    flag('unexpected_exit', { expected: metadata.expected_exit, actual: metadata.exit });
  }
  if (rmSuccessCases.has(metadata.case) && metadata.command === 'rm' && !metadata.rm_stdout) {
    flag(metadata.rm_stdout_mismatch ? 'unexpected_rm_stdout' : 'missing_rm_stdout');
  }
  if (metadata.clap_error === false) flag('unexpected_clap_error');
  if (log === null && !metadata.clap_error && !metadata.clap_display && metadata.command !== 'clean') {
    flag('missing_log');
  }

  const levels = { warn: 0, error: 0 };
  const pending = new Map();
  const seen = new Set();
  const completed = new Set();
  const groups = new Map();
  let phase = 'command';

  for (const [index, text] of (log ?? '').split('\n').entries()) {
    const parts = /^\s*\S+\s+(\S+)\s+(.+)$/.exec(text);
    if (!parts) continue;
    const [, level, message] = parts;
    if (level === 'warn' || level === 'error') levels[level]++;
    if (level !== 'debug') continue;
    if (/^(开始|结束)同步/.test(message)) {
      const event = fields(message);
      if (event.event === 'sync_phase_start') phase = event.phase ?? 'command';
      if (event.event === 'sync_phase_end') {
        if (event.phase === phase) completed.add(phase);
        phase = 'command';
      }
      continue;
    }
    if (!/^(开始|结束) API 请求 /.test(message)) continue;

    const event = fields(text);
    const { endpoint, status, outcome } = event;
    const line = index + 1;
    const request_id = Number(event.request_id);
    const timestamp = Number(event.ts_ms);
    if (!endpoint || !/^\d+$/.test(event.request_id) || !/^\d+$/.test(event.ts_ms)
        || !Number.isSafeInteger(request_id) || !Number.isSafeInteger(timestamp)) {
      flag('invalid_request_event', { line });
      continue;
    }
    if (event.event === 'http_request_start') {
      if (seen.has(request_id)) {
        flag('duplicate_request_id', { line, request_id });
        continue;
      }
      seen.add(request_id);
      pending.set(request_id, endpoint);
      // 交互服务并发执行多个阶段，按请求自己的标记统计。
      const requestPhase = event.operation === 'sync' ? event.phase ?? phase : phase;
      const direction = event.direction;
      const key = `${requestPhase}\0${endpoint}\0${direction ?? ''}`;
      if (!groups.has(key)) groups.set(key, { phase: requestPhase, direction, endpoint, timestamps: [] });
      groups.get(key).timestamps.push(timestamp);
      if (!stats.has(endpoint)) {
        stats.set(endpoint, {
          timestamps: [], durations: [], status: Object.create(null), outcomes: Object.create(null),
        });
      }
      stats.get(endpoint).timestamps.push(timestamp);
    } else if (event.event === 'http_request_end') {
      const elapsed_ms = Number(event.elapsed_ms);
      if (!event.elapsed_ms || !Number.isFinite(elapsed_ms) || elapsed_ms < 0) {
        flag('invalid_request_event', { line });
        continue;
      }
      const start = pending.get(request_id);
      pending.delete(request_id);
      if (start !== endpoint) {
        flag('unmatched_request_end', { line, request_id });
        continue;
      }
      if (!status || !outcome) {
        flag('invalid_request_event', { line });
        continue;
      }
      const data = stats.get(endpoint);
      increment(data.status, status);
      increment(data.outcomes, outcome);
      data.durations.push(elapsed_ms);
      if (outcome === 'dropped' && status === '-') {
        flag('request_dropped', { endpoint, request_id, elapsed_ms });
      } else if (status === '429' || outcome !== 'ok') {
        flag(status === '429' ? 'http_429' : 'request_failure',
          { endpoint, request_id, status, outcome, elapsed_ms });
      }
    } else {
      flag('invalid_request_event', { line });
    }
  }

  for (const [request_id, endpoint] of pending) flag('missing_request_end', { endpoint, request_id });
  if (levels.warn || levels.error) {
    flag('diagnostics', {
      warnings: levels.warn, errors: levels.error,
      expected_failure: metadata.exit === metadata.expected_exit && metadata.exit !== 0,
    });
  }
  const requests = [...groups.keys()].sort().map(key => {
    const { phase, direction, endpoint, timestamps } = groups.get(key);
    return { phase, direction, endpoint, count: timestamps.length, peak_requests_in_one_second: peakPerSecond(timestamps) };
  });
  return {
    invocation, ...metadata,
    request_budget_results: checkBudgets(metadata, requests, completed, log !== null, flag),
    requests,
  };
}

export function analyze(directory, peakLimit) {
  const invocations = [];
  const issues = [];
  for (const name of readdirSync(directory)) {
    if (!name.startsWith('cmd-')) continue;
    try {
      const metadata = JSON.parse(readFileSync(join(directory, name, 'invocation.json'), 'utf8'));
      if (!metadata?.purpose || !Number.isFinite(metadata.started_ms)) throw new Error('调用记录不完整');
      invocations.push({ name, metadata });
    } catch {
      issues.push({ invocation: name, kind: 'missing_or_invalid_metadata' });
    }
  }
  if (!invocations.length && !issues.length) throw new Error('本轮没有已登记的 CLI 调用');

  const stats = new Map();
  const findings = [];
  const runs = [];
  const by_purpose = Object.create(null);
  const merged = openSync(join(directory, 'combined.log'), 'w');
  try {
    invocations.sort((a, b) => a.metadata.started_ms - b.metadata.started_ms);
    for (const { name, metadata } of invocations) {
      const { purpose, command, exit } = metadata;
      increment(by_purpose, purpose);
      writeFileSync(merged, `\n--- invocation=${name} case=${metadata.case} ` +
        `purpose=${purpose} command=${command} exit=${exit ?? 'None'} ---\n`);
      const path = join(directory, name, 'cli.log');
      const log = statSync(path, { throwIfNoEntry: false })?.isFile()
        ? readFileSync(path, 'utf8').replace(/\r\n?/g, '\n') : null;
      if (log !== null) writeFileSync(merged, log);
      if (purpose === 'case') runs.push(readCase(name, metadata, log, stats, findings));
    }
  } finally {
    closeSync(merged);
  }

  const endpoints = Object.create(null);
  for (const endpoint of [...stats.keys()].sort()) {
    const { durations, timestamps, status, outcomes } = stats.get(endpoint);
    durations.sort((a, b) => a - b);
    const peak = peakPerSecond(timestamps);
    endpoints[endpoint] = {
      attempts: timestamps.length, status, outcomes,
      p95_ms: durations[Math.ceil(durations.length * 0.95) - 1] ?? null,
      max_ms: durations.at(-1) ?? null,
      peak_requests_in_one_second: peak,
    };
    if (peakLimit != null && peak > peakLimit) {
      findings.push({ kind: 'peak_limit', endpoint, count: peak, limit: peakLimit });
    }
  }
  const path = join(directory, 'analysis.json');
  saveJson(path, {
    scope: 'case', capture: { by_purpose, issues }, invocations: runs, endpoints, findings,
  });
  console.log(`已归档 ${invocations.length} 次 CLI 调用，分析 ${runs.length} 次用例主命令，${findings.length} 条待核对记录。`);
  console.log(path);
}
