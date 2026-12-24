import fs from 'node:fs'
import path from 'node:path'

const outDir = process.argv[2]
if (!outDir) {
  throw new Error('Usage: node patch-host.mjs <dist-web-dir>')
}

const replaceOnce = (filePath, target, replacement) => {
  const src = fs.readFileSync(filePath, 'utf8')
  const idx = src.indexOf(target)
  if (idx === -1) {
    throw new Error(`Anchor not found in ${filePath}: ${target}`)
  }
  if (src.indexOf(target, idx + target.length) !== -1) {
    throw new Error(`Anchor matched more than once in ${filePath}: ${target}`)
  }
  const next = src.slice(0, idx) + replacement + src.slice(idx + target.length)
  fs.writeFileSync(filePath, next, 'utf8')
}

const windowPath = path.join(outDir, 'window.js')
replaceOnce(
  windowPath,
  '  return {\n    get dead() { return dead },',
  `  let actionBufPtr = 0
  let actionBufCap = 0
  let feedbackBufPtr = 0
  let feedbackBufCap = 0
  let eventBufPtr = 0
  let eventBufCap = 0

  function ensureScratch(curPtr, curCap, need) {
    if (need <= curCap && curPtr) return [curPtr, curCap]
    let nextCap = curCap > 0 ? curCap : 256
    while (nextCap < need) nextCap *= 2
    if (curPtr) e.blood_free(curPtr, curCap)
    return [alloc(nextCap), nextCap]
  }

  return {
    get dead() { return dead },
    pushHostEvent(jsonText) {
      const payload = encoder.encode(jsonText)
      if (payload.length === 0) return false
      return guard(() => {
        const [ptr, cap] = ensureScratch(eventBufPtr, eventBufCap, payload.length)
        eventBufPtr = ptr
        eventBufCap = cap
        new Uint8Array(e.memory.buffer, ptr, payload.length).set(payload)
        return !!e.push_host_event(handle, ptr, payload.length)
      })
    },
    popHostAction() {
      return guard(() => {
        const [ptr, cap] = ensureScratch(actionBufPtr, actionBufCap, Math.max(actionBufCap, 256))
        actionBufPtr = ptr
        actionBufCap = cap
        let need = e.pop_host_action(handle, actionBufPtr, actionBufCap) >>> 0
        if (need === 0) return null
        if (need > actionBufCap) {
          const [p2, c2] = ensureScratch(actionBufPtr, actionBufCap, need)
          actionBufPtr = p2
          actionBufCap = c2
          need = e.pop_host_action(handle, actionBufPtr, actionBufCap) >>> 0
          if (need === 0 || need > actionBufCap) return null
        }
        return decoder.decode(new Uint8Array(e.memory.buffer, actionBufPtr, need))
      })
    },
    popFeedback() {
      if (typeof e.pop_feedback !== 'function') return null
      return guard(() => {
        const [ptr, cap] = ensureScratch(feedbackBufPtr, feedbackBufCap, Math.max(feedbackBufCap, 128))
        feedbackBufPtr = ptr
        feedbackBufCap = cap
        let need = e.pop_feedback(handle, feedbackBufPtr, feedbackBufCap) >>> 0
        if (need === 0) return null
        if (need > feedbackBufCap) {
          const [p2, c2] = ensureScratch(feedbackBufPtr, feedbackBufCap, need)
          feedbackBufPtr = p2
          feedbackBufCap = c2
          need = e.pop_feedback(handle, feedbackBufPtr, feedbackBufCap) >>> 0
          if (need === 0 || need > feedbackBufCap) return null
        }
        return decoder.decode(new Uint8Array(e.memory.buffer, feedbackBufPtr, need))
      })
    },`
)

replaceOnce(
  windowPath,
  '      e.blood_free(headerPtr, HEADER_BYTES)',
  `      e.blood_free(headerPtr, HEADER_BYTES)
      if (actionBufPtr) { e.blood_free(actionBufPtr, actionBufCap); actionBufPtr = 0; actionBufCap = 0 }
      if (feedbackBufPtr) { e.blood_free(feedbackBufPtr, feedbackBufCap); feedbackBufPtr = 0; feedbackBufCap = 0 }
      if (eventBufPtr) { e.blood_free(eventBufPtr, eventBufCap); eventBufPtr = 0; eventBufCap = 0 }`
)

