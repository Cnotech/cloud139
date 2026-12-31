import assert from 'node:assert/strict';
import test from 'node:test';
import { existsSync, mkdirSync, readFileSync, readdirSync, renameSync, writeFileSync } from 'node:fs';
import { join } from 'node:path';
import { headless, pipe } from '../fixture.mjs';
import { see } from '../session.mjs';
import { bin, frame, runCase } from '../suite.mjs';

test('CLEAN.config 配置损坏时单独提示清理目标并保留原件', async t => {
  await runCase(t, { config: 'broken' }, async (fx, session) => {
    const invalid = session('CLEAN.config', 'client', 0, [80, 24]);
    await invalid.run(bin, ['interactive', '--config', fx.config]);
    await see(invalid.term, '登录配置格式或编码错误');
    const message = await frame(invalid.term, 'config-recovery');
    assert.match(message, /💡 提示 +退出后尝试运行 cloud139 clean/);
    assert.match(message, /仅删除损坏的配置文件后重新登录/);
    assert.equal(message.match(/cloud139 clean/g)?.length, 1);
    await invalid.quit();
    assert.equal(readFileSync(fx.config, 'utf8'), '[');
    assert.ok(fx.mock.requests.every(row => ['/repos/Cnotech/cloud139/releases/latest', '/Cnotech/cloud139/releases/latest'].includes(row.endpoint)));
  });
});

test('CLEAN.recovery 损坏的配置和任务库不阻碍独立恢复，默认保留配置', async t => {
  await runCase(t, { config: 'broken' }, async (fx, session) => {
    const root = join(fx.state, 'cloud139', 'instances');
    const dir = join(root, '0'.repeat(64));
    mkdirSync(dir, { recursive: true });
    writeFileSync(join(dir, 'tasks.sqlite3'), 'not a database');
    writeFileSync(join(dir, 'discovery.json'), '{');
    const user = join(fx.home, '.config', 'cloud139');
    mkdirSync(user, { recursive: true });
    const other = join(user, 'cloud139rc.toml');
    writeFileSync(other, 'old format');
    fx.env.TOKIO_WORKER_THREADS = '0';
    const ui = session('CLEAN.recovery', 'client', 0, [80, 24]);
    const { term } = ui;
    await ui.run(bin, ['clean']);
    await see(term, '已选择 1 项');
    await see(term, '用户目录配置');
    await see(term, '当前目录配置');
    await frame(term, 'clean-select');
    await term.press('F9');
    await see(term, '将永久删除 1 项');
    await frame(term, 'clean-confirm');
    await term.press('Enter');
    await see(term, '已选择 1 项');
    await term.press('F9');
    await see(term, '将永久删除 1 项');
    await term.press('y');
    await ui.waitExit();
    assert.equal(existsSync(root), false);
    assert.equal(readFileSync(fx.config, 'utf8'), '[');
    assert.equal(readFileSync(other, 'utf8'), 'old format');
    assert.equal(existsSync(ui.log), false);
    assert.equal(existsSync(join(fx.cwd, 'logs')), false);
    assert.deepEqual(fx.mock.requests, []);
  });
});

test('CLEAN.select 默认不选配置，取消无写入，明确选择后可同时删除两份配置', async t => {
  await runCase(t, { config: 'broken' }, async (fx, session) => {
    const user = join(fx.home, '.config', 'cloud139');
    mkdirSync(user, { recursive: true });
    const other = join(user, 'cloud139rc.toml');
    writeFileSync(other, '');
    const ui = session('CLEAN.cancel');
    await ui.run(bin, ['clean']);
    await see(ui.term, '请选择要清理的内容');
    assert.doesNotMatch((await ui.term.state()).text, /已选择 0 项|预计释放 0 B/);
    await ui.term.press('Space', 'Down', 'Space');
    await see(ui.term, '已选择 2 项');
    await ui.term.press('Escape');
    await ui.waitExit();
    assert.ok(existsSync(other) && existsSync(fx.config));
    const next = session('CLEAN.select');
    await next.run(bin, ['clean']);
    await see(next.term, '请选择要清理的内容');
    await next.term.press('Space', 'Down', 'Space', 'F9');
    await see(next.term, '将永久删除 2 项');
    await next.term.press('y');
    await next.waitExit();
    assert.ok(!existsSync(other) && !existsSync(fx.config));
    assert.deepEqual(readdirSync(fx.state), []);
    assert.deepEqual(fx.mock.requests, []);
  });
});

test('CLEAN.narrow 窄屏询问默认拒绝，保留配置', async t => {
  await runCase(t, { config: 'broken' }, async (fx, session) => {
    const ui = session('CLEAN.narrow', 'client', 0, [45, 12]);
    await ui.run(bin, ['clean']);
    await see(ui.term, '选择此项');
    await ui.term.press('y', 'Enter');
    await see(ui.term, '确认清理');
    await ui.term.press('Enter');
    await ui.waitExit();
    assert.equal(readFileSync(fx.config, 'utf8'), '[');
  });
});

