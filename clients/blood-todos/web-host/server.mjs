import http from 'node:http'
import fs from 'node:fs'
import path from 'node:path'
import { execFile } from 'node:child_process'
import { fileURLToPath } from 'node:url'

const __dirname = path.dirname(fileURLToPath(import.meta.url))
const webRoot = path.resolve(__dirname, '..', 'dist', 'web')
const port = Number(process.env.PORT ?? '4173')
const host = '127.0.0.1'

const resolveMxrBin = () => {
  if (process.env.MXR_BIN && process.env.MXR_BIN.trim().length > 0) {
    return process.env.MXR_BIN.trim()
  }
  for (const candidate of ['/opt/homebrew/bin/mxr', '/usr/local/bin/mxr']) {
    if (fs.existsSync(candidate)) return candidate
  }
  return 'mxr'
}

const mxrBin = resolveMxrBin()

const ALLOWED_CORRECTIONS = new Set(['not-a-todo', 'not-mine', 'already-done', 'wrong-details'])
const ALLOWED_MODES = new Set(['messages', 'todos', 'notices', 'newsletters', 'records'])
const ID_RE = /^[A-Za-z0-9][A-Za-z0-9._:-]{0,127}$/
const ALLOWED_HOSTS = new Set([`${host}:${port}`, `localhost:${port}`])

const MIME = {
  '.html': 'text/html; charset=utf-8',
  '.js': 'text/javascript; charset=utf-8',
  '.wasm': 'application/wasm',
  '.wgsl': 'text/plain; charset=utf-8',
  '.css': 'text/css; charset=utf-8',
  '.json': 'application/json; charset=utf-8',
}

const runMxr = (args) => new Promise((resolve, reject) => {
  execFile(
    mxrBin,
    args,
    { timeout: 15_000, maxBuffer: 16 * 1024 * 1024 },
    (err, stdout, stderr) => {
      if (err) {
        const msg = (stderr || err.message || 'mxr failed').trim()
        reject(new Error(msg))
        return
      }
      resolve(stdout)
    },
  )
})

const readJsonBody = (req) => new Promise((resolve, reject) => {
  const chunks = []
  let total = 0
  req.on('data', (chunk) => {
    total += chunk.length
    if (total > 64 * 1024) {
      reject(new Error('Request body too large.'))
      req.destroy()
      return
    }
    chunks.push(chunk)
  })
  req.on('end', () => {
    try {
      const raw = Buffer.concat(chunks).toString('utf8')
      resolve(raw.length ? JSON.parse(raw) : {})
    } catch {
      reject(new Error('Invalid JSON request body.'))
    }
  })
  req.on('error', reject)
})

const sendJson = (res, status, payload) => {
  const body = typeof payload === 'string' ? payload : JSON.stringify(payload)
  res.writeHead(status, {
    'content-type': 'application/json; charset=utf-8',
    'cache-control': 'no-store',
  })
  res.end(body)
}

const validateId = (value, label) => {
  if (typeof value !== 'string' || !ID_RE.test(value)) {
    throw new Error(`Invalid ${label}.`)
  }
  return value
}

const cleanPhrase = (value, label, maxLen = 160, required = true) => {
  const text = typeof value === 'string' ? value.trim() : ''
  if (!text) {
    if (required) throw new Error(`Invalid ${label}.`)
    return ''
  }
  if (/[\r\n\0]/.test(text) || text.startsWith('-')) {
    throw new Error(`Invalid ${label}.`)
  }
  return text.slice(0, maxLen)
}

const parseMutationResult = (raw, fallback, scope = 'todos') => {
  try {
    const parsed = JSON.parse(raw)
    const mutationId = typeof parsed?.mutation_id === 'string'
      ? parsed.mutation_id
      : (typeof parsed?.undo_id === 'string' ? parsed.undo_id : '')
    const summary = typeof parsed?.summary === 'string' && parsed.summary.trim().length > 0
      ? parsed.summary.trim()
      : fallback
    return { kind: 'mutation', summary, mutation_id: mutationId, scope }
  } catch {
    return { kind: 'mutation', summary: fallback, mutation_id: '', scope }
  }
}

