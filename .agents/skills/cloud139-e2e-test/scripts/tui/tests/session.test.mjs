import assert from 'node:assert/strict';
import test from 'node:test';
import { execFileSync } from 'node:child_process';
import { existsSync, mkdirSync, readFileSync, readdirSync, realpathSync, renameSync, rmdirSync, writeFileSync } from 'node:fs';
import { dirname, join } from 'node:path';
import { headless, pipe } from '../fixture.mjs';
import { until } from '../mock.mjs';
import { see } from '../session.mjs';
import { bin, frame, runCase } from '../suite.mjs';

test('TUI-A01.zero 零参数启动与退出', async t => {
  await runCase(t, {}, async (fx, session) => {
    const ui = session('TUI-A01.zero');
    await ui.run(bin, []);
    await see(ui.term, '项目');
    await until(() => fx.mock.requests.some(row => row.endpoint === '/repos/Cnotech/cloud139/releases/latest'),
      '零参数启动时自动检查版本');
    const logs = join(fx.cwd, 'logs');
    const files = readdirSync(logs);
    assert.equal(files.length, 2);
    const readLog = role => readFileSync(join(logs, files.find(name =>
      name.includes(`-${role}-`) && name.endsWith('.log'))), 'utf8');
    const version = (await ui.term.state()).title.match(/^cloud139 (v\S+)$/)[1];
    for (const role of ['client', 'server']) {
      const log = readLog(role);
      const first = log.split('\n')[0];
      assert.ok(first.includes(`debug 交互进程启动 event=interactive_start role=${role} `));
      assert.ok(first.endsWith(` version=${version}`));
      assert.equal(log.match(/event=interactive_start /g).length, 1);
      assert.doesNotMatch(log, /event=version_mismatch/);
    }
    const pid = readLog('server').match(/role=server pid=(\d+) /)[1];
    for (const outcome of ['spawned', 'ready']) {
      assert.ok(readLog('client').includes('event=server_start child_pid=' + pid + ' outcome=' + outcome));
    }
    assert.doesNotMatch(readLog('client') + readLog('server'), /--token|interactive --connect/);
    if (process.platform === 'darwin') {
      const group = execFileSync('ps', ['-p', pid, '-o', 'pgid=,tty='], { encoding: 'utf8' });
      assert.deepEqual(group.trim().split(/\s+/), [pid, '??']);
    }
    assert.doesNotMatch(readLog('client'), /endpoint=\/file\/list/);
    assert.match(readLog('server'), /endpoint=\/file\/list status=200/);
    await ui.quit();
    assert.equal((await ui.term.state()).text.trim(), '👋 下次见！');
    const root = join(fx.state, 'cloud139');
    assert.deepEqual(readdirSync(root), ['instances']);
    const instances = join(root, 'instances');
    const keys = readdirSync(instances);
    assert.equal(keys.length, 1);
    assert.match(keys[0], /^[0-9a-f]{64}$/);
    await until(() => !existsSync(join(instances, keys[0], 'discovery.json')), '自动服务停止并撤销发现记录');
    for (const name of ['startup.lock', 'instance.lock', 'tasks.sqlite3']) {
      assert.ok(existsSync(join(instances, keys[0], name)), name);
    }
    assert.ok(fx.mock.requests.some(row => row.endpoint === '/file/list'));
    assert.equal(fx.mock.requests.filter(row => row.endpoint === '/tellin/authTokenRefresh.do').length, 0);
  });
});

test('TUI-A01.startup 服务就绪前退出时关联两端日志并提示手动排查', async t => {
  await runCase(t, {}, async (fx, session) => {
    const service = await headless(bin, fx);
    await service.process.stop();
    const root = join(fx.state, 'cloud139', 'instances');
    // 用空目录阻止服务清除旧发现记录，不改变权限或破坏任务库。
    const path = join(root, readdirSync(root)[0], 'discovery.json');
    // Windows 强制停服后可能遗留旧记录。
    if (existsSync(path)) renameSync(path, path + '.stale');
    mkdirSync(path);
    try {
      const failed = session('TUI-A01.startup', 'client', 1, [150, 30]);
      await failed.run(bin, ['interactive', '--config', fx.config]);
      await failed.waitExit();
      const text = (await failed.term.state()).text;
      const pid = text.match(/后台服务在就绪前退出（PID (\d+)，退出码 1）/)?.[1];
      assert.ok(pid, text);
      assert.match(text, /💡 提示 .*--config .*cloud139 interactive --server/);
      assert.doesNotMatch(text, /cloud139 clean|状态目录权限/);
      const log = readFileSync(failed.log, 'utf8');
      assert.ok(log.includes('event=server_start child_pid=' + pid + ' outcome=exit exit_code=1 elapsed_ms='));
      const file = readdirSync(dirname(failed.log)).find(name => name.endsWith('-server-' + pid + '.log'));
      const server = readFileSync(join(dirname(failed.log), file), 'utf8');
      assert.ok(server.includes('event=server_start_failed pid=' + pid + ' stage=owner kind=io'));
      assert.doesNotMatch(log + server, /--token|interactive --connect|discovery\.json/);
    } finally {
      rmdirSync(path);
    }
  });
});

