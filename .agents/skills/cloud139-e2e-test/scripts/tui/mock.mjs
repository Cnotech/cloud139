// 云端模拟只保留端点、目录、排序方式及页游标，避免登记凭据和原始请求体。
import { once } from 'node:events';
import { createServer } from 'node:http';
import { setTimeout as delay } from 'node:timers/promises';

export const account = 'mock-user';
export const token = 'a|b|c|4102444800000';
const publicKey = 'MIGfMA0GCSqGSIb3DQEBAQUAA4GNADCBiQKBgQC1wXuue7rq+f4tdtkpjjgtihrAeR9ivCAj7WvGaJC/KRuXicBHmZ9hvfoicyfHkIHpSCjXG3MGCBvM73WVR0//J1hNoMXr2QLxvnDmIk9AC7N37SsLdqW9Oc5/xT0lceSM/N2bm9YynCjtJZYJiFIPX5mCQlPoGOwN5GXClEnY6wIDAQAB';

export const listEndpoint = '/file/list';
// 取消上传或同步预览后仅允许查询账号、容量、目录和发布版本。
const previewReads = new Set([
  '/user/status/query', '/user/disk/quota/detail', listEndpoint,
  '/repos/Cnotech/cloud139/releases/latest', '/Cnotech/cloud139/releases/latest',
]);
export const isPreviewRead = row => previewReads.has(row.endpoint);

const listItem = n => ({
  fileId: `report-${n}`, name: `报告-${String(n).padStart(3, '0')}.txt`, type: 'file', size: 8,
});
const project = { fileId: 'project', name: '项目', type: 'folder' };
const items = Array.from({ length: 230 }, (_, index) => listItem(index + 1));
const page = (items, nextPageCursor = '') => ({ success: true, data: { items, nextPageCursor } });
const success = data => ({ success: true, data });

