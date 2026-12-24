import { playWebCue, triggerHaptic } from './sound.js'

const PREFS_KEY = 'email-todos-prefs'
const FETCH_TIMEOUT_MS = 50_000
let actionQueue = Promise.resolve()
let prefsSent = false
let prevHtmlPreviewFocus = null

const detectMac = () => /Mac|iPhone|iPad|iPod/i.test(navigator.platform || navigator.userAgent || '')

const readPrefs = () => {
  const isMac = detectMac()
  const fallback = {
    dark: !window.matchMedia('(prefers-color-scheme: light)').matches,
    sound: true,
    haptics: true,
    frosted: true,
    hotkey: { ch: 116, cmd: true, shift: true, opt: true, ctrl: isMac },
    is_macos: isMac,
    platform: isMac ? 'Web (macOS)' : 'Web',
  }
  try {
    const saved = JSON.parse(window.localStorage.getItem(PREFS_KEY) ?? 'null')
    if (!saved || typeof saved !== 'object') return fallback
    return {
      dark: typeof saved.dark === 'boolean' ? saved.dark : fallback.dark,
      sound: typeof saved.sound === 'boolean' ? saved.sound : fallback.sound,
      haptics: typeof saved.haptics === 'boolean' ? saved.haptics : fallback.haptics,
      frosted: typeof saved.frosted === 'boolean' ? saved.frosted : fallback.frosted,
      hotkey: saved.hotkey && typeof saved.hotkey === 'object' ? saved.hotkey : fallback.hotkey,
      is_macos: isMac,
      platform: fallback.platform,
    }
  } catch {
    return fallback
  }
}

const applyTheme = (dark, frosted = true) => {
  document.documentElement.dataset.theme = dark ? 'dark' : 'light'
  document.documentElement.dataset.glass = frosted ? 'on' : 'off'
}

const savePrefs = ({ dark, sound, haptics, frosted, hotkey }) => {
  applyTheme(dark, frosted)
  try {
    window.localStorage.setItem(PREFS_KEY, JSON.stringify({ dark, sound, haptics, frosted, hotkey }))
  } catch {}
}

const prefs = readPrefs()
applyTheme(prefs.dark, prefs.frosted)

const dispatchEventToWasm = (payload) => {
  const detail = typeof payload === 'string' ? payload : JSON.stringify(payload)
  window.dispatchEvent(new CustomEvent('blood-mxr-event', { detail }))
}

const syncOfflineBanner = () => {
  const banner = document.getElementById('offline-banner')
  if (banner) banner.hidden = navigator.onLine !== false
}

window.addEventListener('offline', () => {
  syncOfflineBanner()
})

window.addEventListener('online', () => {
  syncOfflineBanner()
  actionQueue = actionQueue
    .then(() => runAction({ action: 'fetch_runway' }))
    .then(() => runAction({ action: 'fetch_important' }))
})

document.addEventListener('DOMContentLoaded', () => {
  syncOfflineBanner()
  document.getElementById('offline-retry')?.addEventListener('click', () => {
    syncOfflineBanner()
    actionQueue = actionQueue
      .then(() => runAction({ action: 'fetch_runway' }))
      .then(() => runAction({ action: 'fetch_important' }))
  })
  document.getElementById('error-reload')?.addEventListener('click', () => {
    window.location.reload()
  })
})

