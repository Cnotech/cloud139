'use strict'

const http = require('node:http')
const fs = require('node:fs')
const path = require('node:path')
const pty = require('@lydell/node-pty')
const { WebSocketServer, WebSocket } = require('ws')

const port = 13980
const host = '127.0.0.1'
const address = host + ':' + port
const executable = path.join(__dirname, 'target', 'debug',
  process.platform === 'win32' ? 'cloud139-preview.exe' : 'cloud139-preview')

const files = new Map([
  ['/', 'index.html'],
  ['/terminal.js', 'terminal.js'],
  ['/terminal.css', 'terminal.css'],
  ['/xterm.css', 'node_modules/@xterm/xterm/css/xterm.css'],
  ['/xterm.js', require.resolve('@xterm/xterm')],
  ['/fit.js', require.resolve('@xterm/addon-fit')],
  ['/unicode.js', require.resolve('@xterm/addon-unicode11')]
])

const server = http.createServer((request, response) => {
  const file = files.get(request.url)
  if (!file || request.headers.host !== address || request.method !== 'GET') {
    response.writeHead(404).end()
    return
  }
  const types = { '.css': 'text/css', '.js': 'text/javascript', '.html': 'text/html' }
  response.setHeader('Content-Type', types[path.extname(file)] + '; charset=utf-8')
  response.setHeader('Cache-Control', 'no-store')
  response.setHeader('X-Frame-Options', 'DENY')
  fs.createReadStream(path.resolve(__dirname, file)).on('error', () => response.destroy()).pipe(response)
})

const sockets = new WebSocketServer({ noServer: true, maxPayload: 65536 })
server.on('upgrade', (request, socket, head) => {
  if (request.headers.host !== address || request.headers.origin !== 'http://' + address || request.url !== '/terminal') {
    socket.destroy()
    return
  }
  sockets.handleUpgrade(request, socket, head, client => sockets.emit('connection', client))
})

// 每个连接只运行固定的预览程序，输入直接发往它的伪终端。
sockets.on('connection', socket => {
  let session
  socket.on('error', () => socket.terminate())
  socket.on('message', bytes => {
    let msg
    try {
      msg = JSON.parse(bytes.toString())
    } catch {
      socket.close(1007)
      return
    }
    if (typeof msg?.input === 'string') {
      session?.write(msg.input)
      return
    }
    const { cols, rows } = msg || {}
    if (!Number.isInteger(cols) || !Number.isInteger(rows) || cols < 2 || cols > 500 || rows < 2 || rows > 240) return
    if (session) {
      session.resize(cols, rows)
      return
    }
    session = pty.spawn(executable, [], {
      name: 'xterm-256color', cols, rows, cwd: __dirname,
      env: { ...process.env, TERM: 'xterm-256color', COLORTERM: 'truecolor', CLOUD139_PREVIEW_ADDR: address }
    })
    session.onData(data => {
      if (socket.readyState === WebSocket.OPEN) socket.send(data)
    })
    session.onExit(() => {
      session = undefined
      socket.close()
    })
  })
  socket.on('close', () => session?.kill())
})

server.listen(port, host, () => console.log('终端预览已启动 http://' + address + '/'))
