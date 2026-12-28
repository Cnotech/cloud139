import assert from 'node:assert/strict';
import { mkdtempSync, writeFileSync } from 'node:fs';
import { join } from 'node:path';
import { TuiTest } from '@microsoft/tui-test';

export function terminal(fx, id, role = 'client', expectedExit = 0, size = [100, 30]) {
  const logDir = mkdtempSync(join(fx.logs, 'cmd-'));
  const log = join(logDir, 'cli.log');
  let explicit = false;
  const path = join(logDir, 'invocation.json');
  const metadata = {
    case: id, command: 'interactive', purpose: 'case', role,
    expected_exit: expectedExit, started_ms: Date.now(), exit: null,
  };
  const register = () => writeFileSync(path, JSON.stringify(metadata, null, 2));
  register();
  const term = TuiTest.ephemeral(id, {
    recording: { mode: 'disabled' }, trace: { mode: 'off' },
    artifacts: { dir: logDir, onFailure: 'none' },
  });
  return {
    term,
    log,
    async run(bin, argv) {
      if (['login', 'clean'].includes(argv[0])) metadata.command = argv[0];
      explicit = argv.includes('--connect');
      const args = argv.length ? [...argv, '--log-file', log] : [];
      return term.run(bin, args, {
        cwd: fx.cwd, env: fx.env, cols: size[0], rows: size[1], retries: 0,
      });
    },
    async waitExit() {
      await term.waitExit({ timeout: 10_000 });
      metadata.exit = (await term.state()).exited;
      register();
      assert.equal(metadata.exit, metadata.expected_exit);
    },
    async quit() {
      await term.press('q');
      if (explicit) {
        await see(term, '仅退出客户端');
        await term.press('Enter');
      }
      await this.waitExit();
    },
    async close() {
      await term.closeQuiet();
    },
  };
}

export function see(term, text) {
  return term.getByText(text).expect({ timeout: 10_000 });
}