test('TUI-A01.invalid 重定向和非法结构化输出没有副作用', async t => {
  await runCase(t, {}, async (fx, session) => {
    const log = join(fx.logs, 'invalid.log');
    const invalid = await pipe(bin, fx, ['interactive', '--log-file', log]);
    assert.equal(invalid.code, 2);
    assert.equal(invalid.stdout, '');
    assert.equal(existsSync(log), false);
    assert.equal(existsSync(join(fx.cwd, 'logs')), false);
    const ui = session('TUI-A01.invalid', 'client', 2);
    await ui.run(bin, ['interactive', '--format', 'ndjson']);
    await ui.waitExit();
    assert.deepEqual(fx.mock.requests, []);
    assert.deepEqual(readdirSync(fx.state), []);
  });
});

test('TUI-A01.connect 显式连接和错误令牌', async t => {
  await runCase(t, {}, async (fx, session) => {
    const config = join(fx.home, 'service.toml');
    writeFileSync(config, readFileSync(fx.config));
    const service = await headless(bin, { ...fx, config }, ['--log-file', join(fx.logs, 'headless.log')]);
    if (process.platform === 'darwin') {
      const group = pid => execFileSync('ps', ['-p', String(pid), '-o', 'pgid='], { encoding: 'utf8' }).trim();
      assert.equal(group(service.process.child.pid), group(process.pid));
    }
    await until(() => fx.mock.requests.some(row => row.endpoint === '/user/status/query'), '账号校验');
    const denied = session('TUI-A01.connect.denied', 'client', 1);
    await denied.run(bin, ['interactive', '--connect', service.address, '--token', 'wrong-token']);
    await denied.waitExit();
    const ui = session('TUI-A01.connect');
    await ui.run(bin, ['interactive', '--connect', service.address, '--token', service.token]);
    await see(ui.term, '项目');
    await ui.term.resize(180, 30);
    await ui.term.press('6');
    await see(ui.term, fx.home + '  ›');
    await see(ui.term, '配置文件');
    await see(ui.term, realpathSync(config));
    if (process.platform === 'win32') {
      assert.doesNotMatch(await ui.term.text(), /\\\\\?\\[A-Za-z]:\\/);
    }
    await ui.term.getByText('退出').click();
    await see(ui.term, '仅退出客户端');
    await ui.term.press('Enter');
    await ui.waitExit();
    assert.equal(service.process.child.exitCode, null);
  });
});

