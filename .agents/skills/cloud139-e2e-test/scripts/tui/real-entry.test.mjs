import assert from 'node:assert/strict';
import test from 'node:test';
import { mkdirSync, writeFileSync, utimesSync } from 'node:fs';
import { join } from 'node:path';
import { fixture, offlineBinary } from './fixture.mjs';
import { terminal } from './session.mjs';
import { enterRunDirectory, previewRunOperation } from './real-entry.mjs';

const cloud = '/cloud139-e2e-' + 'a'.repeat(32) + '-personal';
const bin = offlineBinary();

test('R11 拒绝其他根或目标，未校验前不发送按键', async () => {
  const term = {};
  await assert.rejects(enterRunDirectory(term, '/', 'upload'), assert.AssertionError);
  await assert.rejects(enterRunDirectory(term, cloud, '../upload'), assert.AssertionError);
  await assert.rejects(enterRunDirectory({ state: async () => ({ text: '加载中' }) }, cloud, 'sync', 50), /根目录首屏/);
});

for (const name of ['download', 'upload', 'sync']) {
  test('R11 从混合根目录直达独占子目录、预览及取消无写入 ' + name, async t => {
    const folder = (fileId, name) => ({ fileId, name, type: 'folder' });
    const fx = await fixture({
      rootEntries: [folder('other', '无关文件夹'), folder('run', cloud.slice(1))],
      directories: new Map([
        ['run', [folder('tui', 's-tui')]],
        ['tui', [folder('dest', name)]],
        ['dest', name === 'download' ? [{ fileId: 'seed', name: 'seed.txt', type: 'file', size: 1 }] : []],
      ]),
    });
    t.after(() => fx.close());
    mkdirSync(join(fx.cwd, 'download-out'));
    writeFileSync(join(fx.cwd, 'submit.txt'), 'fixture');
    mkdirSync(join(fx.cwd, 'sync-input'));
    const source = join(fx.cwd, 'sync-input', 'ready.txt');
    writeFileSync(source, 'ready');
    utimesSync(source, 1700000000, 1700000000);
    const ui = terminal(fx, 'entry-' + name, 'client', 0, [180, 36]);
    try {
      await ui.run(bin, ['interactive', '-c', fx.config]);
      assert.equal(await previewRunOperation(ui.term, cloud, name), cloud + '/s-tui/' + name);
      const back = name === 'sync' ? ['y 立即创建', '选择云端目录', '选择来源目录', '新建单向同步规则']
        : [name === 'download' ? '确认下载' : '确认上传'];
      for (const label of back) {
        await ui.term.getByText(label).expect({ timeout: 2000 });
        await ui.term.press('Escape');
        await ui.term.getByText(label).wait({ state: 'hidden', timeout: 2000 });
      }
      await ui.quit();
      const parents = new Set(fx.mock.requests.filter(row => row.endpoint === '/file/list').map(row => row.parent));
      assert.deepEqual(parents, new Set(['/', 'run', 'tui', 'dest']));
      assert.ok(fx.mock.requests.every(row =>
        ['/user/status/query', '/user/disk/quota/detail', '/file/list'].includes(row.endpoint)));
    } finally {
      await ui.close();
    }
  });
}
