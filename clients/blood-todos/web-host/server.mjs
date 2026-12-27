import http from 'node:http'
import fs from 'node:fs'
import os from 'node:os'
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

const friendlyMxrError = (raw) => {
  const text = String(raw || '').trim()
  const lower = text.toLowerCase()
  if (lower.includes('enoent') || lower.includes('not found') && lower.includes('spawn')) {
    return 'mxr could not be started. Check that mxr is installed.'
  }
  if (lower.includes('etimedout') || lower.includes('killed') || lower.includes('sigterm') || lower.includes('timed out')) {
    return 'mxr timed out after 45 seconds. The mail service may still be syncing or unreachable.'
  }
  if (lower.includes('connection closed') || lower.includes('cannot connect to daemon') || lower.includes('daemon')) {
    return 'Could not reach the mxr mail service. Check that mxr is running and try again.'
  }
  return text || 'mxr returned an unexpected error.'
}

const sendNotFoundHtml = (res, pathname) => {
  const safePath = String(pathname || '/').replace(/&/g, '&amp;').replace(/</g, '&lt;').replace(/>/g, '&gt;')
  const html = `<!doctype html><html lang="en"><head><meta charset="utf-8"><meta name="viewport" content="width=device-width,initial-scale=1"><title>Page not found · Email To-Dos</title><style>:root{color-scheme:light dark;font:15px/1.5 system-ui,-apple-system,sans-serif}body{margin:0;min-height:100vh;display:grid;place-items:center;padding:24px;background:#0e1015;color:#f3f5f8}.card{max-width:420px;width:100%;padding:28px;border-radius:14px;background:#12151c;border:1px solid #2b3140;text-align:center}h1{margin:0 0 8px;font-size:20px}p{margin:0 0 20px}.muted{color:#969fb2;font-size:13.5px;word-break:break-word}.btn{display:inline-block;padding:9px 16px;border-radius:8px;background:#232934;color:#f3f5f8;text-decoration:none;font-weight:600;font-size:13.5px}.btn:focus-visible{outline:2px solid currentColor;outline-offset:2px}@media(prefers-color-scheme:light){body{background:#ffffff;color:#111318}.card{background:#fafbfd;border-color:#d5dae3}.muted{color:#525b6c}.btn{background:#222631;color:#ffffff}}</style></head><body><main class="card"><h1>Page not found</h1><p class="muted">No page exists at <code>${safePath}</code>.</p><a class="btn" href="/">Back to Email To-Dos</a></main></body></html>`
  res.writeHead(404, {
    'content-type': 'text/html; charset=utf-8',
    'cache-control': 'no-store',
  })
  res.end(html)
}

const cleanMxrStderr = (raw) => {
  const lines = String(raw || '')
    .split(/\r?\n/)
    .map((l) => l.trim())
    .filter((l) => l.length > 0 && !l.startsWith('{"error":'))
    .map((l) => (l.startsWith('Error: ') ? l.slice(7) : l))
  return lines.join(' · ') || String(raw || '').trim()
}

const FIX_COMMAND_ARGS = {
  'mxr status': ['status'],
  'mxr restart': ['restart'],
  'mxr doctor': ['doctor'],
  'mxr todos --format json': ['todos', '--format', 'json'],
  'mxr now --format json': ['now', '--format', 'json'],
}

const runFixCommand = (command) => new Promise((resolve) => {
  const args = FIX_COMMAND_ARGS[command]
  if (!args) {
    resolve({ kind: 'fix_command_result', command, ok: false, exit_code: -1, output: 'That command is not in the allowed recovery list.' })
    return
  }
  execFile(
    mxrBin,
    args,
    { timeout: command === 'mxr restart' ? 330_000 : 15_000, maxBuffer: 256 * 1024 },
    (err, stdout, stderr) => {
      const outTxt = String(stdout || '').trim()
      const errTxt = cleanMxrStderr(stderr || '')
      let combined = [outTxt, errTxt].filter(Boolean).join('\n')
      if (!combined && err) combined = cleanMxrStderr(err.message || 'Command failed.')
      if (combined.length > 2400) combined = `${combined.slice(0, 2400)}\n…`
      const exitCode = err ? (typeof err.code === 'number' ? err.code : -1) : 0
      resolve({
        kind: 'fix_command_result',
        command,
        ok: !err,
        exit_code: exitCode,
        output: combined,
      })
    },
  )
})

