const STROKE_BYTES = 64
const CLIP_BYTES = 32
const NO_CLIP = 0xffffffff
const KIND_BEZIER = 1
const KIND_ARC = 2
const CAP_ROUND = 1
const LAYER_OVERLAY = 4
const FEATHER_STEPS = 28

const half = (data, at) => {
  const bits = data.getUint16(at, true)
  const sign = bits & 0x8000 ? -1 : 1
  const exponent = (bits >> 10) & 0x1f
  const fraction = bits & 0x3ff
  if (exponent === 0) return sign * fraction * 2 ** -24
  if (exponent === 31) return 0
  return sign * (1 + fraction / 1024) * 2 ** (exponent - 15)
}

const toSrgb = (linear) => {
  const v = Math.min(1, Math.max(0, linear))
  return Math.round(255 * (v <= 0.0031308 ? v * 12.92 : 1.055 * v ** (1 / 2.4) - 0.055))
}

const readStroke = (data, at) => {
  const alpha = half(data, at + 46)
  const channel = (offset) => toSrgb(alpha > 0 ? half(data, at + offset) / alpha : 0)
  return {
    ctrl: [0, 4, 8, 12].map((offset) => data.getFloat32(at + offset, true)),
    end: [data.getFloat32(at + 16, true), data.getFloat32(at + 20, true)],
    width: data.getFloat32(at + 24, true) * 2,
    length: data.getFloat32(at + 28, true),
    from: Math.max(0, half(data, at + 32)),
    to: Math.min(1, half(data, at + 34)),
    feather: half(data, at + 36),
    rgb: `${channel(40)}, ${channel(42)}, ${channel(44)}`,
    alpha,
    clip: data.getUint32(at + 48, true),
    caps: data.getUint32(at + 56, true),
    kind: data.getUint32(at + 60, true),
  }
}

const traceArc = (ink, stroke, from, to) => {
  const [x, y, a0, a1] = stroke.ctrl
  const sweep = a1 - a0
  ink.arc(x, y, stroke.end[0], a0 + sweep * from, a0 + sweep * to, sweep < 0)
}

const curvePoint = (stroke, t) => {
  const [x0, y0, cx, cy] = stroke.ctrl
  const [x1, y1] = stroke.end
  if (stroke.kind !== KIND_BEZIER) return [x0 + (x1 - x0) * t, y0 + (y1 - y0) * t]
  const u = 1 - t
  return [u * u * x0 + 2 * u * t * cx + t * t * x1, u * u * y0 + 2 * u * t * cy + t * t * y1]
}

const tracePath = (ink, stroke, from, to) => {
  if (stroke.kind === KIND_ARC) {
    traceArc(ink, stroke, from, to)
    return
  }
  const steps = stroke.kind === KIND_BEZIER ? 16 : 1
  ink.moveTo(...curvePoint(stroke, from))
  for (let i = 1; i <= steps; i++) ink.lineTo(...curvePoint(stroke, from + ((to - from) * i) / steps))
}

const strokePart = (ink, stroke, from, to, alpha, cap) => {
  ink.beginPath()
  ink.lineCap = cap
  ink.strokeStyle = `rgba(${stroke.rgb}, ${alpha})`
  tracePath(ink, stroke, from, to)
  ink.stroke()
}

const applyClip = (ink, clips, clipCount, slot) => {
  if (slot === NO_CLIP) return true
  if (!clips || slot >= clipCount) return false
  const data = new DataView(clips.buffer, clips.byteOffset + slot * CLIP_BYTES, CLIP_BYTES)
  const [x, y, w, h] = [0, 4, 8, 12].map((offset) => data.getFloat32(offset, true))
  if (!(w > 0 && h > 0)) return false
  ink.beginPath()
  ink.rect(x, y, w, h)
  ink.clip()
  return true
}

const paintStroke = (ink, frame, stroke, scale) => {
  if (!(stroke.width > 0) || !(stroke.alpha > 0) || stroke.to <= stroke.from) return
  ink.save()
  if (applyClip(ink, frame.clips, frame.clipCount, stroke.clip)) {
    ink.lineWidth = stroke.width
    const cap = stroke.caps & CAP_ROUND ? 'round' : 'butt'
    const fade = stroke.length > 0 ? stroke.feather / scale / stroke.length : 0
    if (fade > 0.001) {
      const span = stroke.to - stroke.from
      const step = span / FEATHER_STEPS
      for (let i = 0; i < FEATHER_STEPS; i++) {
        const from = stroke.from + step * i
        const overlap = i + 1 < FEATHER_STEPS ? step * 0.06 : 0
        const level = Math.min(1, (step * (i + 0.5)) / fade)
        strokePart(ink, stroke, from, from + step + overlap, stroke.alpha * level, 'butt')
      }
    } else {
      strokePart(ink, stroke, stroke.from, stroke.to, stroke.alpha, cap)
    }
  }
  ink.restore()
}

export const paintStrokes = (baseInk, overlayInk, frame, scale) => {
  if (!frame.strokes || !frame.strokeCount) return
  const data = new DataView(frame.strokes.buffer, frame.strokes.byteOffset, frame.strokeCount * STROKE_BYTES)
  for (const ink of [baseInk, overlayInk]) ink?.setTransform(scale, 0, 0, scale, 0, 0)
  for (let i = 0; i < frame.strokeCount; i++) {
    const stroke = readStroke(data, i * STROKE_BYTES)
    const ink = stroke.caps & LAYER_OVERLAY ? overlayInk ?? baseInk : baseInk
    if (ink) paintStroke(ink, frame, stroke, scale)
  }
}
