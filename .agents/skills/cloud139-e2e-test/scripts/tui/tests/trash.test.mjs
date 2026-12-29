import assert from 'node:assert/strict';
import test from 'node:test';
import { until } from '../mock.mjs';
import { see } from '../session.mjs';
import { bin, frame, runCase } from '../suite.mjs';

for (const partial of [false, true]) {
  const name = partial ? 'TUI-A09.partial' : 'TUI-A09.purge';
  test(name + ' 永久删除受理后关闭弹窗，后台查看结果，传输页无记录', async t => {
    const trashEntries = [
      { fileId: 'old', name: '归档.txt', type: 'file', size: 8 },
      { fileId: 'draft', name: '草稿.txt', type: 'file', size: 9 },
    ];
    await runCase(t, { trashEntries, holdPurge: true }, async (fx, session) => {
      const ui = session(name, 'client', 0, [80, 24]);
      const { term } = ui;
      await ui.run(bin, ['interactive', '-c', fx.config]);
      await see(term, '项目');
      await term.press('4');
      await see(term, '归档.txt');
      await term.press('Home', 'Space', 'Down', 'Space', 'Delete');
      await see(term, 'y 确认删除');
      await term.press('y');
      await until(() => fx.mock.requests.some(row => row.endpoint === '/task/get'), '核实永久删除结果');
      await see(term, '正在永久删除');
      const pending = await frame(term, 'purging');
      assert.match(pending, /正在永久删除…\s+0 \/ 2 项/);
      assert.doesNotMatch(pending, /已提交永久删除|确认删除|删除后无法恢复/);
      await term.press('2');
      await see(term, '暂无传输任务');
      await term.getByText('正在永久删除').click();
      await see(term, 'Enter 详情');
      assert.doesNotMatch((await term.state()).text, /移除记录|清除已结束/);
      await term.press('Escape');
      await term.getByText('Enter 详情').wait({ state: 'hidden' });
      await term.press('4');
      await see(term, '回收站 · 2 项');
      fx.mock.releasePurge(partial ? 'draft' : undefined);
      if (partial) {
        await see(term, '成功 1 项，失败 1 项');
        await see(term, '回收站 · 1 项');
        await term.press('F8', 'Enter');
        await see(term, '后台操作详情');
        await see(term, '草稿.txt · 失败');
        assert.doesNotMatch((await term.state()).text, /重新查询|重试/);
        await term.press('Escape');
        await see(term, 'Del 移除记录');
        await term.press('Delete');
        await see(term, '暂无后台操作');
        await term.press('Escape');
        await term.getByText('暂无后台操作').wait({ state: 'hidden' });
      } else {
        await see(term, '已永久删除 2 项');
        await see(term, '回收站为空');
      }
      await term.press('2');
      await see(term, '暂无传输任务');
      assert.equal(fx.mock.requests.filter(row => row.endpoint === '/file/batchDelete').length, 1);
      await ui.quit();
    });
  });
}

test('TUI-A09.mixed 暂缓删除时提交新建目录，两条独立进度和合并通知', async t => {
  const trashEntries = [{ fileId: 'old', name: '归档.txt', type: 'file', size: 8 }];
  await runCase(t, { trashEntries, holdPurge: true, allowMkdir: true }, async (fx, session) => {
    const ui = session('TUI-A09.mixed');
    const { term } = ui;
    await ui.run(bin, ['interactive', '-c', fx.config]);
    await see(term, '项目');
    await term.press('4');
    await see(term, '归档.txt');
    await term.press('Delete');
    await see(term, 'y 确认删除');
    await term.press('y');
    await until(() => fx.mock.requests.some(row => row.endpoint === '/task/get'), '等待结果查询');
    await see(term, '正在永久删除');
    await term.press('1', 'n');
    await see(term, '目录名称');
    await term.type('文稿');
    await term.press('Enter');
    await see(term, '另有 1 个后台操作');
    await term.press('F8');
    await see(term, '等待中');
    await see(term, '新建文件夹');
    await see(term, '永久删除');
    await term.press('Escape');
    fx.mock.releasePurge();
    await see(term, '已完成 2 个后台操作');
    await see(term, '文稿');
    await term.press('F8', 'c');
    await see(term, '暂无后台操作');
    await term.press('Escape');
    await term.getByText('暂无后台操作').wait({ state: 'hidden' });
    await term.press('2');
    await see(term, '暂无传输任务');
    assert.equal(fx.mock.requests.filter(row => row.endpoint === '/file/create').length, 1);
    assert.equal(fx.mock.requests.filter(row => row.endpoint === '/file/batchDelete').length, 1);
    await ui.quit();
  });
});

test('TUI-A09.layout 回收站详情和删除风险位于清单前，取消不写入', async t => {
  const trashEntries = [
    { fileId: 'old-file', name: '预算表.xlsx', type: 'file', size: 88064, remainingTime: 1 },
    { fileId: 'old-dir', name: '旧版海报', type: 'folder', remainingTime: 8 },
  ];
  await runCase(t, { trashEntries }, async (fx, session) => {
    const ui = session('TUI-A09.layout', 'client', 0, [80, 24]);
    const { term } = ui;
    await ui.run(bin, ['interactive', '-c', fx.config]);
    await see(term, '项目');
    await term.press('4');
    await see(term, '预算表.xlsx');
    await see(term, '旧版海报');
    const trash = await frame(term, 'trash-80');
    assert.match(trash, /回收站 · 2 项/);
    assert.doesNotMatch(trash, /到期后永久删除/);
    assert.equal(trash.split('预算表.xlsx').length, 2);
    if (trash.indexOf('旧版海报') < trash.indexOf('预算表.xlsx')) await term.press('Down');
    await term.press('Enter');
    await see(term, '剩余 1 天，到期后永久删除');
    await frame(term, 'trash-info');
    await term.press('Delete');
    await see(term, 'y 确认删除');
    const single = await frame(term, 'delete-file');
    assert.match(single, /将永久删除 1 个文件[\s\S]*删除后无法恢复[\s\S]*预算表.xlsx/);
    assert.doesNotMatch(single, /全部子项|Space|跳过/);
    await term.press('Enter');
    await term.getByText('y 确认删除').wait({ state: 'hidden' });
    await term.press('Home', 'Space', 'Down', 'Space', 'Delete');
    await see(term, 'y 确认删除');
    const mixed = await frame(term, 'delete-folder');
    assert.match(mixed, /将永久删除 1 个目录和 1 个文件[\s\S]*包含目录下的全部子项，删除后无法恢复。[\s\S]*预算表.xlsx/);
    assert.doesNotMatch(mixed, /Space|跳过/);
    await term.press('Space', 'Down');
    await see(term, '将永久删除 1 个目录和 1 个文件');
    assert.doesNotMatch((await term.state()).text, /跳过/);
    await term.press('Escape');
    await term.getByText('y 确认删除').wait({ state: 'hidden' });
    await term.press('r');
    await see(term, 'y 确认还原');
    const restore = await frame(term, 'restore');
    assert.match(restore, /将还原 1 个目录和 1 个文件/);
    assert.doesNotMatch(restore, /Space|跳过/);
    await term.press('Space', 'Down');
    await see(term, '将还原 1 个目录和 1 个文件');
    assert.doesNotMatch((await term.state()).text, /跳过/);
    await term.press('Escape');
    await term.getByText('y 确认还原').wait({ state: 'hidden' });
    await ui.quit();
    assert.ok(!fx.mock.requests.some(row => row.endpoint.startsWith('/recyclebin/') && row.endpoint !== '/recyclebin/list'));
  });
});