const hostPath = path.join(outDir, 'host.js')
replaceOnce(
  hostPath,
  '    if (tornDown || ui.dead) return null\n    if (sendSeq !== mySeq) return lastFrame',
  `    if (tornDown || ui.dead) return null
    if (typeof ui.popHostAction === 'function' && window.__bloodMxrHost?.onAction) {
      while (true) {
        const actionJson = ui.popHostAction()
        if (!actionJson) break
        queueMicrotask(() => window.__bloodMxrHost.onAction(actionJson))
      }
    }
    if (typeof ui.popFeedback === 'function' && window.__bloodMxrHost?.onFeedback) {
      while (true) {
        const fbJson = ui.popFeedback()
        if (!fbJson) break
        window.__bloodMxrHost.onFeedback(fbJson)
      }
    }
    if (sendSeq !== mySeq) return lastFrame`
)

replaceOnce(
  hostPath,
  '    listen(window, \'blur\', () => { releasePointer(); send(ev.cancel) })',
  `    listen(window, 'blur', () => { releasePointer(); send(ev.cancel) })
    listen(window, 'blood-mxr-event', e => {
      if (tornDown || ui.dead || typeof ui.pushHostEvent !== 'function') return
      ui.pushHostEvent(String(e.detail ?? ''))
      send()
    })
    window.__bloodMxrHost?.onReady?.()`
)

replaceOnce(
  hostPath,
  '        b.style.width = `${w}px`\n        b.style.height = `${h}px`',
  `        b.style.width = \`\${w}px\`
        b.style.height = \`\${h}px\`
        const clippedSliver = !input && (w < 24 || h < 24)
        b.style.display = clippedSliver ? 'none' : ''
        if (clippedSliver) b.setAttribute('aria-hidden', 'true')
        else b.removeAttribute('aria-hidden')`
)

replaceOnce(
  hostPath,
  '        if (b.ariaLabel !== c.name) b.ariaLabel = c.name',
  `        if (b.ariaLabel !== c.name) b.ariaLabel = c.name
        if (input && b.placeholder !== c.name) b.placeholder = c.name`
)

replaceOnce(
  hostPath,
  "const keyCode = key => key === 'Enter' ? 13",
  `const isMacPlatform = typeof navigator !== 'undefined' && /Mac|iPhone|iPad|iPod/i.test(navigator.platform || navigator.userAgent || '')
const modBits = e => (e.metaKey ? 1 : 0) | (e.shiftKey ? 2 : 0) | (e.altKey ? 4 : 0) | (e.ctrlKey ? 8 : 0)
const chordModBits = e => {
  const m = modBits(e)
  if (!isMacPlatform && e.ctrlKey && !e.metaKey && !e.altKey) {
    const k = typeof e.key === 'string' ? e.key.toLowerCase() : ''
    if (k === ',' || k === 'k' || k === 'f' || k === 'r' || k === 'o' || k === 'enter' || (k >= '1' && k <= '7') || k === 'z' || (e.shiftKey && (k === 'l' || k === 'm' || k === 't' || e.code === 'Space'))) {
      return (m & ~8) | 1
    }
  }
  return m
}
const chordKeyCode = e => {
  if (e.code === 'Space' || e.key === ' ') return 32
  if (typeof e.code === 'string') {
    const km = /^Key([A-Z])$/.exec(e.code)
    if (km) return km[1].toLowerCase().codePointAt(0)
    const dm = /^Digit([0-9])$/.exec(e.code)
    if (dm) return dm[1].codePointAt(0)
  }
  return (typeof e.key === 'string' && e.key.length === 1) ? e.key.toLowerCase().codePointAt(0) : keyCode(e.key)
}
const isAppChord = e => {
  const isAlnumOrSpace = e.code === 'Space' || e.key === ' ' || (typeof e.code === 'string' && (/^Key[A-Z]$/.test(e.code) || /^Digit[0-9]$/.test(e.code)))
  if (e.altKey && !e.metaKey && !e.ctrlKey && (e.key === 'ArrowUp' || e.key === 'ArrowDown')) return true
  if (e.altKey && isAlnumOrSpace && !isTextTarget(e.target)) return true
  if ((e.metaKey || e.ctrlKey) && (e.shiftKey || e.altKey) && isAlnumOrSpace) {
    if (e.code === 'KeyI' && e.altKey && (e.metaKey || e.ctrlKey) && !e.shiftKey) return false
    return true
  }
  if (e.ctrlKey && !e.metaKey && !e.altKey && !e.shiftKey && !isTextTarget(e.target) && (e.key === 'd' || e.key === 'u' || e.key === 'e' || e.key === 'y')) return true
  if (!(e.metaKey || e.ctrlKey) || e.altKey) return false
  const k = typeof e.key === 'string' ? e.key.toLowerCase() : ''
  if (k === 'd' && e.ctrlKey && !e.metaKey && isTextTarget(e.target)) return false
  if (k === ',' || k === 'k' || k === 'f' || k === 'r' || k === 'd' || k === 'o' || k === 'enter') return true
  if (k >= '0' && k <= '7') return true
  if (k === 'z' && !isTextTarget(e.target)) return true
  return false
}
const isRepeatAllowed = e =>
  e.key === 'ArrowUp' || e.key === 'ArrowDown' || e.key === 'PageUp' || e.key === 'PageDown'
  || e.key === 'j' || e.key === 'k' || e.key === 'J' || e.key === 'K'
  || (e.ctrlKey && (e.key === 'd' || e.key === 'u' || e.key === 'e' || e.key === 'y'))
const keyCode = key => key === 'Enter' ? 13
  : key === 'Backspace' ? 127
  : key === 'Delete' ? 63272
  : key === 'ArrowUp' ? 63232
  : key === 'ArrowDown' ? 63233
  : key === 'ArrowLeft' ? 63234
  : key === 'ArrowRight' ? 63235
  : key === 'Home' ? 63273
  : key === 'End' ? 63275
  : key === 'PageUp' ? 63276
  : key === 'PageDown' ? 63277`
)