const formatAddr = (addr) => {
  if (!addr || typeof addr !== 'object') return ''
  const name = typeof addr.name === 'string' ? addr.name.trim() : ''
  const email = typeof addr.email === 'string' ? addr.email.trim() : ''
  if (!name) return email
  if (!email) return name
  return `${name} <${email}>`
}

const handleLoadEmail = async (body) => {
  const todoId = validateId(body?.todo_id, 'to-do id')
  const messageId = validateId(body?.message_id, 'message id')
  const threadId = typeof body?.thread_id === 'string' && body.thread_id.length > 0
    ? validateId(body.thread_id, 'thread id')
    : ''

  let subject = ''
  let from = ''
  let to = ''
  let cc = ''
  let date = ''
  let snippet = ''

  if (threadId) {
    try {
      const rawThread = await runMxr(['thread', threadId, '--format', 'json'])
      const parsed = JSON.parse(rawThread)
      const msgs = Array.isArray(parsed?.messages) ? parsed.messages : []
      const match = msgs.find((m) => m?.id === messageId) || msgs[0]
      if (match) {
        subject = typeof match.subject === 'string' ? match.subject : ''
        from = formatAddr(match.from)
        to = Array.isArray(match.to) ? match.to.map(formatAddr).filter(Boolean).join(', ') : ''
        cc = Array.isArray(match.cc) ? match.cc.map(formatAddr).filter(Boolean).join(', ') : ''
        date = typeof match.date === 'string' ? match.date : ''
        snippet = typeof match.snippet === 'string' ? match.snippet : ''
      }
    } catch {}
  }

  let cat = null
  try {
    const parsed = JSON.parse(await runMxr(['cat', messageId, '--format', 'json']))
    cat = { text_plain: parsed?.text_plain ?? null, text_html: parsed?.text_html ?? null }
  } catch (err) {
    if (!snippet) throw err
  }

  return {
    kind: 'email',
    todo_id: todoId,
    message_id: messageId,
    subject,
    from,
    to,
    cc,
    date,
    cat,
    body: snippet,
  }
}

