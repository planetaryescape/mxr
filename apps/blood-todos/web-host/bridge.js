import { playWebCue, triggerHaptic } from './sound.js'

const PREFS_KEY = 'email-todos-prefs'
let actionQueue = Promise.resolve()
let prefsSent = false

const readPrefs = () => {
  const fallback = { dark: !window.matchMedia('(prefers-color-scheme: light)').matches, sound: true }
  try {
    const saved = JSON.parse(window.localStorage.getItem(PREFS_KEY) ?? 'null')
    if (!saved || typeof saved !== 'object') return fallback
    return {
      dark: typeof saved.dark === 'boolean' ? saved.dark : fallback.dark,
      sound: typeof saved.sound === 'boolean' ? saved.sound : fallback.sound,
    }
  } catch {
    return fallback
  }
}

const applyTheme = (dark) => {
  document.documentElement.dataset.theme = dark ? 'dark' : 'light'
}

const savePrefs = ({ dark, sound }) => {
  applyTheme(dark)
  try {
    window.localStorage.setItem(PREFS_KEY, JSON.stringify({ dark, sound }))
  } catch {}
}

const prefs = readPrefs()
applyTheme(prefs.dark)

const dispatchEventToWasm = (payload) => {
  const detail = typeof payload === 'string' ? payload : JSON.stringify(payload)
  window.dispatchEvent(new CustomEvent('blood-mxr-event', { detail }))
}

const runAction = async (req) => {
  const fail = (message) => dispatchEventToWasm(
    req.action === 'load_email'
      ? { kind: 'email_error', todo_id: req.todo_id, message }
      : req.action === 'fetch_important'
        ? { kind: 'important_error', message }
        : { kind: 'error', message },
  )
  try {
    const res = await fetch('/api/todos/action', {
      method: 'POST',
      headers: { 'content-type': 'application/json' },
      body: JSON.stringify(req),
    })
    const text = await res.text()
    if (!res.ok) {
      let message = `Request failed (${res.status}).`
      try {
        const parsed = JSON.parse(text)
        if (parsed && typeof parsed.message === 'string' && parsed.message.length > 0) {
          message = parsed.message
        }
      } catch {}
      fail(message)
      return
    }
    dispatchEventToWasm(text)
  } catch {
    fail('Could not reach the app server. Check that it is running.')
  }
}

window.__bloodMxrHost = {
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
    if (req.action === 'load_email') {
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