test('TUI-A01.reconnect 断线期间保留文件，在左下角持续提示，恢复后自动清除', async t => {
  await runCase(t, {}, async (fx, session) => {
    const service = await headless(bin, fx);
    const ui = session('TUI-A01.reconnect');
    const { term } = ui;
    await ui.run(bin, ['interactive', '--connect', service.address, '--token', service.token]);
    await see(term, '项目/');
    // 正常停服会通知客户端退出，通过中断本测试独占的模拟服务验证意外断线。
    service.process.child.kill('SIGKILL');
    await service.process.completed;
    await see(term, '连接已断开');
    const lost = await frame(term, 'disconnected');
    assert.match(lost.trimEnd().split('\n').at(-1), /连接已断开/);
    assert.match(lost, /项目\//);
    assert.doesNotMatch(lost, /F10 更多|u 上传/);
    await see(term, '重连失败');
    await headless(bin, fx, ['--port', service.address.split(':')[1], '--token', service.token]);
    await see(term, '已重新连接');
    await see(term, '项目/');
    await frame(term, 'reconnected');
    await term.getByText('已重新连接').wait({ state: 'hidden', timeout: 5000 });
    await ui.quit();
  });
});

test('TUI-A01.shutdown 显式连接默认只退出客户端，二次确认后结束全部会话', async t => {
  await runCase(t, {}, async (fx, session) => {
    const service = await headless(bin, fx);
    const args = ['interactive', '--connect', service.address, '--token', service.token];
    const local = session('TUI-A01.shutdown.local');
    await local.run(bin, ['interactive', '-c', fx.config]);
    await see(local.term, '项目/');
    const first = session('TUI-A01.shutdown.first');
    await first.run(bin, args);
    await see(first.term, '项目/');
    await first.quit();
    assert.equal((await first.term.state()).text.trim(), '👋 下次见！');
    assert.equal(service.process.child.exitCode, null);
    const second = session('TUI-A01.shutdown.second');
    await second.run(bin, args);
    const { term } = second;
    await see(term, '项目/');
    await term.press('q');
    await see(term, '仅退出客户端');
    await frame(term, 'quit');
    await term.press('Right', 'Enter');
    await see(term, '当前服务端的所有会话都会断开');
    await frame(term, 'stop');
    await term.press('Enter');
    await see(term, '选择退出范围');
    await term.press('Escape');
    await term.getByText('选择退出范围').wait({ state: 'hidden' });
    assert.doesNotMatch((await term.state()).text, /下次见/);
    assert.equal(service.process.child.exitCode, null);
    await term.press('q');
    await see(term, 's 同时退出服务端');
    await term.press('s');
    await see(term, '当前服务端的所有会话都会断开');
    await term.press('y');
    await second.waitExit();
    await local.waitExit();
    assert.equal((await term.state()).text.trim(), '👋 下次见！');
    assert.doesNotMatch((await local.term.state()).text, /下次见/);
    await until(() => service.process.child.exitCode !== null, '服务退出');
    const result = await service.process.completed;
    assert.equal(result.code, 0);
    assert.ok(result.stdout.trimEnd() === 'cloud139 interactive --connect ' + service.address
      + ' --token ' + service.token, '重定向的标准输出只保留连接命令');
  });
});

test('TUI-A11.ready 终端启动提示与可复制命令', async t => {
  await runCase(t, {}, async (fx, session) => {
    const token = '11111111-2222-4333-8444-555555555555';
    for (const cols of [120, 80]) {
      if (cols === 80) Object.assign(fx.env, { NO_EMOJI: '1', NO_COLOR: '1' });
      const ui = session('TUI-A11.ready', 'server', 130, [cols, 24]);
      await ui.run(bin, ['interactive', '--server', '-c', fx.config, '--token', token]);
      await see(ui.term, '555555555555');
      const { text } = await ui.term.state();
      const address = text.match(/已启动，正在监听 (127\.0\.0\.1:\d+)/)?.[1];
      assert.ok(address && !address.endsWith(':0'));
      const rows = text.split(/\r?\n/);
      const listen = rows.findIndex(row => row.includes('已启动，正在监听'));
      assert.ok(rows[listen + 1].includes('当前客户端会话数：0'));
      assert.match(rows[listen + 2], /^[│ ]*$/);
      assert.ok(rows[listen + 3].includes('执行以下命令连接：'));
      assert.ok(rows[listen + 4].includes('cloud139 interactive --connect'));
      const command = 'cloud139 interactive --connect ' + address + ' --token ' + token;
      assert.equal(text.replace(/\r?\n/g, '').split(command).length, 2);
      if (cols === 120) {
        assert.ok(text.includes('╭─ ✅ Cloud139 服务端已启动'));
        assert.ok(rows[listen].includes('📡 已启动，正在监听 ' + address));
        assert.ok(rows[listen + 1].includes('👥 当前客户端会话数：0'));
        assert.ok(text.includes('💻 执行以下命令连接：'));
        assert.ok(text.includes('▎ ' + command));
        assert.ok(text.includes('╰─'));
      } else {
        assert.ok(text.includes('Cloud139 服务端已启动'));
        assert.doesNotMatch(text, /╭|▎|✅|📡|👥|💻/);
      }
      await ui.term.press('Ctrl+C');
      await ui.waitExit();
      const finalText = (await ui.term.state()).text;
      assert.ok(finalText.includes('服务已中断'));
      assert.ok(!/服务端已被客户端主动关闭|后续可按 q 优雅退出/.test(finalText));
      assert.ok(!readFileSync(ui.log, 'utf8').includes(token));
    }
  });
});

test('TUI-A11.sessions 服务面板原位更新已认证会话数并适应宽度变化', async t => {
  await runCase(t, {}, async (fx, session) => {
    const server = session('TUI-A11.sessions.server', 'server', 130, [120, 24]);
    const token = '11111111-2222-4333-8444-555555555555';
    await server.run(bin, ['interactive', '--server', '-c', fx.config, '--token', token]);
    const { term } = server;
    await see(term, '当前客户端会话数：0');
    const address = (await term.state()).text.match(/正在监听 (127\.0\.0\.1:\d+)/)?.[1];
    assert.ok(address);
    const args = ['interactive', '--connect', address, '--token', token];
    const check = async (count, framed) => {
      await see(term, '当前客户端会话数：' + count);
      const text = (await term.state()).text;
      assert.equal(text.split('当前客户端会话数').length, 2);
      assert.equal(text.includes('╭─'), framed);
      assert.equal(text.replace(/\r?\n/g, '').split('cloud139 ' + args.join(' ')).length, 2);
    };
    const first = session('TUI-A11.sessions.first');
    const second = session('TUI-A11.sessions.second');
    await first.run(bin, args);
    await see(first.term, '项目/');
    await check(1, true);
    await second.run(bin, args);
    await see(second.term, '项目/');
    await check(2, true);
    await term.resize(80, 24);
    await term.getByText('▎').wait({ state: 'hidden' });
    await check(2, false);
    await first.quit();
    await check(1, false);
    await term.resize(120, 24);
    await see(term, '▎');
    await check(1, true);
    await second.quit();
    await check(0, true);
    await term.press('Ctrl+C');
    await server.waitExit();
    assert.ok(!readFileSync(server.log, 'utf8').includes(token));
  });
});

test('TUI-A11.short 低矮终端在连接命令下单独更新会话数', async t => {
  await runCase(t, {}, async (fx, session) => {
    const server = session('TUI-A11.short.server', 'server', 130, [80, 7]);
    const token = 'offline-short';
    await server.run(bin, ['interactive', '--server', '-c', fx.config, '--token', token]);
    const { term } = server;
    await see(term, '当前客户端会话数：0');
    const address = (await term.state()).text.match(/--connect (127\.0\.0\.1:\d+)/)?.[1];
    assert.ok(address);
    const client = session('TUI-A11.short.client');
    const args = ['interactive', '--connect', address, '--token', token];
    await client.run(bin, args);
    await see(client.term, '项目/');
    await see(term, '当前客户端会话数：1');
    const text = (await term.state()).text;
    const command = 'cloud139 ' + args.join(' ');
    assert.equal(text.split(command).length, 2);
    assert.ok(text.indexOf(command) < text.indexOf('当前客户端会话数'));
    await client.quit();
    await see(term, '当前客户端会话数：0');
    await term.press('Ctrl+C');
    await server.waitExit();
    assert.ok(!readFileSync(server.log, 'utf8').includes(token));
  });
});

test('TUI-A11.shutdown 服务端仅在客户端确认停服后提示一次', async t => {
  await runCase(t, {}, async (fx, session) => {
    const server = session('TUI-A11.shutdown.server', 'server');
    const token = 'shutdown-fixture';
    await server.run(bin, ['interactive', '--server', '-c', fx.config, '--token', token]);
    await see(server.term, token);
    const address = (await server.term.state()).text.match(/正在监听 (127\.0\.0\.1:\d+)/)?.[1];
    assert.ok(address);
    const args = ['interactive', '--connect', address, '--token', token];
    fx.env.NO_EMOJI = '1';
    const first = session('TUI-A11.shutdown.first');
    await first.run(bin, args);
    await see(first.term, '项目/');
    await first.quit();
    assert.equal((await first.term.state()).text.trim(), '下次见！');
    await see(server.term, '当前客户端会话数：0');
    const notice = '服务端已被客户端主动关闭';
    assert.ok(!(await server.term.state()).text.includes(notice));
    const second = session('TUI-A11.shutdown.second');
    await second.run(bin, args);
    await see(second.term, '项目/');
    await second.term.press('q');
    await see(second.term, 's 同时退出服务端');
    await second.term.press('s');
    await see(second.term, '当前服务端的所有会话都会断开');
    await second.term.press('y');
    await second.waitExit();
    await server.waitExit();
    const { text } = await server.term.state();
    assert.ok(text.includes('👋 ' + notice));
    assert.equal(text.split(notice).length, 2);
  });
});

test('TUI-A11.server 默认无头监听与端口占用', async t => {
  await runCase(t, {}, async (fx) => {
    const first = await headless(bin, fx);
    const port = first.address.split(':')[1];
    assert.match(first.token, /^[0-9a-f]{8}-[0-9a-f]{4}-4[0-9a-f]{3}-[89ab][0-9a-f]{3}-[0-9a-f]{12}$/);
    const busy = await pipe(bin, fx, ['interactive', '--server', '-c', join(fx.cwd, 'other.toml'),
      '--port', port, '--token', 'requested-token']);
    assert.equal(busy.code, 1);
    assert.equal(busy.stdout, '');
    await first.process.stop();
    const second = await headless(bin, fx, ['--port', port, '--token', 'requested-token']);
    assert.equal(second.address, first.address);
    assert.equal(second.token, 'requested-token');
    assert.equal(second.process.stdout().trimEnd(), 'cloud139 interactive --connect '
      + first.address + ' --token requested-token');
  });
});