replaceOnce(
  hostPath,
  `  const onKeyDown = e => {
    if (e.defaultPrevented || e.metaKey || e.altKey || e.ctrlKey || e.isComposing) return
    const wasPointer = !!(getPointerMode && getPointerMode())
    if (isTextTarget(e.target)) {
      if (e.target.isComposing?.()) return
      if (e.key === 'Escape' && isEditableTarget(e.target) && inAccess(e.target)) {
        e.preventDefault()
        setClass('pointer-focus', false)
        if (!e.repeat) send(ev.key, e.shiftKey ? 2 : 0, 27)
        else if (wasPointer) send(ev.key, 0, 0)
        return
      }
      if (e.key === 'Tab') {
        setClass('pointer-focus', false)
        if (wasPointer) send(ev.key, 0, 0)
      }
      return
    }
    const code = keyCode(e.key)
    if (code || isNavKey(e.key)) setClass('pointer-focus', false)
    if (!code) {
      // Emit zero-key sentinel when switching from pointer to keyboard so Blood clears
      // pointer modality without preventing native Tab/Shift+Tab or arrow navigation.
      if (wasPointer && isNavKey(e.key)) send(ev.key, 0, 0)
      return
    }
    e.preventDefault()
    if (!e.repeat) send(ev.key, e.shiftKey ? 2 : 0, code)
    else if (wasPointer) send(ev.key, 0, 0)
  }`,
  `  const onKeyDown = e => {
    if (e.defaultPrevented || e.isComposing) return
    const wasPointer = !!(getPointerMode && getPointerMode())
    if (isAppChord(e)) {
      e.preventDefault()
      setClass('pointer-focus', false)
      const ch = chordKeyCode(e)
      if (!e.repeat || isRepeatAllowed(e)) send(ev.key, chordModBits(e), ch)
      return
    }
    if (e.metaKey || e.altKey || e.ctrlKey) return
    if (isTextTarget(e.target)) {
      if (e.target.isComposing?.()) return
      if ((e.key === 'Escape' || e.key === 'Enter' || e.key === 'ArrowUp' || e.key === 'ArrowDown') && isEditableTarget(e.target) && inAccess(e.target)) {
        e.preventDefault()
        setClass('pointer-focus', false)
        const c = keyCode(e.key)
        if (!e.repeat || e.key === 'ArrowUp' || e.key === 'ArrowDown') send(ev.key, modBits(e), c)
        else if (wasPointer) send(ev.key, 0, 0)
        return
      }
      if (e.key === 'Tab') {
        setClass('pointer-focus', false)
        if (wasPointer) send(ev.key, 0, 0)
      }
      return
    }
    if (e.key === 'Tab' && !e.shiftKey && document.querySelector('#access-overlay button[aria-label="Full app"]')) {
      e.preventDefault()
      setClass('pointer-focus', false)
      if (!e.repeat) send(ev.key, 0, 9)
      return
    }
    const code = keyCode(e.key)
    if (code || isNavKey(e.key)) setClass('pointer-focus', false)
    if (code) {
      e.preventDefault()
      if (!e.repeat || isRepeatAllowed(e)) send(ev.key, modBits(e), code)
      else if (wasPointer) send(ev.key, 0, 0)
      return
    }
    if (typeof e.key === 'string' && e.key.length === 1) {
      e.preventDefault()
      setClass('pointer-focus', false)
      if (!e.repeat || isRepeatAllowed(e)) send(ev.key, modBits(e), e.key.codePointAt(0))
      else if (wasPointer) send(ev.key, 0, 0)
      return
    }
    if (wasPointer && isNavKey(e.key)) send(ev.key, 0, 0)
  }`
)

