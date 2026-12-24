'use strict'

const container = document.querySelector('#terminal')
const grid = document.querySelector('#grid')
const dimensions = document.querySelector('#dimensions')
const size = document.querySelector('#size')
const term = new Terminal({
  allowProposedApi: true,
  fontFamily: 'Consolas, "Cascadia Mono", "Microsoft YaHei UI", monospace',
  fontSize: 15,
  lineHeight: 1,
  scrollback: 0,
  theme: { background: '#171717', foreground: '#dedede' }
})
const fit = new FitAddon.FitAddon()
term.loadAddon(fit)
term.loadAddon(new Unicode11Addon.Unicode11Addon())
term.unicode.activeVersion = '11'
term.open(container)
const socket = new WebSocket('ws://' + location.host + '/terminal')

function send(event) {
  if (socket.readyState === WebSocket.OPEN) socket.send(JSON.stringify(event))
}

function resize() {
  const auto = grid.value === 'fit'
  container.classList.toggle('fixed', !auto)
  if (auto) {
    const proposed = fit.proposeDimensions()
    if (!proposed) return
    term.resize(Math.max(80, proposed.cols), Math.max(24, proposed.rows))
  } else {
    term.resize(...grid.value.split('x').map(Number))
  }
  if (socket.readyState === WebSocket.OPEN) {
    dimensions.textContent = term.cols + ' × ' + term.rows
  }
}

function zoom(delta) {
  term.options.fontSize = delta ? Math.max(9, Math.min(22, term.options.fontSize + delta)) : 15
  size.textContent = term.options.fontSize + 'px'
  resize()
  term.focus()
}

// 尺寸与按键发往同一个伪终端，所有界面内容都来自 Rust 的标准输出。
term.onResize(({ cols, rows }) => send({ cols, rows }))
term.onData(input => send({ input }))
socket.onopen = () => {
  send({ cols: term.cols, rows: term.rows })
  resize()
  term.focus()
}
// xterm 的 Unicode 11 插件将这两个 emoji 算作单列，补齐 Ratatui 预留的第二列。
// 图标与变体选择符可能分属两条伪终端消息。
let pendingIcon = ''
socket.onmessage = event => {
  const text = pendingIcon + event.data
  pendingIcon = text.match(/[🗑⚙]$/u)?.[0] ?? ''
  term.write(text.slice(0, text.length - pendingIcon.length).replace(/[🗑⚙]\uFE0F/gu, '$& '))
}
socket.onclose = () => {
  // 意外断连时退出备用屏幕，避免残留上一帧的绿色连接标记。
  term.write('\x1b[?1049l')
  dimensions.textContent = '已断开 · 可重启预览'
}
grid.onchange = () => { resize(); term.focus() }
document.querySelector('#smaller').onclick = () => zoom(-1)
document.querySelector('#larger').onclick = () => zoom(1)
size.onclick = () => zoom(0)
document.querySelector('#restart').onclick = () => location.reload()
container.oncontextmenu = event => event.preventDefault()
resize()
new ResizeObserver(resize).observe(document.querySelector('main'))