const probeMxrStatus = () => new Promise((resolve) => {
  execFile(
    mxrBin,
    ['status', '--format', 'json'],
    { timeout: 4_000, maxBuffer: 512 * 1024 },
    (err, stdout, stderr) => {
      const outText = String(stdout || '').trim()
      if (outText) {
        try {
          const parsed = JSON.parse(outText)
          if (parsed?.error) {
            resolve({
              ok: false,
              timedOut: false,
              errorKind: String(parsed.error.kind || 'error'),
              errorMessage: String(parsed.error.message || stderr || '').trim(),
            })
            return
          }
          resolve({
            ok: true,
            timedOut: false,
            targetDisplay: String(parsed?.daemon_target?.display || ''),
            targetKind: String(parsed?.daemon_target?.kind || ''),
            version: String(parsed?.daemon_version || ''),
            healthClass: String(parsed?.health_class || 'healthy'),
            repairRequired: Boolean(parsed?.repair_required),
            restartRequired: Boolean(parsed?.restart_required),
          })
          return
        } catch {}
      }
      const rawErr = cleanMxrStderr(stderr || err?.message || '')
      const timedOut = Boolean(err?.killed) || /etimedout|timed out|sigterm/i.test(rawErr)
      resolve({
        ok: false,
        timedOut,
        errorKind: timedOut ? 'timed_out' : String(err?.code || 'exit_error'),
        errorMessage: timedOut ? 'timed out after 4s' : (rawErr || 'mxr status failed'),
      })
    },
  )
})

