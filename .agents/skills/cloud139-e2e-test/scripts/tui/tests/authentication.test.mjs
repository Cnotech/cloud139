import assert from 'node:assert/strict';
import test from 'node:test';
import { existsSync, readFileSync } from 'node:fs';
import { join } from 'node:path';
import { pipe } from '../fixture.mjs';
import { until } from '../mock.mjs';
import { see } from '../session.mjs';
import { bin, runCase } from '../suite.mjs';

for (const format of ['json', 'ndjson']) {
  test(`1.7.${format} 虚构 Token 登录只保存本轮配置并输出登录结果`, async t => {
    await runCase(t, { config: 'missing' }, async fx => {
      const credential = Buffer.from('pc:mock-user:a|b|c|4102444800000').toString('base64');
      const token = format === 'json' ? credential : 'Basic ' + credential;
      const log = join(fx.logs, 'login.log');
      const result = await pipe(bin, fx, [
        'login', '--token', token, '--format', format, '-c', fx.config, '--log-file', log,
      ]);
      assert.equal(result.code, 0);
      const lines = result.stdout.trimEnd().split('\n').map(line => JSON.parse(line));
      const expected = { status: 'saved', config_path: fx.config };
      if (format === 'json') assert.deepEqual(lines, [expected]);
      else {
        assert.deepEqual(lines.map(row => row.event), ['command_started', 'result', 'command_finished']);
        assert.deepEqual(lines[1].result, expected);
        assert.equal(lines[2].exit_code, 0);
      }
      const config = readFileSync(fx.config, 'utf8');
      assert.ok(config.includes(credential) && config.includes(fx.mock.origin));
      assert.deepEqual(fx.mock.requests.map(row => row.endpoint), ['/user/route/qryRoutePolicy', '/file/list']);
      const output = result.stdout + result.stderr + readFileSync(log, 'utf8');
      assert.ok(!output.includes(credential) && !output.includes('a|b|c|4102444800000'));
    });
  });
}

test('1.4.rejected 路由成功但根目录拒绝时不覆盖配置', async t => {
  await runCase(t, { denyRootOn: [1] }, async fx => {
    const original = readFileSync(fx.config);
    const token = Buffer.from('pc:new-user:a|b|c|4102444800000').toString('base64');
    const result = await pipe(bin, fx, ['login', '--token', token, '-c', fx.config]);
    assert.equal(result.code, 1);
    assert.deepEqual(readFileSync(fx.config), original);
    assert.deepEqual(fx.mock.requests.map(row => row.endpoint), ['/user/route/qryRoutePolicy', '/file/list']);
    assert.ok(!(result.stdout + result.stderr).includes(token));
  });
});

test('TUI-A02.qrcode 单次命令与交互模式使用相同的扫码提示', async t => {
  await runCase(t, { config: 'missing', listingDelayMs: 600 }, async (fx, session) => {
    const ui = session('TUI-A02.qrcode', 'client', 0, [80, 24]);
    await ui.run(bin, ['login', 'qrcode', '-c', fx.config]);
    await see(ui.term, '等待扫码');
    const waiting = (await ui.term.state()).text;
    assert.match(waiting, /扫描左侧二维码/);
    assert.doesNotMatch(waiting, /F8|Esc 取消|刷新二维码/);
    await see(ui.term, '已扫码，请在手机上确认');
    assert.doesNotMatch((await ui.term.state()).text, /[█▀▄]/);
    await see(ui.term, '正在验证登录信息');
    await ui.waitExit();
    assert.ok(existsSync(fx.config));
    assert.doesNotMatch(readFileSync(ui.log, 'utf8'), /qrcLogin|sID=/);
  });
});

test('TUI-A02.token 首次登录可切换方式、取消并重新输入 Token', async t => {
  await runCase(t, { config: 'missing', qr: 'wait' }, async (fx, session) => {
    const ui = session('TUI-A02.token', 'client', 0, [80, 24]);
    const { term } = ui;
    await ui.run(bin, ['interactive', '-c', fx.config]);
    await see(term, '等待扫码');
    await term.press('F8');
    await see(term, 'F9 登录');
    await term.press('Escape');
    await see(term, 'r 扫码登录');
    assert.ok(!existsSync(fx.config));
    await term.press('F8');
    await see(term, 'F9 登录');
    const credential = Buffer.from('pc:first-user:a|b|c|4102444800000').toString('base64');
    await term.type(credential);
    await see(term, '••••');
    assert.ok(!(await term.state()).text.includes(credential));
    await term.press('Enter');
    await see(term, '项目');
    assert.ok(readFileSync(fx.config, 'utf8').includes('account = "first-user"'));
    await ui.quit();
    assert.ok(!readFileSync(ui.log, 'utf8').includes(credential));
  });
});

