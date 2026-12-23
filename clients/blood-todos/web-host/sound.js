let audioCtx = null

const getAudioContext = () => {
  if (typeof window === 'undefined') return null
  const Ctor = window.AudioContext || window.webkitAudioContext
  if (!Ctor) return null
  if (!audioCtx) audioCtx = new Ctor()
  if (audioCtx.state === 'suspended') {
    void audioCtx.resume().catch(() => {})
  }
  return audioCtx
}

const MASTER_GAIN = 0.4
const ATTACK_S = 0.004
const RELEASE_S = 0.014
const DECAYS_PER_NOTE = 5

const CUES = {
  select: [{ from: 740, to: 640, decay: 0.01, gain: 0.16 }],
  tab: [{ from: 587.33, decay: 0.014, gain: 0.18, overtone: 0.2 }],
  complete: [
    { from: 523.25, decay: 0.09, gain: 0.22, overtone: 0.2 },
    { at: 0.034, from: 659.25, decay: 0.11, gain: 0.21, overtone: 0.22 },
    { at: 0.076, from: 783.99, decay: 0.18, gain: 0.24, overtone: 0.24 },
  ],
  all_clear: [
    { from: 523.25, decay: 0.12, gain: 0.19, overtone: 0.18 },
    { at: 0.068, from: 783.99, decay: 0.14, gain: 0.19, overtone: 0.18 },
    { at: 0.142, from: 987.77, decay: 0.16, gain: 0.18, overtone: 0.16 },
    { at: 0.22, from: 1174.66, decay: 0.2, gain: 0.18, overtone: 0.14 },
    { at: 0.305, from: 1318.51, decay: 0.28, gain: 0.2, overtone: 0.12 },
  ],
  reopen: [
    { from: 783.99, decay: 0.06, gain: 0.2, overtone: 0.1 },
    { at: 0.062, from: 587.33, decay: 0.1, gain: 0.2, overtone: 0.1 },
  ],
  snooze: [
    { from: 659.25, decay: 0.09, gain: 0.18 },
    { at: 0.085, from: 493.88, decay: 0.16, gain: 0.19 },
  ],
  dismiss_warn: [{ from: 294, to: 247, decay: 0.04, gain: 0.26, overtone: 0.25 }],
  dismiss_commit: [
    { from: 261.63, decay: 0.045, gain: 0.25, overtone: 0.18 },
    { at: 0.055, from: 196, to: 185, decay: 0.075, gain: 0.27, overtone: 0.18 },
  ],
  open_email: [{ from: 440, to: 587.33, decay: 0.05, gain: 0.17 }],
  close_email: [{ from: 587.33, to: 440, decay: 0.04, gain: 0.15 }],
  synced: [
    { from: 880, decay: 0.045, gain: 0.12 },
    { at: 0.045, from: 1318.51, decay: 0.07, gain: 0.1 },
  ],
  error: [
    { from: 220, decay: 0.06, gain: 0.24, overtone: 0.3 },
    { at: 0.095, from: 207.65, to: 196, decay: 0.085, gain: 0.24, overtone: 0.3 },
  ],
}

const playPartial = (ctx, note, multiple, level) => {
  const start = ctx.currentTime + (note.at ?? 0)
  const length = note.decay * DECAYS_PER_NOTE + RELEASE_S
  const osc = ctx.createOscillator()
  const amp = ctx.createGain()
  osc.frequency.setValueAtTime(note.from * multiple, start)
  osc.frequency.linearRampToValueAtTime((note.to ?? note.from) * multiple, start + length)
  amp.gain.setValueAtTime(0, start)
  amp.gain.linearRampToValueAtTime(level, start + ATTACK_S)
  amp.gain.setTargetAtTime(0, start + ATTACK_S, note.decay)
  osc.connect(amp)
  amp.connect(ctx.destination)
  osc.start(start)
  osc.stop(start + length + RELEASE_S)
}

export const triggerHaptic = (kind) => {
  if (typeof navigator === 'undefined' || typeof navigator.vibrate !== 'function') return
  if (navigator.userActivation && !navigator.userActivation.hasBeenActive) return
  if (kind === 'alignment') navigator.vibrate(6)
  else if (kind === 'level_change') navigator.vibrate([10, 24, 14])
  else if (kind === 'generic') navigator.vibrate(8)
}

export const playWebCue = (cue) => {
  const notes = CUES[cue]
  if (!notes) return
  if (navigator.userActivation && !navigator.userActivation.hasBeenActive) return
  const ctx = getAudioContext()
  if (!ctx) return
  for (const note of notes) {
    const level = note.gain * MASTER_GAIN
    playPartial(ctx, note, 1, level)
    if (note.overtone) playPartial(ctx, note, 2, level * note.overtone)
  }
}

if (typeof window !== 'undefined') {
  const unlock = () => {
    getAudioContext()
    window.removeEventListener('pointerdown', unlock)
    window.removeEventListener('keydown', unlock)
  }
  window.addEventListener('pointerdown', unlock, { passive: true })
  window.addEventListener('keydown', unlock, { passive: true })
}