replaceOnce(
  hostPath,
  "      if (e.defaultPrevented || !noMod || e.isComposing) return",
  `      if (e.defaultPrevented || e.isComposing) return
      if (isAppChord(e)) {
        e.preventDefault()
        const ch = chordKeyCode(e)
        if (!e.repeat || isRepeatAllowed(e)) send(ev.key, chordModBits(e), ch)
        return
      }
      if (!noMod) return
      if (!isTextTarget(e.target) && e.key === 'Tab' && !e.shiftKey && document.querySelector('#access-overlay button[aria-label="Full app"]')) {
        e.preventDefault()
        if (!e.repeat) send(ev.key, 0, 9)
        return
      }`
)

replaceOnce(
  hostPath,
  "if (e.key === 'PageDown' || e.key === 'PageUp') {",
  "if (false && (e.key === 'PageDown' || e.key === 'PageUp')) {"
)
replaceOnce(
  hostPath,
  "      } else if (typeof e.key === 'string' && e.key.length === 1) {",
  `      } else if (keyCode(e.key)) {
        e.preventDefault()
        if (!e.repeat || isRepeatAllowed(e)) send(ev.key, modBits(e), keyCode(e.key))
      } else if (typeof e.key === 'string' && e.key.length === 1) {`
)

replaceOnce(
  hostPath,
  '    lastInterleaved = !!draw(frame, width, height, scale, { baseInk: ink, overlayInk, showShapes, showLabels })',
  `    lastInterleaved = !!draw(frame, width, height, scale, { baseInk: ink, overlayInk, showShapes, showLabels })
    paintStrokes(ink, overlayInk, frame, scale)`
)
fs.writeFileSync(hostPath, `import { paintStrokes } from './strokes.js'\n${fs.readFileSync(hostPath, 'utf8')}`, 'utf8')

