import assert from 'node:assert/strict';
import { spawnSync } from 'node:child_process';
import {
  mkdirSync, statSync, mkdtempSync, readFileSync, realpathSync, rmSync, symlinkSync, writeFileSync,
} from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import test from 'node:test';
import { fileURLToPath } from 'node:url';

const tool = fileURLToPath(new URL('./fixture_tool.mjs', import.meta.url));

function setup(t) {
  const cwd = realpathSync(mkdtempSync(join(tmpdir(), 'cloud139-fixtures-')));
  t.after(() => rmSync(cwd, { recursive: true, force: true }));
  function run(code, ...args) {
    const result = spawnSync(process.execPath, [tool, ...args], { cwd, encoding: 'utf8' });
    assert.equal(result.status, code, result.stderr);
  }
  return { cwd, run };
}

test('夹具包含分页文件、空目录、二进制和空文件，拒绝覆盖', t => {
  const { cwd, run } = setup(t);
  run(0, 'init', 'fixtures');
  run(1, 'init', 'fixtures');
  run(0, 'manifest', 'fixtures', '--output', 'out/manifest.json');
  const { files, directories } = JSON.parse(readFileSync(join(cwd, 'out/manifest.json'), 'utf8'));
  assert.equal(Object.keys(files).length, 270);
  assert.equal(directories.length, 24);
  const modified = name => statSync(join(cwd, 'fixtures/stability', name)).mtimeMs;
  assert.ok(modified('recent.txt') - modified('ready.txt') >= 86399000);
  assert.ok(directories.includes('tree/nested/empty'));
  assert.ok(files['paged/child/page-121.txt']);
  assert.ok(files['tree/nested/note with spaces.txt']);
  assert.equal(files['tree/nested/deep/data.bin'].size, 262144);
  assert.deepEqual(files['zero/empty.bin'], {
    size: 0, sha256: 'e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855',
  });
});

test('清单比较识别同长度的内容变化和空目录变化', t => {
  const { cwd, run } = setup(t);
  mkdirSync(join(cwd, 'tree'));
  const file = join(cwd, 'tree', '文 件');
  writeFileSync(file, 'AAAA');
  run(0, 'manifest', 'tree', '--output', 'a.json');
  run(0, 'manifest', 'tree', '--output', 'b.json');
  run(0, 'compare', 'a.json', 'b.json');
  writeFileSync(file, 'BBBB');
  run(0, 'manifest', 'tree', '--output', 'b.json');
  run(1, 'compare', 'a.json', 'b.json');
  writeFileSync(file, 'AAAA');
  mkdirSync(join(cwd, 'tree', 'empty'));
  run(0, 'manifest', 'tree', '--output', 'b.json');
  run(1, 'compare', 'a.json', 'b.json');
});

test('拒绝夹具、清单输入和输出路径中的符号链接', t => {
  const { cwd, run } = setup(t);
  mkdirSync(join(cwd, 'tree'));
  mkdirSync(join(cwd, 'target'));
  symlinkSync(join(cwd, 'target'), join(cwd, 'tree', 'link'), 'junction');
  run(1, 'init', 'tree/link/fixtures');
  run(1, 'manifest', 'tree', '--output', 'out.json');
  run(1, 'manifest', 'tree/link', '--output', 'out.json');
  run(1, 'manifest', 'target', '--output', 'tree/link/out.json');
});
