import assert from 'node:assert/strict';
import { fileURLToPath } from 'node:url';
import { existsSync, mkdirSync, readFileSync } from 'node:fs';
import { join } from 'node:path';
import { until } from './mock.mjs';
import { build, fixture } from './fixture.mjs';
import { see, terminal } from './session.mjs';

const root = process.env.CLOUD139_TEST_WORKSPACE
  ?? fileURLToPath(new URL('../../../../../', import.meta.url));
const backgroundTransfers = process.argv.includes('--with-downloads') ? 5 : 0;
const bin = build(root);
const fx = await fixture({
  directoryEntries: 10_000, listingDelayMs: 1_000, holdDownloads: backgroundTransfers > 0,
});
const destination = join(fx.cwd, '性能下载');
// 绝对路径可能在终端被截断。用子目录确认选择器已经进入目标。
if (backgroundTransfers) mkdirSync(join(destination, '位置标记'), { recursive: true });
const ui = terminal(fx, 'TUI-T48.short');
const term = ui.term;
const wall = () => performance.now();
const round = value => Number(value.toFixed(1));
try {
  const launch = wall();
  await ui.run(bin, ['interactive', '-c', fx.config]);
  await see(term, '我的文件');
  const firstControls = wall() - launch;
  await see(term, '项目');
  const firstRootRow = wall() - launch;

  await term.press('Enter');
  await see(term, '报告-001.txt');
  await term.press('Home', 'Down');
  assert.deepEqual(fx.mock.cursors(), ['']);

  if (backgroundTransfers) {
    // 正式入口提交五个文件。模拟端各发送半个正文，等采样结束才放行剩余内容。
    for (let index = 0; index < 5; index++) {
      if (index > 0) await term.press('Down');
      await term.press('Space');
    }
    await see(term, '已选 5');
    await term.press('d');
    await see(term, '性能下载');
    await term.getByText('性能下载').click();
    await see(term, '位置标记');
    await term.getByText('正在加载…').wait({ state: 'hidden', timeout: 5_000 });
    await term.press('F9');
    await term.getByText('确认下载').expect({ timeout: 50_000 });
    await term.press('Right', 'Enter');
    await until(() => fx.mock.activeDownloads() === 5, '五个下载均已收到部分正文', 50_000);
    await see(term, '报告-001.txt');
    if (await term.getByText('已选 [1-9][0-9]*', { regex: true }).count()) await term.press('Escape');
    await term.press('Home', 'Down');
  }
  const listingBeforeInput = fx.mock.cursors();

  // 每次操作前后都校验五条正文流在途，并检查本地选择不会拉取额外分页。
  const measured = [];
  const selected = term.getByText('已选 1');
  for (let n = 0; n < 100; n++) {
    assert.equal(fx.mock.activeDownloads(), backgroundTransfers);
    const start = wall();
    await term.press('Space');
    await selected.wait({ state: n % 2 ? 'hidden' : 'visible', timeout: 2_000 });
    measured.push(wall() - start);
    assert.equal(fx.mock.activeDownloads(), backgroundTransfers);
  }
  assert.deepEqual(fx.mock.cursors(), listingBeforeInput);
  const append = wall();
  await term.press('End', 'Enter');
  await see(term, '报告-101.txt');
  const appendSecondPage = wall() - append;
  assert.deepEqual(fx.mock.cursors(), [...listingBeforeInput, 'page-2']);
  assert.equal(fx.mock.activeDownloads(), backgroundTransfers);
  if (backgroundTransfers) {
    fx.mock.releaseDownloads();
    const downloaded = Array.from({ length: 5 }, (_, n) => join(destination, `报告-00${n + 1}.txt`));
    await until(() => downloaded.every(file => existsSync(file)), '五个下载落盘', 20_000);
    for (const file of downloaded) assert.equal(readFileSync(file, 'utf8'), '12345678');
    await term.press('2');
    await see(term, '已完成  5');
    await term.getByText('进行中  ').wait({ state: 'hidden', timeout: 10_000 });
  }
  await ui.quit();

  const sorted = measured.toSorted((a, b) => a - b);
  const percentile = p => round(sorted[Math.ceil(p * sorted.length) - 1]);
  console.log(JSON.stringify({
    os: process.platform, arch: process.arch, node: process.version, terminal: [100, 30],
    binding: '@microsoft/tui-test@0.1.2', directory_entries: 10_000, listing_delay_ms: 1_000,
    background_transfers: backgroundTransfers, launch_samples: 1, first_controls_ms: round(firstControls),
    first_root_row_ms: round(firstRootRow), second_page_ms: round(appendSecondPage),
    input_samples: measured.length, input_ms: measured.map(round),
    p50_ms: percentile(0.5), p95_ms: percentile(0.95), max_ms: percentile(1),
  }, null, 2));
} catch (error) {
  fx.preserve = true;
  throw error;
} finally {
  fx.mock.releaseDownloads();
  await ui.close();
  await fx.close();
}
