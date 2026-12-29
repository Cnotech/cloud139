import assert from 'node:assert/strict';
import { mkdirSync, writeFileSync } from 'node:fs';
import { join } from 'node:path';
import { fixture, offlineBinary } from './fixture.mjs';
import { terminal } from './session.mjs';

export const bin = offlineBinary();

// 只导出指定离线场景的终端字符，不记录输入事件和启动参数。
export async function frame(term, name) {
  const text = (await term.state()).text;
  const dir = process.env.CLOUD139_TUI_FRAMES;
  if (dir) {
    mkdirSync(dir, { recursive: true });
    writeFileSync(join(dir, name + '.txt'), text + '\n');
  }
  return text;
}

export async function runCase(t, options, work) {
  const fx = await fixture(options);
  const terminals = [];
  function session(...args) {
    const result = terminal(fx, ...args);
    terminals.push(result);
    return result;
  }
  try {
    await work(fx, session);
  } catch (error) {
    fx.preserve = true;
    throw error;
  } finally {
    for (const term of terminals.reverse()) await term.close();
    await fx.close();
  }
}

export function checkRows(text, first, second, stride) {
  const rows = text.split('\n');
  const y = rows.findIndex(row => row.includes(first));
  assert.ok(y >= 0 && rows[y + stride]?.includes(second), `${first} 与 ${second} 的起始行应相差 ${stride} 行`);
}