test('TUI-A02.login 模拟扫码与配置写回', async t => {
  await runCase(t, { config: 'missing', listingDelayMs: 600 }, async (fx, session) => {
    const ui = session('TUI-A02.login');
    await ui.run(bin, ['interactive', '-c', fx.config]);
    await see(ui.term, '等待扫码');
    assert.doesNotMatch((await ui.term.state()).text, /正在读取服务状态|正在核验账号/);
    await see(ui.term, '已扫码，请在手机上确认');
    assert.doesNotMatch((await ui.term.state()).text, /[█▀▄]/);
    await see(ui.term, '正在验证登录信息');
    await see(ui.term, '项目');
    assert.ok(existsSync(fx.config));
    assert.match(readFileSync(fx.config, 'utf8'), /account = "mock-user"/);
    assert.equal(fx.mock.requests.filter(row => row.endpoint === '/user/route/qryRoutePolicy').length, 1);
    await ui.quit();
  });
});

test('TUI-A02.relogin 重新登录支持刷新、取消、回退和掩码 Token 重试', async t => {
  await runCase(t, { qr: 'wait' }, async (fx, session) => {
    const ui = session('TUI-A02.relogin', 'client', 0, [80, 24]);
    const { term } = ui;
    const original = readFileSync(fx.config, 'utf8');
    const starts = () => fx.mock.requests.filter(row => row.endpoint.endsWith('/getRsaPublicKey')).length;
    await ui.run(bin, ['interactive', '-c', fx.config]);
    await see(term, '项目');
    await term.press('6', 'End', 'Up', 'Enter');
    await see(term, '等待扫码');
    await see(term, '刷新二维码');
    assert.ok((await term.state()).text.includes('█'));
    await term.press('r');
    await until(() => starts() === 2, '刷新二维码');
    await term.press('Escape');
    await term.getByText('等待扫码').wait({ state: 'hidden' });
    await see(term, 'Enter 重新登录');
    assert.equal(readFileSync(fx.config, 'utf8'), original);
    await term.press('Enter', 'F8');
    await see(term, 'F9 登录');
    await term.getByText('扫码登录').click();
    await see(term, '等待扫码');
    await term.getByText('Token 登录').click();
    await see(term, 'F9 登录');
    await term.type('invalid');
    await term.press('Enter');
    await see(term, 'Token 验证失败');
    assert.equal(readFileSync(fx.config, 'utf8'), original);
    await term.press(...Array(7).fill('Backspace'));
    const credential = Buffer.from('pc:other-user:x|y|z|4102444800000').toString('base64');
    await term.type(credential);
    await see(term, '••••');
    assert.ok(!(await term.state()).text.includes(credential));
    await term.press('F9');
    await see(term, '已重新登录');
    assert.ok(readFileSync(fx.config, 'utf8').includes('account = "other-user"'));
    await term.press('1');
    await see(term, '项目');
    await term.resize(100, 30);
    await see(term, 'other-user');
    assert.doesNotMatch((await term.state()).text, /mock-user/);
    await ui.quit();
    assert.ok(!readFileSync(ui.log, 'utf8').includes(credential));
  });
});

test('TUI-A02.rescan 重新扫码确认后自动关闭并恢复焦点', async t => {
  await runCase(t, { listingDelayMs: 600 }, async (fx, session) => {
    const ui = session('TUI-A02.rescan');
    await ui.run(bin, ['interactive', '-c', fx.config]);
    await see(ui.term, '项目');
    await ui.term.press('6');
    await see(ui.term, '重新登录');
    await ui.term.getByText('重新登录').click();
    await see(ui.term, '等待扫码');
    await see(ui.term, '已扫码，请在手机上确认');
    assert.doesNotMatch((await ui.term.state()).text, /[█▀▄]/);
    await see(ui.term, '正在验证登录信息');
    await see(ui.term, '已重新登录');
    await see(ui.term, 'Enter 重新登录');
    await ui.quit();
  });
});

test('TUI-A02.refresh 模拟启动续期', async t => {
  await runCase(t, { config: 'due' }, async (fx, session) => {
    const previous = readFileSync(fx.config, 'utf8');
    const ui = session('TUI-A02.refresh');
    await ui.run(bin, ['interactive', '-c', fx.config]);
    await see(ui.term, '项目');
    assert.notEqual(readFileSync(fx.config, 'utf8'), previous);
    assert.equal(fx.mock.requests.filter(row => row.endpoint === '/tellin/authTokenRefresh.do').length, 1);
    await ui.quit();
  });
});

test('TUI-A02.fallback 提前续期失败后验证现有凭据并加载根目录', async t => {
  await runCase(t, { config: 'due', rejectRefresh: true }, async (fx, session) => {
    const previous = readFileSync(fx.config);
    const ui = session('TUI-A02.fallback');
    await ui.run(bin, ['interactive', '-c', fx.config]);
    await see(ui.term, '项目');
    const endpoints = fx.mock.requests.map(row => row.endpoint);
    const refresh = '/tellin/authTokenRefresh.do';
    assert.equal(endpoints.filter(endpoint => endpoint === refresh).length, 1);
    const verified = endpoints.indexOf('/user/status/query');
    assert.ok(verified > endpoints.indexOf(refresh));
    assert.ok(endpoints.indexOf('/file/list') > verified);
    assert.ok(readFileSync(fx.config).equals(previous));
    await ui.quit();
  });
});