const handleAction = async (body) => {
  const action = body?.action
  if (action === 'fetch_runway') {
    const raw = await runMxr(['todos', '--format', 'json'])
    const runway = JSON.parse(raw)
    return { kind: 'runway', runway }
  }
  if (action === 'fetch_important') {
    const raw = await runMxr(['now', '--format', 'json'])
    const important = JSON.parse(raw)
    return { kind: 'important', important }
  }
  if (action === 'done') {
    const id = validateId(body?.todo_id, 'to-do id')
    return parseMutationResult(await runMxr(['todos', 'done', '--format', 'json', id]), 'Ticked off.', 'todos')
  }
  if (action === 'undo') {
    const id = validateId(body?.todo_id, 'to-do id')
    return parseMutationResult(await runMxr(['todos', 'undo', '--format', 'json', id]), 'Reopened.', 'todos')
  }
  if (action === 'snooze') {
    const id = validateId(body?.todo_id, 'to-do id')
    const when = cleanPhrase(body?.when, 'snooze schedule', 64, true)
    return parseMutationResult(await runMxr(['todos', 'snooze', '--format', 'json', id, when]), 'Snoozed.', 'todos')
  }
  if (action === 'clear_snooze') {
    const id = validateId(body?.todo_id, 'to-do id')
    return parseMutationResult(await runMxr(['todos', 'snooze', '--clear', '--format', 'json', id]), 'Cleared snooze.', 'todos')
  }
  if (action === 'set_todo_due') {
    const id = validateId(body?.todo_id, 'to-do id')
    const due = cleanPhrase(body?.due, 'deadline', 64, false)
    return parseMutationResult(
      await runMxr(['todos', 'edit', '--format', 'json', id, `due=${due}`]),
      due ? `Deadline set to ${due}.` : 'Deadline cleared.',
      'todos',
    )
  }
  if (action === 'edit_todo') {
    const id = validateId(body?.todo_id, 'to-do id')
    const args = ['todos', 'edit', '--format', 'json', id]
    const title = cleanPhrase(body?.title, 'to-do title', 160, false)
    const due = cleanPhrase(body?.due, 'due date', 64, false)
    const amount = cleanPhrase(body?.amount, 'amount', 48, false)
    const counterparty = cleanPhrase(body?.counterparty, 'counterparty', 120, false)
    if (title) args.push(`title=${title}`)
    if (due) args.push(`due=${due}`)
    if (amount) args.push(`amount=${amount}`)
    if (counterparty) args.push(`counterparty=${counterparty}`)
    if (args.length === 5) throw new Error('Invalid edit: no fields provided.')
    return parseMutationResult(await runMxr(args), 'Saved changes.', 'todos')
  }
  if (action === 'dismiss_preview') {
    const id = validateId(body?.todo_id, 'to-do id')
    const raw = await runMxr(['todos', 'dismiss', '--dry-run', '--format', 'json', id])
    const parsed = JSON.parse(raw)
    return {
      kind: 'dismiss_preview',
      todo_id: id,
      summary: parsed?.summary || 'Would mark this item as not a to-do.',
    }
  }
  if (action === 'dismiss_commit') {
    const id = validateId(body?.todo_id, 'to-do id')
    return parseMutationResult(await runMxr(['todos', 'dismiss', '--format', 'json', id]), 'Dismissed.', 'todos')
  }
  if (action === 'correct_todo') {
    const id = validateId(body?.todo_id, 'to-do id')
    const reason = body?.reason
    if (typeof reason !== 'string' || !ALLOWED_CORRECTIONS.has(reason)) {
      throw new Error('Unsupported correction reason.')
    }
    return parseMutationResult(await runMxr(['todos', 'correct', '--format', 'json', id, reason]), 'Updated.', 'todos')
  }
  if (action === 'add_todo') {
    const messageId = validateId(body?.message_id, 'message id')
    const title = cleanPhrase(body?.title, 'to-do title', 160, true)
    const due = cleanPhrase(body?.due, 'due date', 64, false)
    const args = ['todos', 'add', '--from', messageId, '--title', title, '--format', 'json']
    if (due) args.push('--due', due)
    return parseMutationResult(await runMxr(args), 'Added to to-dos.', 'both')
  }
  if (action === 'archive_email') {
    const messageId = validateId(body?.message_id, 'message id')
    return parseMutationResult(await runMxr(['archive', '--yes', '--format', 'json', messageId]), 'Archived.', 'important')
  }
  if (action === 'read_archive_email') {
    const messageId = validateId(body?.message_id, 'message id')
    return parseMutationResult(await runMxr(['read-archive', '--yes', '--format', 'json', messageId]), 'Marked read and archived.', 'important')
  }
  if (action === 'trash_email') {
    const messageId = validateId(body?.message_id, 'message id')
    return parseMutationResult(await runMxr(['trash', '--yes', '--format', 'json', messageId]), 'Moved to Trash.', 'important')
  }
  if (action === 'mark_email_read') {
    const messageId = validateId(body?.message_id, 'message id')
    const read = body?.read !== false
    const cmd = read ? 'read' : 'unread'
    return parseMutationResult(await runMxr([cmd, '--yes', '--format', 'json', messageId]), read ? 'Marked read.' : 'Marked unread.', 'important')
  }
  if (action === 'star_email') {
    const messageId = validateId(body?.message_id, 'message id')
    const starred = body?.starred !== false
    const cmd = starred ? 'star' : 'unstar'
    return parseMutationResult(await runMxr([cmd, '--yes', '--format', 'json', messageId]), starred ? 'Starred.' : 'Removed star.', 'important')
  }
  if (action === 'snooze_email') {
    const messageId = validateId(body?.message_id, 'message id')
    const until = cleanPhrase(body?.until, 'snooze time', 64, true)
    return parseMutationResult(await runMxr(['snooze', '--yes', '--until', until, '--format', 'json', messageId]), 'Snoozed email.', 'important')
  }
  if (action === 'unsnooze_email') {
    const messageId = validateId(body?.message_id, 'message id')
    return parseMutationResult(await runMxr(['unsnooze', '--format', 'json', messageId]), 'Unsnoozed email.', 'important')
  }
  if (action === 'reclassify_email') {
    const messageId = validateId(body?.message_id, 'message id')
    const mode = body?.mode
    if (typeof mode !== 'string' || !ALLOWED_MODES.has(mode)) {
      throw new Error('Unsupported mode.')
    }
    return parseMutationResult(await runMxr(['reclassify', '--format', 'json', messageId, mode]), `Moved to ${mode}.`, 'both')
  }
  if (action === 'undo_mail') {
    const mutationId = validateId(body?.mutation_id, 'mutation id')
    return parseMutationResult(await runMxr(['undo', '--format', 'json', mutationId]), 'Undid email action.', 'important')
  }
  if (action === 'load_email') {
    return handleLoadEmail(body)
  }
  throw new Error(`Unknown action: ${String(action)}`)
}

