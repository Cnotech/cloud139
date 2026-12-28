#!/usr/bin/env node
// 只操作本地夹具，独立核对目录、文件大小和内容。
import { createHash } from 'node:crypto';
import {
  createReadStream, lstatSync, utimesSync, mkdirSync, readdirSync, readFileSync, writeFileSync,
} from 'node:fs';
import { dirname, join, resolve } from 'node:path';
import { isDeepStrictEqual, parseArgs } from 'node:util';

function rejectLinks(path) {
  for (let current = resolve(path); ; current = dirname(current)) {
    if (lstatSync(current, { throwIfNoEntry: false })?.isSymbolicLink()) {
      throw new Error(`拒绝使用符号链接 ${current}`);
    }
    if (current === dirname(current)) return;
  }
}

function initialize(root) {
  rejectLinks(root);
  mkdirSync(root, { recursive: true });
  if (readdirSync(root).length) throw new Error('夹具目录必须为空');

  function write(name, data) {
    const path = join(root, name);
    mkdirSync(dirname(path), { recursive: true });
    writeFileSync(path, data, { flag: 'wx' });
  }

  write('files/a.txt', 'one\n');
  write('files/b.txt', 'two\n');
  write('files/blocker.bin', 'blocker\n');
  write('other-files/a.txt', 'old target\n');
  write('tree/root.txt', 'root payload\n');
  write('tree/nested/note with spaces.txt', 'nested payload\n');
  const bytes = Buffer.from(Array.from({ length: 256 }, (_, i) => i));
  write('tree/nested/deep/data.bin', Buffer.alloc(256 * 1024, bytes));
  write('same-v1/same.bin', 'AAAA');
  write('same-v2/same.bin', 'BBBB');
  write('duplicates/left/shared.txt', 'left');
  write('duplicates/right/shared.txt', 'rght');
  write('tree-as-file/tree', 'file blocking a directory\n');
  write('sync-source/file1.txt', 'first\n');
  write('sync-source/file2.txt', 'second\n');
  write('sync-source/subdir/sub.txt', 'sub\n');
  write('stability/ready.txt', 'ready');
  const old = new Date(Date.now() - 86400000);
  utimesSync(join(root, 'stability/ready.txt'), old, old);
  write('stability/recent.txt', 'recent');
  write('zero/empty.bin', '');
  for (let i = 1; i <= 10; i++) {
    write(`jobs/${String(i).padStart(2, '0')}.bin`, Buffer.alloc(4096, i));
  }
  for (let i = 1; i <= 121; i++) {
    const name = `page-${String(i).padStart(3, '0')}.txt`;
    write(`paged/${name}`, `root ${i}\n`);
    write(`paged/child/${name}`, `child ${i}\n`);
  }
  for (const name of ['tree/empty', 'tree/nested/empty', 'paged/empty', 'empty', 'sync-source/empty']) {
    mkdirSync(join(root, name), { recursive: true });
  }
}

async function manifest(root) {
  rejectLinks(root);
  const directories = ['.'];
  const files = Object.create(null);
  async function visit(relative) {
    const directory = join(root, relative);
    for (const entry of readdirSync(directory, { withFileTypes: true })) {
      const path = join(directory, entry.name);
      const name = relative ? `${relative}/${entry.name}` : entry.name;
      if (entry.isDirectory()) {
        directories.push(name);
        await visit(name);
      } else if (entry.isFile()) {
        const hash = createHash('sha256');
        let size = 0;
        for await (const block of createReadStream(path, { highWaterMark: 1024 * 1024 })) {
          size += block.length;
          hash.update(block);
        }
        files[name] = { size, sha256: hash.digest('hex') };
      } else {
        throw new Error(`拒绝使用符号链接或特殊文件 ${path}`);
      }
    }
  }
  await visit('');
  return {
    directories: directories.sort(),
    files: Object.fromEntries(Object.keys(files).sort().map(name => [name, files[name]])),
  };
}

const usage = `用法
  node fixture_tool.mjs init ROOT
  node fixture_tool.mjs manifest ROOT --output FILE
  node fixture_tool.mjs compare EXPECTED ACTUAL`;

async function main() {
  const { values, positionals } = parseArgs({
    allowPositionals: true,
    options: { output: { type: 'string' }, help: { type: 'boolean', short: 'h' } },
  });
  const [command, root, actual] = positionals;
  if (values.help) {
    console.log(usage);
  } else if (command === 'init' && positionals.length === 2 && values.output === undefined) {
    initialize(root);
  } else if (command === 'manifest' && positionals.length === 2 && values.output) {
    rejectLinks(values.output);
    const result = await manifest(root);
    mkdirSync(dirname(values.output), { recursive: true });
    writeFileSync(values.output, JSON.stringify(result, null, 2) + '\n');
  } else if (command === 'compare' && positionals.length === 3 && values.output === undefined) {
    const read = path => JSON.parse(readFileSync(path, 'utf8'));
    if (!isDeepStrictEqual(read(root), read(actual))) {
      throw new Error('目录清单不一致，请核对路径、空目录、大小和 SHA-256');
    }
  } else {
    process.exitCode = 2;
    console.error(usage);
  }
}

try {
  await main();
} catch (error) {
  console.error(error.message);
  process.exitCode = error.code?.startsWith('ERR_PARSE_ARGS') ? 2 : 1;
}
