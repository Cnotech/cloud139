import assert from 'node:assert/strict';
import test from 'node:test';
import { existsSync, readFileSync } from 'node:fs';
import { fixture, parseReady, pipe } from './fixture.mjs';
import { listEndpoint } from './mock.mjs';

test('解析单条回环服务就绪消息，不执行 Shell 命令', () => {
  assert.deepEqual(parseReady('cloud139 interactive --connect 127.0.0.1:4333 --token fake'), {
    address: '127.0.0.1:4333', token: 'fake',
  });
  for (const text of [
    'cloud139 interactive --connect 0.0.0.0:4333 --token fake',
    'cloud139 interactive --connect 127.0.0.1:0 --token fake',
    'cloud139 interactive --connect 127.0.0.1:99999 --token fake',
    'cloud139 interactive --connect 127.0.0.1:4333 --token a && echo b',
  ]) assert.throws(() => parseReady(text), /无效的服务就绪消息/);
});

test('离线配置、日志和运行目录隔离，异步命令退出码可核对', async () => {
  const fx = await fixture();
  try {
    assert.match(readFileSync(fx.config, 'utf8'), /personal_cloud_host = "http:\/\/127\.0\.0\.1:/);
    const result = await pipe(process.execPath, fx, ['-e', 'process.stdout.write("ok"); process.exit(2)']);
    assert.equal(result.code, 2);
    assert.equal(result.stdout, 'ok');
    assert.deepEqual(fx.mock.requests, []);
  } finally {
    await fx.close();
  }
  assert.ok(!existsSync(fx.root));
});

test('模拟第二页失败后使用相同游标，完整末页不返回游标', async () => {
  const fx = await fixture({ failSecondPage: true });
  try {
    async function page(pageCursor) {
      return fetch(fx.mock.origin + listEndpoint, {
        method: 'POST', body: JSON.stringify({ parentFileId: 'project', pageInfo: { pageCursor } }),
      }).then(resp => resp.json());
    }
    assert.equal((await page('')).data.items.length, 100);
    assert.equal((await page('page-2')).success, false);
    assert.equal((await page('page-2')).data.items.length, 100);
    const last = await page('page-3');
    assert.equal(last.data.items.length, 30);
    assert.equal(last.data.nextPageCursor, '');
    assert.deepEqual(fx.mock.cursors(), ['', 'page-2', 'page-2', 'page-3']);
  } finally {
    await fx.close();
  }
});