const diagnoseLoadFailure = async (commandLabel, rawErr) => {
  const errText = cleanMxrStderr(rawErr || '')
  const lower = errText.toLowerCase()
  const isNotFound = lower.includes('enoent') || lower.includes('could not be started')
  const isDenied = lower.includes('eacces') || lower.includes('permission denied')
  const isTimeout = lower.includes('timed out') || lower.includes('etimedout') || lower.includes('sigterm')
  if (isNotFound) {
    return {
      eyebrow: 'MXR NOT INSTALLED',
      cause: 'Could not find the mxr executable at the configured path.',
      next_step: 'Install mxr or start the server with MXR_BIN pointing to your mxr binary, then press R.',
      fix_command: 'which mxr',
      technical: `command: ${commandLabel}\nerror:   not found\nbinary:  ${mxrBin}`,
    }
  }
  if (isDenied) {
    return {
      eyebrow: 'PERMISSION DENIED',
      cause: 'System permissions blocked starting the mxr binary.',
      next_step: 'Grant execute permission on mxr, then press R.',
      fix_command: `chmod +x ${mxrBin}`,
      technical: `command: ${commandLabel}\nerror:   permission denied\nbinary:  ${mxrBin}`,
    }
  }
  const probe = await probeMxrStatus()
  const allLower = `${lower} ${String(probe.errorKind || '').toLowerCase()} ${String(probe.errorMessage || '').toLowerCase()}`
  const target = probe.targetDisplay || 'mxr'
  const ver = probe.version ? `v${probe.version}` : ''
  const health = probe.healthClass || 'ok'
  const probeLine = probe.ok
    ? `reachable (${target}${probe.targetKind ? `, ${probe.targetKind}` : ''}${ver ? `, ${ver}` : ''}, ${health})`
    : probe.timedOut
      ? 'timed out after 4s'
      : `${probe.errorKind || 'error'}${probe.errorMessage ? ` · ${probe.errorMessage}` : ''}`
  const technical = `command: ${commandLabel}\nerror:   ${errText || 'failed'}\nstatus:  ${probeLine}\nbinary:  ${mxrBin}`
  if (probe.ok) {
    if (probe.repairRequired) {
      return {
        eyebrow: 'REPAIR REQUIRED',
        cause: `Connected to ${target} (${ver || health}), which reports that the mail store needs repair.`,
        next_step: 'Run mxr doctor in your terminal to repair the store, then press R.',
        fix_command: 'mxr doctor',
        technical,
      }
    }
    if (probe.restartRequired) {
      const isLocal = probe.targetKind === 'unix'
      return {
        eyebrow: 'RESTART REQUIRED',
        cause: `Connected to ${target} (${ver || health}), which needs a daemon restart.`,
        next_step: isLocal
          ? 'Restart the mxr daemon, then press R.'
          : 'Restart mxr on its own computer, then press R.',
        fix_command: isLocal ? 'mxr restart' : 'mxr status',
        technical,
      }
    }
    if (isTimeout) {
      const meta = ver ? `${ver}, ${health}` : health
      return {
        eyebrow: 'SLOW RESPONSE',
        cause: `Connected to ${target} (${meta}), so the server is online, but ${commandLabel} did not finish within 45 seconds.`,
        next_step: 'The server is likely busy syncing mail. Wait a few seconds and press R to retry.',
        fix_command: 'mxr status',
        technical,
      }
    }
    const meta = ver ? `${ver}, ${health}` : health
    return {
      eyebrow: 'QUERY FAILED',
      cause: `Connected to ${target} (${meta}), but ${commandLabel} returned an error.`,
      next_step: 'Run the command below in your terminal to inspect the full output.',
      fix_command: commandLabel,
      technical,
    }
  }
  const isRemote = allLower.includes('https://')
    || allLower.includes('http://')
    || allLower.includes('mxr_daemon_addr')
    || allLower.includes('websocket')
  if (isRemote) {
    return {
      eyebrow: 'CANNOT REACH REMOTE MXR',
      cause: 'Could not connect to your remote mxr server.',
      next_step: 'Check your internet or Tailscale connection, confirm the server is up and your token is valid, then run mxr status or press R.',
      fix_command: 'mxr status',
      technical,
    }
  }
  if (probe.errorKind === 'daemon_unavailable' || allLower.includes('daemon_unavailable') || allLower.includes('no compatible daemon') || allLower.includes('autostart=off')) {
    return {
      eyebrow: 'MXR DAEMON STOPPED',
      cause: 'No local mxr daemon is listening on this machine.',
      next_step: 'Start the local mxr daemon, then press R to retry.',
      fix_command: 'mxr restart',
      technical,
    }
  }
  if (allLower.includes('401') || allLower.includes('403') || allLower.includes('unauthorized') || allLower.includes('unpaired') || allLower.includes('auth')) {
    return {
      eyebrow: 'SIGN-IN REQUIRED',
      cause: "The mxr server rejected this machine's credentials.",
      next_step: 'Check your pairing or re-authenticate in your terminal, then press R.',
      fix_command: 'mxr status',
      technical,
    }
  }
  return {
    eyebrow: 'CANNOT REACH MXR SERVER',
    cause: `Neither ${commandLabel} nor a 4-second mxr status check reached your mxr server.`,
    next_step: 'Check your internet or Tailscale connection and confirm your mxr host is online, then press R.',
    fix_command: 'mxr status',
    technical,
  }
}