export async function startMock({
  latestRelease, releaseRedirect, quotaDelayMs = 0, emptySearch = false, directories,
  failSecondPage = false, rejectRefresh = false, qr = 'confirm', directoryEntries = 230, listingDelayMs = 0, holdDownloads = false,
  trashEntries, holdPurge = false, denyRootOn = [], holdRename = false, allowMkdir = false, nestedRead = false, nestedMkdir = false, rootEntries = [project], shareFixture = false,
} = {}) {
  const rename = Promise.withResolvers();
  const purge = Promise.withResolvers();
  let purging;
  const root = nestedMkdir ? [{ fileId: 'new-dir', name: '新建的', type: 'folder' }] : rootEntries.slice();
  const children = [];
  let rootAttempts = 0;
  const listing = directoryEntries === 230
    ? items.slice()
    : Array.from({ length: directoryEntries }, (_, index) => listItem(index + 1));
  const requests = [];
  const createdShares = [];
  const unexpected = [];
  let origin;
  let poll = 0;
  let failedSecondPage = false;
  let folderAttempts = 0;
  let childAttempts = 0;
  let nextAttempts = 0;
  const pendingDownloads = new Map();
  const server = createServer(async (req, res) => {
    const { method, url } = req;
    let bytes = [];
    for await (const chunk of req) bytes.push(chunk);
    let body;
    try { body = JSON.parse(Buffer.concat(bytes)); } catch { body = {}; }
    const parent = body.parentFileId;
    const cursor = body.pageInfo?.pageCursor;
    requests.push({ method, endpoint: url, parent, cursor, ...(body.type === 'folder' ? { foldersOnly: true } : {}), orderBy: body.orderBy, orderDirection: body.orderDirection });
    function send(data, status = 200) {
      res.statusCode = status;
      res.setHeader('Content-Type', 'application/json');
      res.end(JSON.stringify(data));
    }
    if (url.endsWith('/releases/latest') && req.headers.authorization !== undefined) {
      unexpected.push({ method, endpoint: url, reason: '离线版本查询携带了凭据' });
      return send({}, 400);
    }
    if (method === 'GET' && url === '/repos/Cnotech/cloud139/releases/latest') {
      const tag = await latestRelease?.();
      if (tag === 403) return send({}, 403);
      return tag ? send({ tag_name: tag }) : send({}, 503);
    }
    if (method === 'HEAD' && url === '/Cnotech/cloud139/releases/latest') {
      const tag = await releaseRedirect?.();
      if (!tag) return send({}, 503);
      res.writeHead(302, { Location: `${origin}/Cnotech/cloud139/releases/tag/${tag}` });
      return res.end();
    }
    const requestedFile = /^\/performance-download\/(report-\d+)$/.exec(url)?.[1];
    if (holdDownloads && method === 'GET' && requestedFile) {
      pendingDownloads.set(requestedFile, res);
      res.once('close', () => pendingDownloads.delete(requestedFile));
      res.writeHead(200, { 'Content-Type': 'application/octet-stream', 'Content-Length': 8 });
      res.write('1234');
      return;
    }
    if (method === 'POST') {
      if (shareFixture) {
        const share = data => send({ success: true, code: '0', resultCode: '0', data });
        if (url === '/yun-share/richlifeApp/devapp/IOutLink/getOutLink') {
          if (body.getOutLinkReq?.coIDLst?.item?.[0] !== 'F1') return send({}, 400);
          const flag = body.getOutLinkReq.passwdAutoFill;
          if (flag !== 0 && flag !== 1) return send({}, 400);
          const linkID = 'Created' + createdShares.length;
          const linkUrl = 'https://caiyun.139.com/w/i/' + linkID;
          // 两种方式均返回码。创建回执省略标志，重新查看时提供实际请求值。
          createdShares.push({ linkID, url: linkUrl, passwd: '0ab1', passwdAutoFill: flag,
            lkName: '分享文档.txt', isOutLinkInvalid: 0, expireTime: '' });
          return share({ getOutLinkResSet: [{ linkID, linkUrl, passwd: '0ab1', fileCount: 1 }] });
        }
        if (url === '/yun-share/richlifeApp/devapp/IOutLink/getOutLinkGeneral') return share({ isPasswd: 1 });
        if (url === '/yun-share/richlifeApp/devapp/IOutLink/getOutLinkInfoV6') {
          const id = body.getOutLinkInfoReq?.linkID;
          const direct = id === 'DirectDemo' || createdShares.some(r => r.linkID === id && r.passwdAutoFill === 1);
          if (!direct && body.getOutLinkInfoReq?.passwd !== '0ab1') return send({ success: true, code: '9188', resultCode: '9188' });
          return share({ lkName: '测试分享', caLength: '0', coLength: '1',
            coLst: [{ coID: 'F1', coName: '分享文档.txt', coSize: 21 }] });
        }
        if (url === '/orchestration/personalCloud-rebuild/outlink/v1.0/getOutLinkList') {
          return share({ result: { resultCode: '0' }, getOutLinkLstRes: { count: String(1 + createdShares.length), outLinks: [
            ...createdShares,
            { lkName: '发出文档.pdf', ctTime: '20261230123400', brwTimes: 0, dlTimes: 3, svTimes: 1, linkID: 'Demo', passwd: '0ab1', isOutLinkInvalid: 0, expireTime: '',
              url: 'https://caiyun.139.com/w/i/Demo' },
          ] } });
        }
      }
      switch (url) {
        case '/user/route/qryRoutePolicy':
          return send({
            success: true, code: '0000', message: '',
            data: { routePolicyList: [
              { modName: 'personal', httpsUrl: origin },
              ...(shareFixture ? [{ modName: 'shared', httpsUrl: origin + '/yun-share' }] : []),
              { modName: 'search', httpsUrl: origin + '/search' },
            ] },
          });
        case '/user/status/query': return send(success({ userDomainId: 'mock-domain' }));
        case '/user/disk/quota/detail':
          if (quotaDelayMs) await delay(quotaDelayMs);
          return send(success({ diskSize: 100, freeDiskSize: 90 }));
        case '/orchestration/auth-rebuild/key/v1.0/getRsaPublicKey':
          return send({ code: '0000', data: { publicKey } });
        case '/user/thirdlogin':
          poll += 1;
          if (qr === 'expire') return send({ code: '200059542' });
          if (qr === 'wait' || poll === 1) return send({ code: '200059541' });
          if (poll === 2) return send({ code: '200059548' });
          return send({ code: '0000', data: { account, token } });
        case '/tellin/authTokenRefresh.do':
          res.setHeader('Content-Type', 'application/xml');
          if (rejectRefresh) return res.end('<root><return>1</return></root>');
          return res.end('<root><return>0</return><token>a|b|c|4102444800000</token><expiretime>2592000</expiretime></root>');
        case '/recyclebin/list':
          if (listingDelayMs) await delay(listingDelayMs);
          if (trashEntries) return send(page(trashEntries, null));
          break;
        case '/file/batchDelete':
          if (!holdPurge || purging || !body.fileIds?.every(id => trashEntries.some(item => item.fileId === id))) break;
          purging = body.fileIds;
          return send(success({ taskId: 'purge' }));
        case '/task/get': {
          if (!purging || body.taskId !== 'purge') break;
          const failed = await purge.promise;
          trashEntries = trashEntries.filter(item => !purging.includes(item.fileId) || item.fileId === failed);
          return send(success({
            taskInfo: { taskId: 'purge', status: failed ? 'PartialSucceed' : 'Succeed' },
            batchFileResults: purging.map(fileId => ({ fileId, errCode: fileId === failed ? '04000002' : '0000' })),
          }));
        }
        case listEndpoint: {
          if (listingDelayMs) await delay(listingDelayMs);
          if (denyRootOn.length && parent === '/' && cursor === '' && denyRootOn.includes(++rootAttempts)) {
            return send({ message: '模拟拒绝详情' }, 403);
          }
          if (directories?.has(parent) && cursor === '') return send(page(directories.get(parent)));
          if (nestedMkdir && cursor === '') {
            const timeout = () => send({ success: false, code: '04000015', message: '模拟超时详情' });
            if (parent === '/' && ++rootAttempts === 3) return timeout();
            if (parent === 'new-dir') {
              if (++folderAttempts === 2) return send({ message: '模拟拒绝详情' }, 403);
              if (folderAttempts === 3) return timeout();
              return send(page(children));
            }
          }
          if (body.type === 'folder' && (parent === '/' || parent === 'project')) {
            const dirs = (parent === '/' ? root : listing).filter(item => item.type === 'folder');
            const start = cursor === '' ? 0 : (Number(cursor.slice(5)) - 1) * 100;
            return send(page(dirs.slice(start, start + 100), start + 100 < dirs.length ? 'page-' + (start / 100 + 2) : ''));
          }
          if (parent === '/' && cursor === '') return send(page(root));
          if (nestedRead) {
            const timeout = () => send({ success: false, code: '04000015', message: '模拟超时详情' });
            if (parent === 'project' && cursor === '') {
              return send(page([{ fileId: 'folder-114', name: '114', type: 'folder' }]));
            }
            if (parent === 'folder-114' && cursor === '') {
              if (++folderAttempts === 1) return timeout();
              return send(page([{ fileId: 'child', name: '一个', type: 'folder' }]));
            }
            if (parent === 'child' && cursor === '') {
              if (++childAttempts <= 3) return timeout();
              if (childAttempts === 4) return send({ message: '模拟拒绝详情' }, 403);
              return send(page([listItem(1)], 'next'));
            }
            if (parent === 'child' && cursor === 'next') {
              if (++nextAttempts === 1) return timeout();
              return send(page([listItem(2)]));
            }
            break;
          }
          if (parent !== 'project') break;
          const pageNumber = cursor === '' ? 1 : Number(/^page-(\d+)$/.exec(cursor ?? '')?.[1]);
          const first = (pageNumber - 1) * 100;
          if (!Number.isSafeInteger(first) || first < 0 || first >= listing.length) break;
          if (pageNumber === 2 && failSecondPage && !failedSecondPage) {
            failedSecondPage = true;
            return send({ success: false, message: '模拟分页失败' });
          }
          const end = first + 100;
          const ordered = body.orderBy === 'name'
            ? listing.toSorted((a, b) => a.name.localeCompare(b.name) * (body.orderDirection === 'DESC' ? -1 : 1))
            : listing;
          return send(page(ordered.slice(first, end), end < listing.length ? `page-${pageNumber + 1}` : ''));
        }
        case '/file/create': {
          const target = nestedMkdir && parent === 'new-dir' ? children : allowMkdir && parent === '/' ? root : null;
          if (!target || !body.name || target.some(item => item.name === body.name)) break;
          const folder = { fileId: 'added-' + target.length, name: body.name, type: 'folder' };
          target.push(folder);
          return send(success(folder));
        }
        case '/file/update': {
          const index = listing.findIndex(item => item.fileId === body.fileId);
          if (!holdRename || index < 0 || !body.name || listing.some(item => item.name === body.name)) break;
          await rename.promise;
          listing[index] = { ...listing[index], name: body.name };
          return send(success({ ...listing[index], parentFileId: 'project' }));
        }
        case '/file/getDownloadUrl':
          if (holdDownloads && /^report-\d+$/.test(body.fileId)) {
            return send(success({ url: `${origin}/performance-download/${body.fileId}` }));
          }
          break;
        case '/search/SearchFile':
          if (listingDelayMs) await delay(listingDelayMs);
          if (emptySearch || body.showInfo?.startNum > 1) {
            return send({ success: true, resultCode: 0, count: 0, total: emptySearch ? 0 : 1, rows: [] });
          }
          return send({ success: true, resultCode: 0, count: 1, total: 1,
            rows: [{ type: '1', name: listItem(101).name, namePath: '/项目', size: 8, updatedAt: '20261118001940' }],
          });
      }
    }
    unexpected.push({ method, endpoint: url });
    send({ success: false, message: '离线夹具未定义此请求' }, 501);
  });
  server.listen(0, '127.0.0.1');
  await once(server, 'listening');
  origin = `http://127.0.0.1:${server.address().port}`;
  return {
    origin, requests, unexpected,
    releaseRename: rename.resolve,
    releasePurge: purge.resolve,
    activeDownloads: () => pendingDownloads.size,
    releaseDownloads() {
      for (const response of pendingDownloads.values()) response.end('5678');
    },
    cursors: () => requests.filter(row => row.endpoint === listEndpoint && row.parent === 'project').map(row => row.cursor),
    close() {
      server.closeAllConnections();
      return new Promise((resolve, reject) => server.close(error => error ? reject(error) : resolve()));
    },
  };
}

export async function until(probe, label, timeout = 10_000) {
  const deadline = performance.now() + timeout;
  while (performance.now() < deadline) {
    const result = await probe();
    if (result) return result;
    await delay(35);
  }
  throw new Error(`等待超时 ${label}`);
}