const isLocalRequest = (req) => {
  if (!ALLOWED_HOSTS.has(req.headers.host ?? '')) return false
  const origin = req.headers.origin
  return origin === undefined || origin === `http://${req.headers.host}`
}

const server = http.createServer(async (req, res) => {
  if (!isLocalRequest(req)) {
    sendJson(res, 403, { kind: 'error', message: 'This app only answers its own page.' })
    return
  }
  const url = new URL(req.url || '/', `http://${host}:${port}`)
  if (req.method === 'GET' && url.pathname === '/favicon.ico') {
    res.writeHead(204)
    res.end()
    return
  }
  if (req.method === 'GET' && url.pathname === '/api/todos') {
    try {
      const result = await handleAction({ action: 'fetch_runway' })
      sendJson(res, 200, result)
    } catch (err) {
      sendJson(res, 502, { kind: 'error', message: err instanceof Error ? err.message : String(err) })
    }
    return
  }
  if (req.method === 'GET' && url.pathname === '/api/important') {
    try {
      const result = await handleAction({ action: 'fetch_important' })
      sendJson(res, 200, result)
    } catch (err) {
      sendJson(res, 502, { kind: 'error', message: err instanceof Error ? err.message : String(err) })
    }
    return
  }
  if (req.method === 'POST' && url.pathname === '/api/todos/action') {
    try {
      const body = await readJsonBody(req)
      const result = await handleAction(body)
      sendJson(res, 200, result)
    } catch (err) {
      const msg = err instanceof Error ? err.message : String(err)
      const status = msg.startsWith('Invalid ') || msg.startsWith('Unknown ') || msg.startsWith('Unsupported ') ? 400 : 502
      sendJson(res, status, { kind: 'error', message: msg })
    }
    return
  }
  if (req.method !== 'GET' && req.method !== 'HEAD') {
    res.writeHead(405)
    res.end()
    return
  }
  const rel = url.pathname === '/' ? 'index.html' : url.pathname.replace(/^\/+/, '')
  const filePath = path.resolve(webRoot, rel)
  if (!filePath.startsWith(webRoot + path.sep) && filePath !== webRoot) {
    res.writeHead(403)
    res.end('Forbidden')
    return
  }
  if (!fs.existsSync(filePath) || !fs.statSync(filePath).isFile()) {
    res.writeHead(404)
    res.end('Not found')
    return
  }
  const ext = path.extname(filePath)
  res.writeHead(200, {
    'content-type': MIME[ext] || 'application/octet-stream',
    'cache-control': 'no-store',
  })
  if (req.method === 'HEAD') {
    res.end()
    return
  }
  fs.createReadStream(filePath).pipe(res)
})

server.listen(port, host, () => {
  console.log(`Email To-Dos web app listening on http://${host}:${port} (mxr: ${mxrBin})`)
})
