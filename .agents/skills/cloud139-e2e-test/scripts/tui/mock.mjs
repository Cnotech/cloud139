// 云端模拟只保留端点、目录及页游标，避免登记凭据和原始请求体。
import { once } from 'node:events';
import { createServer } from 'node:http';
import { setTimeout as delay } from 'node:timers/promises';

export const account = 'mock-user';
export const token = 'a|b|c|4102444800000';
const publicKey = 'MIGfMA0GCSqGSIb3DQEBAQUAA4GNADCBiQKBgQC1wXuue7rq+f4tdtkpjjgtihrAeR9ivCAj7WvGaJC/KRuXicBHmZ9hvfoicyfHkIHpSCjXG3MGCBvM73WVR0//J1hNoMXr2QLxvnDmIk9AC7N37SsLdqW9Oc5/xT0lceSM/N2bm9YynCjtJZYJiFIPX5mCQlPoGOwN5GXClEnY6wIDAQAB';

export const listEndpoint = '/file/list';
const listItem = n => ({
  fileId: `report-${n}`, name: `报告-${String(n).padStart(3, '0')}.txt`, type: 'file', size: 8,
});
const project = { fileId: 'project', name: '项目', type: 'folder' };
const items = Array.from({ length: 230 }, (_, index) => listItem(index + 1));
const page = (items, nextPageCursor = '') => ({ success: true, data: { items, nextPageCursor } });
const success = data => ({ success: true, data });

export async function startMock({
  failSecondPage = false, qr = 'confirm', directoryEntries = 230, listingDelayMs = 0, holdDownloads = false,
} = {}) {
  const listing = directoryEntries === 230
    ? items
    : Array.from({ length: directoryEntries }, (_, index) => listItem(index + 1));
  const requests = [];
  const unexpected = [];
  let origin;
  let poll = 0;
  let failedSecondPage = false;
  const pendingDownloads = new Map();
  const server = createServer(async (req, res) => {
    const { method, url } = req;
    let bytes = [];
    for await (const chunk of req) bytes.push(chunk);
    let body;
    try { body = JSON.parse(Buffer.concat(bytes)); } catch { body = {}; }
    const parent = body.parentFileId;
    const cursor = body.pageInfo?.pageCursor;
    requests.push({ method, endpoint: url, parent, cursor });
    function send(data, status = 200) {
      res.statusCode = status;
      res.setHeader('Content-Type', 'application/json');
      res.end(JSON.stringify(data));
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
      switch (url) {
        case '/user/route/qryRoutePolicy':
          return send({
            success: true, code: '0000', message: '',
            data: { routePolicyList: [
              { modName: 'personal', httpsUrl: origin },
              { modName: 'search', httpsUrl: origin + '/search' },
            ] },
          });
        case '/user/status/query': return send(success({ userDomainId: 'mock-domain' }));
        case '/user/disk/quota/detail':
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
          return res.end('<root><return>0</return><token>a|b|c|4102444800000</token><expiretime>2592000</expiretime></root>');
        case listEndpoint: {
          if (listingDelayMs) await delay(listingDelayMs);
          if (parent === '/' && cursor === '') return send(page([project]));
          if (parent !== 'project') break;
          const pageNumber = cursor === '' ? 1 : Number(/^page-(\d+)$/.exec(cursor ?? '')?.[1]);
          const first = (pageNumber - 1) * 100;
          if (!Number.isSafeInteger(first) || first < 0 || first >= listing.length) break;
          if (pageNumber === 2 && failSecondPage && !failedSecondPage) {
            failedSecondPage = true;
            return send({ success: false, message: '模拟分页失败' });
          }
          const end = first + 100;
          return send(page(listing.slice(first, end), end < listing.length ? `page-${pageNumber + 1}` : ''));
        }
        case '/file/getDownloadUrl':
          if (holdDownloads && /^report-\d+$/.test(body.fileId)) {
            return send(success({ url: `${origin}/performance-download/${body.fileId}` }));
          }
          break;
        case '/search/SearchFile':
          return send({ success: true, resultCode: 0, count: 1, total: 1,
            rows: [{ type: '1', name: listItem(101).name, namePath: '/项目', size: 8 }],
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
