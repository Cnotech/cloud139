import assert from 'node:assert/strict';
import { execFileSync, spawn } from 'node:child_process';
import { existsSync, mkdirSync, mkdtempSync, readFileSync, readdirSync, rmSync, writeFileSync } from 'node:fs';
import { createConnection } from 'node:net';
import { tmpdir } from 'node:os';
import { join, resolve } from 'node:path';
import { fileURLToPath } from 'node:url';
import { once } from 'node:events';
import { account, startMock, token, until } from './mock.mjs';

export const workspace = resolve(process.env.CLOUD139_TEST_WORKSPACE
  ?? fileURLToPath(new URL('../../../../../', import.meta.url)));

export function offlineBinary() {
  // 只复用本工作区由离线构建入口确认的产物，不接受任意 CLI 路径。
  const prepared = process.env.CLOUD139_TUI_PREPARED;
  if (!prepared) return build(workspace);
  const expected = join(workspace, 'target', 'tui-offline', 'debug',
    process.platform === 'win32' ? 'cloud139.exe' : 'cloud139');
  assert.equal(prepared, expected, '预构建路径与当前工作区不匹配');
  assert.ok(existsSync(expected), '未找到离线构建产物');
  return expected;
}

export function build(cwd) {
  // 独立构建目录避免同名生产二进制覆盖本轮的离线构建。
  const output = execFileSync('cargo', ['build', '--locked', '--offline', '-p', 'cloud139-cli', '--features',
    'offline-tui', '--target-dir', 'target/tui-offline', '--message-format=json'], {
    cwd, encoding: 'utf8', stdio: ['ignore', 'pipe', 'inherit'], timeout: 360_000,
  });
  const artifact = output.split('\n').filter(Boolean).map(line => JSON.parse(line)).find(message =>
    message.reason === 'compiler-artifact' && message.target.name === 'cloud139'
      && message.target.kind.includes('bin') && message.features.includes('offline-tui'));
  assert.ok(artifact?.executable, 'Cargo 未返回启用 offline-tui 的 cloud139');
  return artifact.executable;
}

export async function fixture(options = {}) {
  const root = mkdtempSync(join(tmpdir(), 'cloud139-tui-'));
  const directories = {};
  for (const name of ['cwd', 'home', 'state', 'downloads', 'logs']) {
    directories[name] = join(root, name);
    mkdirSync(directories[name]);
  }
  const config = join(directories.cwd, 'cloud139rc.toml');
  const mock = await startMock(options);
  const auth = Buffer.from(`pc:${account}:${token}`).toString('base64');
  if (options.config !== 'missing') {
    const contents = options.config === 'broken' ? '[' : [
      `account = "${account}"`,
      `authorization = "${auth}"`,
      'storage_type = "personal_new"',
      `token_expire_time = ${options.config === 'due' ? Date.now() + 40_000 : 4102444800000}`,
      `personal_cloud_host = "${mock.origin}"`,
      `refresh_token = "${token}"`,
    ].join('\n');
    writeFileSync(config, contents, { mode: 0o600 });
  }

  const env = Object.fromEntries(Object.entries(process.env).filter(([key, value]) =>
    value !== undefined && /^(PATH|SystemRoot|SystemDrive|WINDIR|COMSPEC|PATHEXT|TMP|TEMP|TMPDIR|LANG|LC_ALL)$/i.test(key)));
  Object.assign(env, {
    HOME: directories.home, USERPROFILE: directories.home,
    APPDATA: directories.home, LOCALAPPDATA: directories.home, XDG_CONFIG_HOME: directories.home,
    XDG_STATE_HOME: directories.state, XDG_RUNTIME_DIR: directories.state, TERM: 'xterm-256color',
    CLOUD139_TUI_MOCK: mock.origin, CLOUD139_TUI_HOME: directories.state,
  });

  return {
    root, ...directories, config, mock, env, children: new Set(), preserve: false,
    async close() {
      try {
        for (const process of this.children) await process.stop();
        await stopDiscovered(directories.state);
        assert.deepEqual(mock.unexpected, [], '发现未登记的模拟云端请求');
      } catch (error) {
        this.preserve = true;
        throw error;
      } finally {
        await mock.close();
        if (this.preserve) {
          writeFileSync(join(directories.logs, 'mock-requests.json'), JSON.stringify(mock.requests, null, 2));
          console.error(`保留测试目录 ${root}`);
        } else rmSync(root, { force: true, recursive: true });
      }
    },
  };
}