const runMxr = (args) => new Promise((resolve, reject) => {
  execFile(
    mxrBin,
    args,
    { timeout: 45_000, maxBuffer: 16 * 1024 * 1024 },
    (err, stdout, stderr) => {
      if (err) {
        reject(new Error(friendlyMxrError(stderr || err.message || 'mxr failed')))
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

const INLINE_ATTACHMENT_MIME = {
  '.pdf': 'application/pdf',
  '.txt': 'text/plain; charset=utf-8',
  '.png': 'image/png',
  '.jpg': 'image/jpeg',
  '.jpeg': 'image/jpeg',
  '.gif': 'image/gif',
  '.webp': 'image/webp',
}

const sanitizeHeaderFilename = (name) => {
  const cleaned = String(name || 'attachment')
    .replace(/[\r\n"\\/]/g, '_')
    .replace(/[^\x20-\x7e]/g, '_')
    .trim()
  return cleaned || 'attachment'
}

const handleOpenAttachment = async (res, url) => {
  const messageId = validateId(url.searchParams.get('message_id'), 'message id')
  const rawIdx = url.searchParams.get('index') || ''
  if (!/^[1-9][0-9]{0,3}$/.test(rawIdx)) {
    throw new Error('Invalid attachment index.')
  }
  const tmpDir = fs.mkdtempSync(path.join(os.tmpdir(), 'email-todos-att-'))
  try {
    const raw = await runMxr(['attachments', 'download', messageId, rawIdx, '--dir', tmpDir, '--format', 'json'])
    const parsed = JSON.parse(raw)
    const entry = Array.isArray(parsed) ? parsed[0] : parsed
    const dlPath = typeof entry?.path === 'string' ? path.resolve(entry.path) : ''
    const resolvedTmp = path.resolve(tmpDir)
    if (!dlPath || !dlPath.startsWith(resolvedTmp + path.sep) || !fs.existsSync(dlPath)) {
      throw new Error('Attachment file could not be read.')
    }
    const filename = typeof entry?.filename === 'string' && entry.filename.trim()
      ? entry.filename.trim()
      : path.basename(dlPath)
    const ext = path.extname(filename).toLowerCase()
    const inlineMime = INLINE_ATTACHMENT_MIME[ext]
    const safeName = sanitizeHeaderFilename(filename)
    const bytes = fs.readFileSync(dlPath)
    res.writeHead(200, {
      'content-type': inlineMime || 'application/octet-stream',
      'content-disposition': `${inlineMime ? 'inline' : 'attachment'}; filename="${safeName}"`,
      'content-length': String(bytes.length),
      'x-content-type-options': 'nosniff',
      'cache-control': 'no-store',
    })
    res.end(bytes)
  } finally {
    fs.rmSync(tmpDir, { recursive: true, force: true })
  }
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
    cat = {
      text_plain: parsed?.text_plain ?? null,
      text_html: parsed?.text_html ?? null,
      attachments: Array.isArray(parsed?.attachments) ? parsed.attachments : [],
    }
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
  if (action === 'run_fix_command') {
    return runFixCommand(String(body?.command || '').trim())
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
  if (action === 'extract_payment_details') {
    const id = validateId(body?.todo_id, 'to-do id')
    const raw = await runMxr(['todos', 'payment-details', '--format', 'json', id])
    const details = JSON.parse(raw)
    return { kind: 'payment_details', details }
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
  if (req.method === 'GET' && url.pathname === '/api/attachments/open') {
    try {
      await handleOpenAttachment(res, url)
    } catch (err) {
      const msg = err instanceof Error ? err.message : String(err)
      const status = msg.startsWith('Invalid ') ? 400 : 502
      sendJson(res, status, { kind: 'error', message: msg })
    }
    return
  }
  if (req.method === 'POST' && url.pathname === '/api/todos/action') {
    let body = {}
    try {
      body = await readJsonBody(req)
      const result = await handleAction(body)
      sendJson(res, 200, result)
    } catch (err) {
      const msg = err instanceof Error ? err.message : String(err)
      const status = msg.startsWith('Invalid ') || msg.startsWith('Unknown ') || msg.startsWith('Unsupported ') ? 400 : 502
      let diagnosis = undefined
      if (status === 502 && (body?.action === 'fetch_runway' || body?.action === 'fetch_important')) {
        const cmdLabel = body.action === 'fetch_important' ? 'mxr now --format json' : 'mxr todos --format json'
        diagnosis = await diagnoseLoadFailure(cmdLabel, msg)
      }
      sendJson(res, status, diagnosis ? { kind: 'error', message: msg, diagnosis } : { kind: 'error', message: msg })
    }
    return
  }
  if (url.pathname.startsWith('/api/')) {
    sendJson(res, 404, { kind: 'error', message: `Unknown API route: ${url.pathname}` })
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
    sendNotFoundHtml(res, url.pathname)
    return
  }
  if (!fs.existsSync(filePath) || !fs.statSync(filePath).isFile()) {
    sendNotFoundHtml(res, url.pathname)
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
