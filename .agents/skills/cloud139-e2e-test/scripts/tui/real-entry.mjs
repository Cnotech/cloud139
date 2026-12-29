// R11 的入口只导航，不提交操作。先用 CLI 独立核验目录归属、清单和内容。
import assert from 'node:assert/strict';
import { until } from './mock.mjs';

export async function enterRunDirectory(term, cloud, name, timeout = 30000) {
  assert.match(cloud, /^\/cloud139-e2e-[a-f0-9]{32}-personal$/);
  assert.ok(['download', 'upload', 'sync'].includes(name), '不允许跳到其他目录');
  const path = cloud + '/s-tui/' + name;
  // 只读标题行。失败时不把根列表、屏幕快照或服务响应放进错误信息。
  const header = text => text.split('\n').find(line => line.includes('╭─ /')) ?? '';
  await until(async () => /╭─ \/ · (已加载 )?[1-9]\d* 项 /.test(header((await term.state()).text)), '根目录首屏就绪', timeout);
  await term.press('e');
  await until(async () => (await term.state()).text.includes('云端目录路径'), '路径输入框', timeout);
  await term.type(path);
  await term.press('Enter');
  await until(async () => {
    const text = (await term.state()).text;
    if (text.includes('云端目录路径')) return false;
    const title = header(text);
    const expected = '╭─ ' + path + (name === 'download' ? ' · 1 项 ' : ' ─');
    return title.includes(expected) && text.includes(name === 'download' ? 'seed.txt' : '目录为空');
  }, '本轮目录及条目数', timeout);
  return path;
}

// 每项从新的自动连接会话开始。确认键由执行者再次核对预览和台账后发送。
export async function previewRunOperation(term, cloud, name) {
  const path = await enterRunDirectory(term, cloud, name);
  const uuid = cloud.slice('/cloud139-e2e-'.length, -'-personal'.length);
  const waitFor = (...parts) => until(async () => {
    const { text } = await term.state();
    return parts.every(part => typeof part === 'string' ? text.includes(part) : part.test(text));
  }, '本轮' + name + '选择器或预览', 30000);
  if (name === 'download') {
    await term.press('Home', 'Down', 'd');
    await waitFor('F9 预览下载', 'download-out/');
    await term.getByText('download-out/').click();
    await waitFor('没有子目录', 'download-out');
    await term.press('F9');
    await waitFor('确认下载', 'seed.txt', /下载到.*download-out/, /来源.*\/s-tui\/download/, 'y 开始下载');
  } else if (name === 'upload') {
    await term.press('u');
    await waitFor('选择上传来源', 'submit.txt');
    await term.getByText('submit.txt').click();
    await waitFor('已选 1 项');
    await term.press('F9');
    await waitFor('y 上传 1 项', 'submit.txt', new RegExp('上传到.*' + uuid + '-personal/s-tui/upload'));
  } else {
    await term.press('3', 'n');
    await waitFor('新建单向同步规则');
    await term.press('u');
    await waitFor('选择来源目录', 'sync-input');
    await term.getByText('sync-input').click();
    await waitFor('没有子目录', 'sync-input');
    await term.press('F9');
    await waitFor('选择云端目录', 'cloud:/cloud139-e2e-' + uuid, '没有子目录', 'F9 预览同步');
    await term.press('F9');
    await waitFor('y 立即创建', 'sync-input', '新增 1', '/s-tui/sync/ready.txt');
  }
  return path;
}
