// 统一构建后按文件并行，每个文件内部保持终端场景串行。
import assert from 'node:assert/strict';
import { mkdirSync, readdirSync, writeFileSync } from 'node:fs';
import { join } from 'node:path';
import { run } from 'node:test';
import { fileURLToPath } from 'node:url';
import { parseArgs } from 'node:util';
import { platformExclusion } from '../coverage.mjs';
import { build, offlineBinary, workspace } from './fixture.mjs';

const { values, positionals } = parseArgs({
  allowPositionals: true,
  options: {
    prepare: { type: 'boolean' },
    evidence: { type: 'string' },
    concurrency: { type: 'string', default: '2' },
  },
});
const dir = fileURLToPath(new URL('./tests/', import.meta.url));
const available = readdirSync(dir).filter(file => file.endsWith('.test.mjs'));
const files = positionals.length ? positionals.map(name => name + '.test.mjs') : available;
assert.ok(files.length && files.every(file => available.includes(file)), '未知终端测试组');
assert.equal(files.length, new Set(files).size, '测试组重复');
const concurrency = Number(values.concurrency);
assert.ok(Number.isSafeInteger(concurrency) && concurrency > 0, '并发数须为正整数');
if (values.prepare) {
  console.log(build(workspace));
} else {
  process.env.CLOUD139_TUI_PREPARED = offlineBinary();
  if (values.evidence) mkdirSync(values.evidence, { recursive: true });
  const stream = run({ files: files.map(file => join(dir, file)), concurrency });
  let passed = 0;
  let failed = 0;
  let skipped = 0;
  for await (const { type, data } of stream) {
    if (type === 'test:stderr') process.stderr.write(data.message);
    if (type !== 'test:pass' && type !== 'test:fail') continue;
    const id = data.name.split(' ')[0];
    const status = type === 'test:fail' ? 'FAIL' : data.skip || data.todo ? 'SKIP' : 'PASS';
    if (status === 'SKIP' && platformExclusion(id)) continue;
    if (status === 'FAIL') {
      failed++;
      console.error(data.details.error);
    } else if (status === 'SKIP') skipped++;
    else passed++;
    console.log(status, data.name);
    if (values.evidence && /^[A-Za-z0-9_-]+(?:[.][A-Za-z0-9_-]+)+$/.test(id)) {
      const row = { id, status, duration_ms: data.details.duration_ms };
      writeFileSync(join(values.evidence, id + '.json'), JSON.stringify(row) + '\n', { flag: 'wx' });
    }
  }
  console.log(`通过 ${passed}，失败 ${failed}，跳过 ${skipped}`);
  if (!passed || failed) process.exitCode = 1;
}