const renderPath = path.join(outDir, 'render.js')
replaceOnce(
  renderPath,
  `      if (strokeStyle) {
        ctx.clip()
        ctx.lineWidth = 2 * border`,
  `      if (kind === QUAD_KIND.glass || kind === QUAD_KIND.glassPill) {
        ctx.save()
        try {
          ctx.clip()
          const wash = Math.min(0.22, Math.max(0.03, finiteNonNeg(half(p + QUAD.shadow + 4))))
          const sheenG = ctx.createLinearGradient(x, y, x, y + Math.max(12, h * 0.55))
          sheenG.addColorStop(0, \`rgba(255,255,255,\${(wash * 2.4).toFixed(3)})\`)
          sheenG.addColorStop(0.45, \`rgba(255,255,255,\${(wash * 0.65).toFixed(3)})\`)
          sheenG.addColorStop(1, 'rgba(255,255,255,0)')
          ctx.fillStyle = sheenG
          ctx.fillRect(x, y, w, h)
        } finally {
          ctx.restore()
        }
      }
      if (strokeStyle) {
        ctx.clip()
        if (kind === QUAD_KIND.glass || kind === QUAD_KIND.glassPill) {
          const rimG = ctx.createLinearGradient(x, y, x, y + h)
          rimG.addColorStop(0, strokeStyle)
          rimG.addColorStop(0.35, strokeStyle)
          rimG.addColorStop(1, 'rgba(128,140,164,0.42)')
          strokeStyle = rimG
        }
        ctx.lineWidth = 2 * border`
)
replaceOnce(
  renderPath,
  'function paintRun(ink, r, scale) {',
  `const LINE_PER_PT = 16 / 13

function wrapRun(ink, text, width) {
  const lines = []
  let line = ''
  for (const word of text.split(' ')) {
    const next = line ? line + ' ' + word : word
    if (line && ink.measureText(next).width > width) {
      lines.push(line)
      line = word
    } else {
      line = next
    }
  }
  lines.push(line)
  return lines
}

function paintRun(ink, r, scale) {`
)
replaceOnce(
  renderPath,
  '    ink.fillText(text, x + (align & 3) * w / 2, Math.round((y + h / 2) * scale) / scale, w)',
  `    const lineHeight = size * LINE_PER_PT
    const left = x + (align & 3) * w / 2
    if (h > lineHeight * 1.5 && ink.measureText(text).width > w) {
      const lines = wrapRun(ink, text, w)
      const top = y + (h - lines.length * lineHeight) / 2
      lines.forEach((line, i) => ink.fillText(line, left, Math.round((top + (i + 0.5) * lineHeight) * scale) / scale, w))
      return
    }
    ink.fillText(text, left, Math.round((y + h / 2) * scale) / scale, w)`
)
replaceOnce(
  hostPath,
  "const firstOv = [...(accessOverlay.children ?? [])].find(ch => !ch.disabled && !ch.dataset?.offscreen && typeof ch.focus === 'function')",
  "const firstOv = nextFocus === 0n ? null : [...(accessOverlay.children ?? [])].find(ch => !ch.disabled && !ch.dataset?.offscreen && typeof ch.focus === 'function')"
)
replaceOnce(
  hostPath,
  '      const focusMoved = nextFocus !== prevFocus',
  `      if (wantModal && prevOverlayAriaLabel === null && accessOverlay.getAttribute?.('aria-labelledby') == null) {
        let dialogLabel = 'Dialog'
        if (accessOverlay.querySelector?.('input[placeholder*="Type a command"]')) {
          dialogLabel = 'Command palette'
        } else if (accessOverlay.querySelector?.('button[aria-label="Full app"]')) {
          dialogLabel = 'Quick Launcher'
        } else {
          const headingRun = (frame.runs ?? []).find(r => r.overlay && r.size >= 14.5 && typeof r.text === 'string' && r.text.trim().length > 0)
          if (headingRun) dialogLabel = headingRun.text.trim()
        }
        if (accessOverlay.getAttribute?.('aria-label') !== dialogLabel) {
          accessOverlay.setAttribute?.('aria-label', dialogLabel)
        }
      }
      const focusMoved = nextFocus !== prevFocus`
)
replaceOnce(
  hostPath,
  'else if (modalJustOpened && activeWasOwned && (!accessOverlay.contains(active) || active.isConnected === false)) {',
  'else if (modalJustOpened && (activeWasOwned || !active || active === document.body) && (!accessOverlay.contains(active) || active.isConnected === false)) {'
)
replaceOnce(
  hostPath,
  'if (targetUsable && syncedFocus !== nextFocus && activeWasOwned) {',
  'if (targetUsable && syncedFocus !== nextFocus && (activeWasOwned || (focusMoved && (!active || active === document.body)))) {'
)
replaceOnce(
  hostPath,
  `  if (errEl) {
    errEl.hidden = false
    errEl.textContent = err?.message ?? String(err)
  }`,
  `  if (errEl) {
    errEl.hidden = false
    const msgEl = errEl.querySelector('.err-msg')
    const txt = 'Email To-Dos could not start. Reload the page to try again.'
    if (msgEl) msgEl.textContent = txt
    else errEl.textContent = txt
  }`
)