const runAction = async (req) => {
  const fail = (message, diagnosis) => dispatchEventToWasm(
    req.action === 'load_email'
      ? { kind: 'email_error', todo_id: req.todo_id, message }
      : req.action === 'extract_payment_details'
        ? { kind: 'payment_details_error', todo_id: req.todo_id, message }
        : req.action === 'run_fix_command'
          ? { kind: 'fix_command_result', command: req.command || '', ok: false, exit_code: -1, output: message }
          : req.action === 'fetch_important'
            ? (diagnosis ? { kind: 'important_error', message, diagnosis } : { kind: 'important_error', message })
            : (diagnosis ? { kind: 'error', message, diagnosis } : { kind: 'error', message }),
  )
  if (navigator.onLine === false) {
    syncOfflineBanner()
    fail('You are offline. Reconnect to sync changes.', {
      eyebrow: 'OFFLINE',
      cause: 'This browser reports no active network connection.',
      next_step: 'Reconnect to the internet or Tailscale and the app will sync automatically.',
      fix_command: '',
      technical: 'browser: navigator.onLine = false',
    })
    return
  }
  const controller = new AbortController()
  const timer = window.setTimeout(() => controller.abort(), FETCH_TIMEOUT_MS)
  try {
    const res = await fetch('/api/todos/action', {
      method: 'POST',
      headers: { 'content-type': 'application/json' },
      body: JSON.stringify(req),
      signal: controller.signal,
    })
    const text = await res.text()
    if (!res.ok) {
      let message = `Request failed (${res.status}).`
      let diagnosis = undefined
      try {
        const parsed = JSON.parse(text)
        if (parsed && typeof parsed.message === 'string' && parsed.message.length > 0) {
          message = parsed.message
        }
        if (parsed && parsed.diagnosis && typeof parsed.diagnosis === 'object') {
          diagnosis = parsed.diagnosis
        }
      } catch {}
      fail(message, diagnosis)
      return
    }
    dispatchEventToWasm(text)
  } catch (err) {
    if (err && err.name === 'AbortError') {
      fail('Request timed out after 50 seconds.', {
        eyebrow: 'TIMED OUT',
        cause: 'The local web server did not answer within 50 seconds.',
        next_step: 'Run mxr status to see whether mxr is reachable or busy syncing, then press R.',
        fix_command: 'mxr status',
        technical: `endpoint: POST /api/todos/action (${req.action})\nerror:    aborted after 50s`,
      })
    } else if (navigator.onLine === false) {
      syncOfflineBanner()
      fail('You are offline. Reconnect to sync changes.', {
        eyebrow: 'OFFLINE',
        cause: 'This browser reports no active network connection.',
        next_step: 'Reconnect to the internet or Tailscale and the app will sync automatically.',
        fix_command: '',
        technical: 'browser: navigator.onLine = false',
      })
    } else {
      fail('Could not reach the local Email To-Dos server.', {
        eyebrow: 'LOCAL SERVER STOPPED',
        cause: `The browser could not connect to ${window.location.origin}.`,
        next_step: 'Start the Email To-Dos web server in your terminal, then press R.',
        fix_command: 'node clients/blood-todos/web-host/server.mjs',
        technical: `origin:   ${window.location.origin}\nendpoint: POST /api/todos/action (${req.action})\nerror:    network connection refused`,
      })
    }
  } finally {
    window.clearTimeout(timer)
  }
}

const openAttachmentSafe = async (req) => {
  const msgId = encodeURIComponent(String(req.message_id || ''))
  const idx = encodeURIComponent(String(req.index || 1))
  const filename = String(req.filename || 'attachment')
  const url = `/api/attachments/open?message_id=${msgId}&index=${idx}`
  const controller = new AbortController()
  const timer = window.setTimeout(() => controller.abort(), FETCH_TIMEOUT_MS)
  try {
    const res = await fetch(url, { signal: controller.signal })
    if (!res.ok) {
      let message = `Could not open ${filename}.`
      try {
        const parsed = await res.json()
        if (parsed && typeof parsed.message === 'string' && parsed.message.length > 0) {
          message = parsed.message
        }
      } catch {}
      dispatchEventToWasm({ kind: 'notice_error', message })
      return
    }
    const blob = await res.blob()
    const blobUrl = URL.createObjectURL(blob)
    const a = document.createElement('a')
    a.href = blobUrl
    a.target = '_blank'
    a.rel = 'noopener noreferrer'
    const disp = res.headers.get('content-disposition') || ''
    if (disp.startsWith('attachment')) a.download = filename
    document.body.appendChild(a)
    a.click()
    a.remove()
    window.setTimeout(() => URL.revokeObjectURL(blobUrl), 60_000)
    dispatchEventToWasm({
      kind: 'mutation',
      summary: `Opened ${filename}.`,
      mutation_id: '',
      scope: 'none',
    })
  } catch (err) {
    const msg = err && err.name === 'AbortError'
      ? `Timed out opening ${filename}. Try again.`
      : (navigator.onLine === false ? 'You are offline. Reconnect to open attachments.' : `Could not open ${filename}.`)
    dispatchEventToWasm({ kind: 'notice_error', message: msg })
  } finally {
    window.clearTimeout(timer)
  }
}