function launch(bin, args, options) {
  const child = spawn(bin, args, { ...options, stdio: ['ignore', 'pipe', 'pipe'], windowsHide: true });
  let stdout = '';
  let stderr = '';
  child.stdout.on('data', data => { stdout = (stdout + data).slice(-16_384); });
  child.stderr.on('data', data => { stderr = (stderr + data).slice(-16_384); });
  const completed = new Promise((resolve, reject) => {
    child.once('error', reject);
    child.once('close', (code, signal) => resolve({ code, signal, stdout, stderr }));
  });
  // 调用方选择何时等待退出，提前安装拒绝处理器避免未处理异常。
  completed.catch(() => {});
  return {
    child, stdout: () => stdout, completed,
    async stop() {
      if (child.exitCode === null && child.signalCode === null) child.kill();
      await until(() => child.exitCode !== null || child.signalCode !== null, '子进程退出');
      return completed;
    },
  };
}

export async function pipe(bin, fx, args) {
  const process = launch(bin, args, fx);
  fx.children.add(process);
  try {
    await until(() => process.child.exitCode !== null || process.child.signalCode !== null, '命令退出');
    return await process.completed;
  } finally {
    await process.stop();
    fx.children.delete(process);
  }
}

export function parseReady(line) {
  const match = /^cloud139 interactive --connect (127\.0\.0\.1:\d+) --token ([a-zA-Z0-9-]+)$/.exec(line);
  if (!match || Number(match[1].split(':')[1]) > 65535 || match[1].endsWith(':0')) {
    throw new Error('无效的服务就绪消息');
  }
  return { address: match[1], token: match[2] };
}

export async function headless(bin, fx, extra = []) {
  const args = ['interactive', '--server', '-c', fx.config, ...extra];
  const process = launch(bin, args, fx);
  fx.children.add(process);
  const line = await until(() => {
    if (process.child.exitCode !== null && !process.stdout()) throw new Error('服务提前退出');
    return process.stdout().match(/^([^\r\n]+)\r?\n/)?.[1];
  }, '服务就绪');
  return { ...parseReady(line), process };
}

const protocolVersion = 12;

async function discoveryOwned(record) {
  const address = /^127\.0\.0\.1:(\d+)$/.exec(record.address);
  if (!address || !Number.isSafeInteger(record.pid) || record.pid <= 1 || record.pid === process.pid
      || typeof record.instance !== 'string' || typeof record.token !== 'string') return false;
  const socket = createConnection({ host: '127.0.0.1', port: Number(address[1]) });
  socket.setTimeout(1200, () => socket.destroy());
  try {
    await once(socket, 'connect');
    const data = Buffer.from(JSON.stringify({ version: protocolVersion, token: record.token }));
    const header = Buffer.alloc(4);
    header.writeUInt32BE(data.length);
    socket.write(Buffer.concat([header, data]));
    let response = Buffer.alloc(0);
    for await (const chunk of socket) {
      response = Buffer.concat([response, chunk]);
      if (response.length > 16_384) return false;
      if (response.length < 4) continue;
      const length = response.readUInt32BE();
      if (response.length < length + 4) continue;
      const welcome = JSON.parse(response.subarray(4, length + 4));
      return welcome.version === protocolVersion && welcome.instance === record.instance;
    }
    return false;
  } catch (error) {
    if (error.code === 'ECONNREFUSED') return null;
    return false;
  } finally {
    socket.destroy();
  }
}

export async function stopDiscovered(state) {
  // 只检查本轮独占的状态目录，使用当前连接身份确认发现记录仍对应服务。
  const instances = join(state, 'cloud139', 'instances');
  if (!existsSync(instances)) return;
  for (const entry of readdirSync(instances, { withFileTypes: true })) {
    if (!entry.isDirectory()) continue;
    const path = join(instances, entry.name, 'discovery.json');
    if (!existsSync(path)) continue;
    const record = JSON.parse(readFileSync(path, 'utf8'));
    const owned = await discoveryOwned(record);
    if (owned === null) continue;
    assert.equal(owned, true, '无法确认待清理服务归属');
    process.kill(record.pid);
    await until(async () => (await discoveryOwned(record)) === null, '自动服务停止监听');
  }
}