test('CLEAN.busy 运行中的服务及其登录文件受保护，停止后可清理旧版库并重启', async t => {
  await runCase(t, {}, async (fx, session) => {
    const service = await headless(bin, fx);
    const root = join(fx.state, 'cloud139', 'instances');
    const db = join(root, readdirSync(root)[0], 'tasks.sqlite3');
    const config = readFileSync(fx.config);
    const busy = session('CLEAN.busy', 'client', 1);
    await busy.run(bin, ['clean']);
    await busy.waitExit();
    assert.match((await busy.term.state()).text, /使用中/);
    assert.deepEqual(readFileSync(fx.config), config);
    assert.equal(existsSync(db), true);
    await service.process.stop();
    const bytes = readFileSync(db);
    assert.equal(bytes.toString('ascii', 0, 15), 'SQLite format 3');
    const incompatible = Buffer.from(bytes);
    incompatible.writeUInt32BE(9999, 60);
    for (const [id, data, reason] of [
      ['corrupt', Buffer.from('not a database'), '无法读取任务数据库版本'],
      ['old', incompatible, '不支持任务数据库版本 9999'],
    ]) {
      writeFileSync(db, data);
      const failed = session('CLEAN.' + id + '.client', 'client', 1, [120, 30]);
      await failed.run(bin, ['interactive']);
      await failed.waitExit();
      const log = readFileSync(failed.log, 'utf8');
      assert.match(log, /event=server_start child_pid=\d+ outcome=exit exit_code=1 elapsed_ms=\d+/);
      assert.match(log, /event=server_start_failed pid=\d+ stage=database_check /);
      const text = await frame(failed.term, 'database-recovery-' + id);
      assert.ok(text.includes('❌ 错误  ' + reason), text);
      assert.match(text, /\n💡 提示 +尝试运行 cloud139 clean 删除损坏的数据库$/m);
      assert.equal(text.match(/cloud139 clean/g)?.length, 1);
      assert.deepEqual(readFileSync(db), data);

      const server = await pipe(bin, fx, ['interactive', '--server']);
      assert.equal(server.code, 1);
      assert.equal(server.stdout, '');
      assert.ok(server.stderr.startsWith('错误  ' + reason), server.stderr);
      assert.match(server.stderr, /\n提示 +尝试运行 cloud139 clean 删除损坏的数据库\r?\n$/);
      assert.doesNotMatch(server.stderr, /❌|💡/);
      assert.deepEqual(readFileSync(db), data);
    }
    const ui = session('CLEAN.old');
    await ui.run(bin, ['clean']);
    await see(ui.term, '已选择 1 项');
    await ui.term.press('F9');
    await see(ui.term, '将永久删除 1 项');
    await ui.term.press('y');
    await ui.waitExit();
    assert.equal(existsSync(root), false);
    assert.deepEqual(readFileSync(fx.config), config);
    await headless(bin, fx);
    assert.equal(existsSync(db), true);
  });
});

test('CLEAN.partial 确认后配置被替换则保留新文件，其他已确认项继续清理', async t => {
  await runCase(t, { config: 'broken' }, async (fx, session) => {
    const user = join(fx.home, '.config', 'cloud139');
    mkdirSync(user, { recursive: true });
    const other = join(user, 'cloud139rc.toml');
    writeFileSync(other, 'invalid');
    const ui = session('CLEAN.partial', 'client', 1);
    await ui.run(bin, ['clean']);
    await see(ui.term, '请选择要清理的内容');
    assert.doesNotMatch((await ui.term.state()).text, /已选择 0 项|预计释放 0 B/);
    await ui.term.press('Space', 'Down', 'Space', 'F9');
    await see(ui.term, '将永久删除 2 项');
    const old = join(fx.cwd, 'old.toml');
    renameSync(fx.config, old);
    writeFileSync(fx.config, ']');
    await ui.term.press('y');
    await ui.waitExit();
    assert.match((await ui.term.state()).text, /部分完成/);
    assert.equal(readFileSync(old, 'utf8'), '[');
    assert.equal(readFileSync(fx.config, 'utf8'), ']');
    assert.equal(existsSync(other), false);
  });
});

test('CLEAN.empty 无可清理项直接退出，不创建运行目录和配置', async t => {
  await runCase(t, { config: 'missing' }, async (fx, session) => {
    const ui = session('CLEAN.empty');
    await ui.run(bin, ['clean']);
    await ui.waitExit();
    assert.match((await ui.term.state()).text, /未发现可清理/);
    assert.deepEqual(readdirSync(fx.state), []);
    assert.deepEqual(readdirSync(fx.cwd), []);
  });
});