const copyTextSafe = async (label, text) => {
  try {
    if (navigator.clipboard && typeof navigator.clipboard.writeText === 'function') {
      await navigator.clipboard.writeText(text)
      return
    }
    const ta = document.createElement('textarea')
    ta.value = text
    ta.setAttribute('readonly', '')
    ta.style.position = 'fixed'
    ta.style.opacity = '0'
    document.body.appendChild(ta)
    ta.select()
    const ok = document.execCommand('copy')
    ta.remove()
    if (!ok) throw new Error('copy rejected')
  } catch {
    dispatchEventToWasm({
      kind: 'notice_error',
      message: `Could not copy ${label} to clipboard. Select and copy it manually.`,
    })
  }
}

const showSandboxedHtml = (subject, html) => {
  prevHtmlPreviewFocus = document.activeElement instanceof HTMLElement ? document.activeElement : null
  let modal = document.getElementById('html-preview')
  if (!modal) {
    modal = document.createElement('div')
    modal.id = 'html-preview'
    modal.setAttribute('role', 'dialog')
    modal.setAttribute('aria-modal', 'true')
    modal.setAttribute('aria-labelledby', 'hp-title')
    modal.innerHTML = `<div class="hp-sheet"><div class="hp-bar"><span id="hp-title" class="hp-title"></span><button type="button" class="hp-close">Close (Esc)</button></div><iframe class="hp-frame" sandbox="" referrerpolicy="no-referrer" title="Original HTML email preview"></iframe></div>`
    modal.addEventListener('click', (e) => { if (e.target === modal) closeSandboxedHtml() })
    modal.querySelector('.hp-close').addEventListener('click', closeSandboxedHtml)
    document.body.appendChild(modal)
  }
  const esc = (s) => String(s ?? '').replace(/&/g, '&amp;').replace(/</g, '&lt;').replace(/>/g, '&gt;')
  modal.querySelector('#hp-title').textContent = subject || 'HTML email preview'
  const frame = modal.querySelector('.hp-frame')
  frame.srcdoc = `<!doctype html><html><head><meta charset="utf-8"><meta http-equiv="Content-Security-Policy" content="default-src 'none'; style-src 'unsafe-inline'; img-src data:;"><style>body{font:14px/1.55 system-ui,-apple-system,sans-serif;margin:20px;color:#111318;background:#ffffff;word-wrap:break-word}img{max-width:100%;height:auto}</style><title>${esc(subject)}</title></head><body>${html}</body></html>`
  modal.hidden = false
  modal.querySelector('.hp-close').focus()
}

const closeSandboxedHtml = () => {
  const modal = document.getElementById('html-preview')
  if (modal && !modal.hidden) {
    modal.hidden = true
    if (prevHtmlPreviewFocus && prevHtmlPreviewFocus.isConnected) {
      prevHtmlPreviewFocus.focus()
    }
    prevHtmlPreviewFocus = null
  }
}

window.addEventListener('keydown', (e) => {
  const modal = document.getElementById('html-preview')
  if (!modal || modal.hidden) return
  if (e.key === 'Escape') {
    e.preventDefault()
    e.stopImmediatePropagation()
    closeSandboxedHtml()
    return
  }
  if (e.key === 'Tab') {
    e.preventDefault()
    e.stopImmediatePropagation()
    modal.querySelector('.hp-close')?.focus()
  }
}, true)

window.__bloodMxrHost = {
  onReady() {
    if (!prefsSent) {
      prefsSent = true
      dispatchEventToWasm({ kind: 'prefs', ...prefs })
    }
  },
  onAction(rawJson) {
    if (!prefsSent) {
      prefsSent = true
      dispatchEventToWasm({ kind: 'prefs', ...prefs })
    }
    const req = JSON.parse(rawJson)
    if (req.action === 'save_prefs') {
      savePrefs(req)
      return
    }
    if (req.action === 'open_email_html') {
      showSandboxedHtml(req.subject || '', req.html || '')
      return
    }
    if (req.action === 'open_attachment') {
      void openAttachmentSafe(req)
      return
    }
    if (req.action === 'copy_text') {
      void copyTextSafe(String(req.label || 'text'), String(req.text || ''))
      return
    }
    if (req.action === 'load_email' || req.action === 'extract_payment_details' || req.action === 'run_fix_command') {
      void runAction(req)
      return
    }
    actionQueue = actionQueue.then(() => runAction(req))
  },
  onFeedback(rawJson) {
    try {
      const ev = JSON.parse(rawJson)
      if (ev?.haptics && ev?.haptic) triggerHaptic(ev.haptic)
      if (ev?.sound && ev?.cue) playWebCue(ev.cue)
    } catch {}
  },
}
