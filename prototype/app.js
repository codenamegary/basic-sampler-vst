import { MicRecorder, SamplerEngine, initWebMidi } from "./audio.js"

const PAD_COLORS = [
  "#e59a3c",
  "#4c9be8",
  "#5ab57b",
  "#df6458",
  "#d8bf4c",
  "#9a7be0",
  "#47b3b0",
  "#d66fa0",
]

const NOTE_NAMES = ["C", "C#", "D", "D#", "E", "F", "F#", "G", "G#", "A", "A#", "B"]
const VISIBLE_SEMITONES = 49 // 4 full octaves inclusive

const COMPUTER_KEY_OFFSETS = {
  a: 0,
  w: 1,
  s: 2,
  e: 3,
  d: 4,
  f: 5,
  t: 6,
  g: 7,
  y: 8,
  h: 9,
  u: 10,
  j: 11,
  k: 12,
  o: 13,
  l: 14,
  p: 15,
}

const FADER_SPECS = {
  attack: {
    min: 0,
    max: 2000,
    get: (pad) => pad.adsr.attack,
    set: (pad, v) => {
      pad.adsr.attack = Math.round(v)
    },
    format: (v) => (v >= 1000 ? `${(v / 1000).toFixed(2)}s` : `${Math.round(v)}ms`),
  },
  decay: {
    min: 5,
    max: 3000,
    get: (pad) => pad.adsr.decay,
    set: (pad, v) => {
      pad.adsr.decay = Math.round(v)
    },
    format: (v) => (v >= 1000 ? `${(v / 1000).toFixed(2)}s` : `${Math.round(v)}ms`),
  },
  sustain: {
    min: 0,
    max: 1,
    get: (pad) => pad.adsr.sustain,
    set: (pad, v) => {
      pad.adsr.sustain = Number(v.toFixed(2))
    },
    format: (v) => `${Math.round(v * 100)}%`,
  },
  release: {
    min: 5,
    max: 4000,
    get: (pad) => pad.adsr.release,
    set: (pad, v) => {
      pad.adsr.release = Math.round(v)
    },
    format: (v) => (v >= 1000 ? `${(v / 1000).toFixed(2)}s` : `${Math.round(v)}ms`),
  },
  gain: {
    min: 0,
    max: 1.5,
    get: (pad) => pad.gain,
    set: (pad, v) => {
      pad.gain = Number(v.toFixed(2))
    },
    format: (v) => `${Math.round(v * 100)}%`,
  },
}

function noteToName(midi) {
  const octave = Math.floor(midi / 12) - 1
  return `${NOTE_NAMES[((midi % 12) + 12) % 12]}${octave}`
}

function isBlackKey(midi) {
  const n = ((midi % 12) + 12) % 12
  return n === 1 || n === 3 || n === 6 || n === 8 || n === 10
}

function createEmptyPad(index) {
  return {
    id: index,
    name: `Pad ${index + 1}`,
    color: PAD_COLORS[index % PAD_COLORS.length],
    buffer: null,
    lowNote: 36,
    highNote: 72,
    rootNote: 48,
    pitchTrack: true,
    oneShot: false,
    muted: false,
    gain: 0.85,
    pan: 0,
    trimStart: 0,
    trimEnd: 1,
    adsr: {
      attack: 5,
      decay: 180,
      sustain: 0.75,
      release: 220,
    },
  }
}

const state = {
  pads: Array.from({ length: 8 }, (_, i) => createEmptyPad(i)),
  selectedPadId: 0,
  viewBaseNote: 36, // C2
  activeNotes: new Set(),
  pressedComputerKeys: new Map(),
  midiActivityTimer: null,
  ctrlArmed: false,
  recordingHold: null,
  keyGeometry: new Map(), // midiNote -> { leftPct, widthPct }
}

const dom = {
  chassis: document.getElementById("chassis"),
  padGrid: document.getElementById("padGrid"),
  fileInput: document.getElementById("fileInput"),
  midiLed: document.getElementById("midiLed"),
  midiLabel: document.getElementById("midiLabel"),
  masterGain: document.getElementById("masterGain"),
  panicBtn: document.getElementById("panicBtn"),
  loadStarterBtn: document.getElementById("loadStarterBtn"),
  clearAllBtn: document.getElementById("clearAllBtn"),
  inspectorSwatch: document.getElementById("inspectorSwatch"),
  sampleNameInput: document.getElementById("sampleNameInput"),
  recordBtn: document.getElementById("recordBtn"),
  recordBtnLabel: document.getElementById("recordBtnLabel"),
  loadFileBtn: document.getElementById("loadFileBtn"),
  auditionBtn: document.getElementById("auditionBtn"),
  clearPadBtn: document.getElementById("clearPadBtn"),
  waveformBay: document.getElementById("waveformBay"),
  waveformCanvas: document.getElementById("waveformCanvas"),
  waveformEmpty: document.getElementById("waveformEmpty"),
  recMeterWrap: document.getElementById("recMeterWrap"),
  recMeterBar: document.getElementById("recMeterBar"),
  recTimer: document.getElementById("recTimer"),
  adsrCanvas: document.getElementById("adsrCanvas"),
  attackFader: document.getElementById("attackFader"),
  decayFader: document.getElementById("decayFader"),
  sustainFader: document.getElementById("sustainFader"),
  releaseFader: document.getElementById("releaseFader"),
  levelFader: document.getElementById("levelFader"),
  attackVal: document.getElementById("attackVal"),
  decayVal: document.getElementById("decayVal"),
  sustainVal: document.getElementById("sustainVal"),
  releaseVal: document.getElementById("releaseVal"),
  padGainVal: document.getElementById("padGainVal"),
  lowNoteSelect: document.getElementById("lowNoteSelect"),
  rootNoteSelect: document.getElementById("rootNoteSelect"),
  highNoteSelect: document.getElementById("highNoteSelect"),
  pitchTrackToggle: document.getElementById("pitchTrackToggle"),
  oneShotToggle: document.getElementById("oneShotToggle"),
  muteToggle: document.getElementById("muteToggle"),
  padPanSlider: document.getElementById("padPanSlider"),
  padPanVal: document.getElementById("padPanVal"),
  zoneLanes: document.getElementById("zoneLanes"),
  piano: document.getElementById("piano"),
  octDownBtn: document.getElementById("octDownBtn"),
  octUpBtn: document.getElementById("octUpBtn"),
}

const engine = new SamplerEngine()

const recorder = new MicRecorder(
  engine,
  (level) => {
    dom.recMeterBar.style.width = `${Math.round(level * 100)}%`
  },
  (seconds) => {
    dom.recTimer.textContent = `${seconds.toFixed(1)}s`
  },
)

function selectedPad() {
  return state.pads[state.selectedPadId]
}

function matchingPadsForNote(midiNote) {
  return state.pads.filter(
    (p) => p.buffer && !p.muted && midiNote >= p.lowNote && midiNote <= p.highNote,
  )
}

function triggerNote(midiNote, velocity = 0.85, flashMidi = false) {
  state.activeNotes.add(midiNote)
  const layers = matchingPadsForNote(midiNote)
  for (const pad of layers) {
    engine.triggerPad(pad, midiNote, velocity)
    flashPadTrigger(pad.id)
  }
  updateKeyHighlights()
  if (flashMidi) pulseMidiLed()
}

function releaseNote(midiNote) {
  state.activeNotes.delete(midiNote)
  engine.releaseNote(midiNote)
  updateKeyHighlights()
}

function flashPadTrigger(padId) {
  const el = dom.padGrid.querySelector(`[data-pad-id="${padId}"]`)
  if (!el) return
  el.classList.add("triggered")
  clearTimeout(el._flashTimer)
  el._flashTimer = setTimeout(() => el.classList.remove("triggered"), 140)
}

function pulseMidiLed() {
  dom.midiLed.classList.add("activity")
  clearTimeout(state.midiActivityTimer)
  state.midiActivityTimer = setTimeout(() => dom.midiLed.classList.remove("activity"), 90)
}

function setCtrlArmed(armed) {
  if (state.ctrlArmed === armed) return
  state.ctrlArmed = armed
  dom.chassis.classList.toggle("ctrl-armed", armed)
}

function populateNoteSelects() {
  const selects = [dom.lowNoteSelect, dom.rootNoteSelect, dom.highNoteSelect]
  for (const select of selects) {
    select.innerHTML = ""
    for (let n = 0; n <= 127; n++) {
      const opt = document.createElement("option")
      opt.value = String(n)
      opt.textContent = noteToName(n)
      select.appendChild(opt)
    }
  }
}

function loadStarterKit() {
  const { keysBuf, bassBuf, shimmerBuf, kickBuf } = engine.createStarterBuffers()

  state.pads.forEach((p, idx) => {
    Object.assign(p, createEmptyPad(idx))
  })

  Object.assign(state.pads[0], {
    name: "Warm Keys",
    buffer: keysBuf,
    lowNote: 48,
    highNote: 84,
    rootNote: 60,
    pitchTrack: true,
    oneShot: false,
    gain: 0.85,
    adsr: { attack: 4, decay: 320, sustain: 0.65, release: 280 },
  })

  Object.assign(state.pads[1], {
    name: "Analog Sub",
    buffer: bassBuf,
    lowNote: 36,
    highNote: 59,
    rootNote: 48,
    pitchTrack: true,
    oneShot: false,
    gain: 0.9,
    adsr: { attack: 8, decay: 200, sustain: 0.85, release: 160 },
  })

  Object.assign(state.pads[2], {
    name: "Air Shimmer",
    buffer: shimmerBuf,
    lowNote: 60,
    highNote: 84,
    rootNote: 60,
    pitchTrack: true,
    oneShot: false,
    gain: 0.55,
    adsr: { attack: 160, decay: 500, sustain: 0.75, release: 650 },
  })

  Object.assign(state.pads[3], {
    name: "Kick Hit",
    buffer: kickBuf,
    lowNote: 36,
    highNote: 36,
    rootNote: 36,
    pitchTrack: false,
    oneShot: true,
    gain: 0.95,
    adsr: { attack: 2, decay: 180, sustain: 0.6, release: 120 },
  })

  state.selectedPadId = 0
  renderAll()
}

async function loadAudioFileIntoPad(padId, file) {
  try {
    const buffer = await engine.decodeFile(file)
    const pad = state.pads[padId]
    pad.buffer = buffer
    pad.name = file.name.replace(/\.[^.]+$/, "")
    pad.trimStart = 0
    pad.trimEnd = 1
    state.selectedPadId = padId
    renderAll()
  } catch {
    dom.waveformEmpty.textContent = `Could not decode "${file.name}"`
    dom.waveformEmpty.hidden = false
  }
}

async function finishHoldRecording() {
  const result = await recorder.stop()
  dom.recMeterWrap.hidden = true
  dom.recordBtn.classList.remove("recording")
  dom.recordBtnLabel.textContent = "Record"
  if (result && result.buffer) {
    const pad = state.pads[result.padId]
    pad.buffer = result.buffer
    if (pad.name === `Pad ${pad.id + 1}`) {
      pad.name = `Mic ${pad.id + 1}`
    }
    pad.trimStart = 0
    pad.trimEnd = 1
    state.selectedPadId = result.padId
  }
  renderAll()
}

function beginHoldRecording(padId) {
  if (state.recordingHold || recorder.isRecording) return

  const hold = { padId, released: false, started: false }
  state.recordingHold = hold
  state.selectedPadId = padId
  renderAll()

  const onRelease = () => {
    window.removeEventListener("pointerup", onRelease)
    window.removeEventListener("pointercancel", onRelease)
    hold.released = true
    if (state.recordingHold === hold) {
      state.recordingHold = null
    }
    if (hold.started && recorder.isRecording) {
      finishHoldRecording()
    }
  }

  window.addEventListener("pointerup", onRelease)
  window.addEventListener("pointercancel", onRelease)

  recorder
    .start(padId)
    .then(() => {
      hold.started = true
      if (hold.released) {
        finishHoldRecording()
        return
      }
      dom.recMeterWrap.hidden = false
      dom.recordBtn.classList.add("recording")
      dom.recordBtnLabel.textContent = "Recording"
      renderPads()
    })
    .catch(() => {
      window.removeEventListener("pointerup", onRelease)
      window.removeEventListener("pointercancel", onRelease)
      if (state.recordingHold === hold) {
        state.recordingHold = null
      }
      dom.waveformEmpty.textContent = "Microphone unavailable"
      dom.waveformEmpty.hidden = false
    })
}

// ============================================================================
// Rendering
// ============================================================================

function renderAll() {
  renderPads()
  renderInspector()
  renderPiano()
  renderZoneLanes()
  updateKeyHighlights()
}

function renderPads() {
  dom.padGrid.innerHTML = ""
  for (const pad of state.pads) {
    const el = document.createElement("div")
    el.className = "pad"
    el.dataset.padId = String(pad.id)
    el.style.setProperty("--pad-color", pad.color)
    if (pad.id === state.selectedPadId) el.classList.add("selected")
    if (!pad.buffer) el.classList.add("empty")
    if (pad.muted) el.classList.add("muted")
    if (
      state.recordingHold?.padId === pad.id ||
      (recorder.isRecording && recorder.activePadId === pad.id)
    ) {
      el.classList.add("recording")
    }

    const nameEl = document.createElement("span")
    nameEl.className = "pad-name"
    nameEl.textContent = pad.name
    el.appendChild(nameEl)

    el.addEventListener("pointerdown", (ev) => {
      if (ev.ctrlKey) {
        ev.preventDefault()
        beginHoldRecording(pad.id)
        return
      }
      state.selectedPadId = pad.id
      renderPads()
      renderInspector()
      renderZoneLanes()
      if (pad.buffer && !pad.muted) {
        engine.triggerPad(pad, pad.rootNote, 0.9)
        flashPadTrigger(pad.id)
      }
    })

    el.addEventListener("pointerup", (ev) => {
      if (ev.ctrlKey) return
      if (pad.buffer && !pad.oneShot) {
        engine.releaseNote(pad.rootNote)
      }
    })

    el.addEventListener("dragover", (ev) => {
      ev.preventDefault()
      el.classList.add("drag-over")
    })
    el.addEventListener("dragleave", () => el.classList.remove("drag-over"))
    el.addEventListener("drop", (ev) => {
      ev.preventDefault()
      el.classList.remove("drag-over")
      const file = ev.dataTransfer?.files?.[0]
      if (file) loadAudioFileIntoPad(pad.id, file)
    })

    dom.padGrid.appendChild(el)
  }
}

function renderFader(faderEl, valEl, paramName, pad) {
  const spec = FADER_SPECS[paramName]
  const value = spec.get(pad)
  const norm = Math.max(0, Math.min(1, (value - spec.min) / (spec.max - spec.min)))
  const pct = `${norm * 100}%`

  faderEl.querySelector(".vfader-fill").style.height = pct
  faderEl.querySelector(".vfader-thumb").style.bottom = pct
  faderEl.setAttribute("aria-valuemin", String(spec.min))
  faderEl.setAttribute("aria-valuemax", String(spec.max))
  faderEl.setAttribute("aria-valuenow", String(value))
  valEl.textContent = spec.format(value)
}

function renderInspector() {
  const pad = selectedPad()
  document.documentElement.style.setProperty("--accent", pad.color)
  dom.inspectorSwatch.style.background = pad.color
  dom.sampleNameInput.value = pad.name

  renderFader(dom.attackFader, dom.attackVal, "attack", pad)
  renderFader(dom.decayFader, dom.decayVal, "decay", pad)
  renderFader(dom.sustainFader, dom.sustainVal, "sustain", pad)
  renderFader(dom.releaseFader, dom.releaseVal, "release", pad)
  renderFader(dom.levelFader, dom.padGainVal, "gain", pad)

  dom.lowNoteSelect.value = String(pad.lowNote)
  dom.rootNoteSelect.value = String(pad.rootNote)
  dom.highNoteSelect.value = String(pad.highNote)

  dom.pitchTrackToggle.checked = pad.pitchTrack
  dom.oneShotToggle.checked = pad.oneShot
  dom.muteToggle.checked = pad.muted

  dom.padPanSlider.value = String(pad.pan)
  dom.padPanVal.textContent = formatPan(pad.pan)

  dom.waveformEmpty.textContent = "Drop audio or press Record"
  dom.waveformEmpty.hidden = Boolean(pad.buffer) || recorder.isRecording
  dom.auditionBtn.disabled = !pad.buffer
  dom.clearPadBtn.disabled = !pad.buffer

  drawWaveform()
  drawAdsr()
}

function formatPan(pan) {
  if (Math.abs(pan) < 0.03) return "C"
  const pct = Math.round(Math.abs(pan) * 100)
  return pan < 0 ? `L${pct}` : `R${pct}`
}

function drawWaveform() {
  const canvas = dom.waveformCanvas
  const ctx = canvas.getContext("2d")
  const w = canvas.width
  const h = canvas.height
  ctx.clearRect(0, 0, w, h)

  const pad = selectedPad()
  ctx.strokeStyle = "#262a31"
  ctx.lineWidth = 1
  ctx.beginPath()
  ctx.moveTo(0, h / 2)
  ctx.lineTo(w, h / 2)
  ctx.stroke()

  if (!pad.buffer) return

  const data = pad.buffer.getChannelData(0)
  const step = Math.max(1, Math.floor(data.length / w))
  const mid = h / 2
  const amp = h * 0.42

  ctx.fillStyle = pad.color
  ctx.globalAlpha = 0.85
  for (let x = 0; x < w; x++) {
    const start = x * step
    let min = 1
    let max = -1
    for (let j = 0; j < step && start + j < data.length; j++) {
      const v = data[start + j]
      if (v < min) min = v
      if (v > max) max = v
    }
    const yTop = mid - max * amp
    const yBot = mid - min * amp
    ctx.fillRect(x, yTop, 1, Math.max(1, yBot - yTop))
  }
  ctx.globalAlpha = 1

  const xStart = pad.trimStart * w
  const xEnd = pad.trimEnd * w
  ctx.fillStyle = "rgba(18, 20, 24, 0.68)"
  ctx.fillRect(0, 0, xStart, h)
  ctx.fillRect(xEnd, 0, w - xEnd, h)

  ctx.strokeStyle = "#eef0f4"
  ctx.lineWidth = 2
  ctx.beginPath()
  ctx.moveTo(xStart, 0)
  ctx.lineTo(xStart, h)
  ctx.moveTo(xEnd, 0)
  ctx.lineTo(xEnd, h)
  ctx.stroke()

  ctx.fillStyle = "#eef0f4"
  ctx.fillRect(xStart, 0, 7, 11)
  ctx.fillRect(xEnd - 7, 0, 7, 11)
}

function getAdsrPoints(w, h, pad) {
  const padX = 10
  const padY = 8
  const innerW = w - padX * 2
  const innerH = h - padY * 2

  const aNorm = pad.adsr.attack / 2000
  const dNorm = pad.adsr.decay / 3000
  const rNorm = pad.adsr.release / 4000

  const ax = padX + aNorm * innerW * 0.3
  const dx = ax + dNorm * innerW * 0.3
  const sx = dx + innerW * 0.16
  const rx = sx + rNorm * innerW * 0.24

  const baseY = h - padY
  const peakY = padY
  const susY = baseY - pad.adsr.sustain * innerH

  return {
    start: { x: padX, y: baseY },
    attack: { x: ax, y: peakY },
    decay: { x: dx, y: susY },
    sustainEnd: { x: sx, y: susY },
    release: { x: rx, y: baseY },
  }
}

function drawAdsr() {
  const canvas = dom.adsrCanvas
  const ctx = canvas.getContext("2d")
  const w = canvas.width
  const h = canvas.height
  ctx.clearRect(0, 0, w, h)

  const pad = selectedPad()
  const pts = getAdsrPoints(w, h, pad)

  ctx.beginPath()
  ctx.moveTo(pts.start.x, pts.start.y)
  ctx.lineTo(pts.attack.x, pts.attack.y)
  ctx.lineTo(pts.decay.x, pts.decay.y)
  ctx.lineTo(pts.sustainEnd.x, pts.sustainEnd.y)
  ctx.lineTo(pts.release.x, pts.release.y)
  ctx.closePath()
  ctx.fillStyle = pad.color
  ctx.globalAlpha = 0.22
  ctx.fill()
  ctx.globalAlpha = 1

  ctx.beginPath()
  ctx.moveTo(pts.start.x, pts.start.y)
  ctx.lineTo(pts.attack.x, pts.attack.y)
  ctx.lineTo(pts.decay.x, pts.decay.y)
  ctx.lineTo(pts.sustainEnd.x, pts.sustainEnd.y)
  ctx.lineTo(pts.release.x, pts.release.y)
  ctx.strokeStyle = pad.color
  ctx.lineWidth = 2
  ctx.stroke()

  for (const pt of [pts.attack, pts.decay, pts.release]) {
    ctx.beginPath()
    ctx.arc(pt.x, pt.y, 4, 0, Math.PI * 2)
    ctx.fillStyle = "#eef0f4"
    ctx.fill()
    ctx.strokeStyle = "#181a1e"
    ctx.lineWidth = 1.5
    ctx.stroke()
  }
}

function renderPiano() {
  dom.piano.innerHTML = ""
  state.keyGeometry.clear()

  const startNote = state.viewBaseNote
  const endNote = startNote + VISIBLE_SEMITONES - 1

  const whites = []
  for (let n = startNote; n <= endNote; n++) {
    if (!isBlackKey(n)) whites.push(n)
  }
  const whiteWidthPct = 100 / whites.length

  const whitesContainer = document.createElement("div")
  whitesContainer.className = "piano-whites"
  dom.piano.appendChild(whitesContainer)

  let whiteIndex = 0
  for (let n = startNote; n <= endNote; n++) {
    if (!isBlackKey(n)) {
      const leftPct = whiteIndex * whiteWidthPct
      state.keyGeometry.set(n, { leftPct, widthPct: whiteWidthPct })

      const key = document.createElement("div")
      key.className = "key-white"
      key.dataset.midi = String(n)
      if (n % 12 === 0) {
        const lbl = document.createElement("span")
        lbl.className = "key-label"
        lbl.textContent = noteToName(n)
        key.appendChild(lbl)
      }
      const dots = document.createElement("div")
      dots.className = "key-dots"
      key.appendChild(dots)

      attachPianoKeyEvents(key, n)
      whitesContainer.appendChild(key)
      whiteIndex++
    } else {
      const widthPct = whiteWidthPct * 0.64
      const leftPct = whiteIndex * whiteWidthPct - widthPct / 2
      state.keyGeometry.set(n, { leftPct, widthPct })

      const key = document.createElement("div")
      key.className = "key-black"
      key.dataset.midi = String(n)
      key.style.left = `${leftPct}%`
      key.style.width = `${widthPct}%`

      const dots = document.createElement("div")
      dots.className = "key-dots"
      key.appendChild(dots)

      attachPianoKeyEvents(key, n)
      dom.piano.appendChild(key)
    }
  }

  renderKeyLayerDots()
}

function attachPianoKeyEvents(keyEl, midiNote) {
  keyEl.addEventListener("pointerdown", (ev) => {
    ev.preventDefault()
    if (ev.shiftKey) {
      const pad = selectedPad()
      pad.rootNote = midiNote
      if (midiNote < pad.lowNote) pad.lowNote = midiNote
      if (midiNote > pad.highNote) pad.highNote = midiNote
      renderAll()
      return
    }
    keyEl.setPointerCapture(ev.pointerId)
    triggerNote(midiNote, 0.85)
  })
  const stop = () => {
    if (state.activeNotes.has(midiNote)) releaseNote(midiNote)
  }
  keyEl.addEventListener("pointerup", stop)
  keyEl.addEventListener("pointercancel", stop)
}

function renderKeyLayerDots() {
  for (const keyEl of dom.piano.querySelectorAll("[data-midi]")) {
    const midi = Number(keyEl.dataset.midi)
    const dots = keyEl.querySelector(".key-dots")
    dots.innerHTML = ""
    const layers = matchingPadsForNote(midi)
    for (const pad of layers) {
      const dot = document.createElement("span")
      dot.className = "key-dot"
      dot.style.background = pad.color
      dots.appendChild(dot)
    }
  }
}

function updateKeyHighlights() {
  for (const keyEl of dom.piano.querySelectorAll("[data-midi]")) {
    const midi = Number(keyEl.dataset.midi)
    keyEl.classList.toggle("active", state.activeNotes.has(midi))
  }
}

function renderZoneLanes() {
  dom.zoneLanes.innerHTML = ""
  const loadedPads = state.pads.filter((p) => p.buffer)

  if (loadedPads.length === 0) {
    const empty = document.createElement("div")
    empty.className = "zone-lanes-empty"
    empty.textContent = "Load or record a sample to map key regions"
    dom.zoneLanes.appendChild(empty)
    renderKeyLayerDots()
    return
  }

  const startNote = state.viewBaseNote
  const endNote = startNote + VISIBLE_SEMITONES - 1

  for (const pad of loadedPads) {
    const lane = document.createElement("div")
    lane.className = "zone-lane"

    const clampedLow = Math.max(startNote, Math.min(endNote, pad.lowNote))
    const clampedHigh = Math.max(startNote, Math.min(endNote, pad.highNote))
    const visible = pad.highNote >= startNote && pad.lowNote <= endNote

    if (visible) {
      const lowGeom = state.keyGeometry.get(clampedLow)
      const highGeom = state.keyGeometry.get(clampedHigh)
      if (lowGeom && highGeom) {
        const leftPct = lowGeom.leftPct
        const rightPct = highGeom.leftPct + highGeom.widthPct
        const widthPct = Math.max(1.5, rightPct - leftPct)

        const bar = document.createElement("div")
        bar.className = "zone-bar"
        bar.style.setProperty("--pad-color", pad.color)
        bar.style.left = `${leftPct}%`
        bar.style.width = `${widthPct}%`
        if (pad.id === state.selectedPadId) bar.classList.add("selected")
        if (pad.muted) bar.classList.add("muted")

        const label = document.createElement("span")
        label.textContent = pad.name
        bar.appendChild(label)

        const leftHandle = document.createElement("div")
        leftHandle.className = "zone-handle left"
        const rightHandle = document.createElement("div")
        rightHandle.className = "zone-handle right"
        bar.appendChild(leftHandle)
        bar.appendChild(rightHandle)

        if (pad.rootNote >= clampedLow && pad.rootNote <= clampedHigh) {
          const rootGeom = state.keyGeometry.get(pad.rootNote)
          if (rootGeom) {
            const rootCenter = rootGeom.leftPct + rootGeom.widthPct / 2
            const relPct = ((rootCenter - leftPct) / widthPct) * 100
            const pin = document.createElement("span")
            pin.className = "zone-root-pin"
            pin.style.left = `${Math.max(4, Math.min(96, relPct))}%`
            pin.title = `Root: ${noteToName(pad.rootNote)}`
            bar.appendChild(pin)
          }
        }

        attachZoneDragEvents(lane, bar, leftHandle, rightHandle, pad)
        lane.appendChild(bar)
      }
    }

    dom.zoneLanes.appendChild(lane)
  }

  renderKeyLayerDots()
}

function clientXToMidiNote(laneRect, clientX) {
  const pct = Math.max(0, Math.min(99.99, ((clientX - laneRect.left) / laneRect.width) * 100))
  let closestNote = state.viewBaseNote
  let bestDist = Infinity
  for (const [midi, geom] of state.keyGeometry.entries()) {
    const center = geom.leftPct + geom.widthPct / 2
    const dist = Math.abs(pct - center)
    if (dist < bestDist) {
      bestDist = dist
      closestNote = midi
    }
  }
  return closestNote
}

function attachZoneDragEvents(lane, bar, leftHandle, rightHandle, pad) {
  const startDrag = (mode, ev) => {
    ev.preventDefault()
    ev.stopPropagation()
    state.selectedPadId = pad.id
    renderPads()
    renderInspector()

    const laneRect = lane.getBoundingClientRect()
    const startNote = clientXToMidiNote(laneRect, ev.clientX)
    const origLow = pad.lowNote
    const origHigh = pad.highNote
    const origRoot = pad.rootNote

    const onMove = (moveEv) => {
      const curNote = clientXToMidiNote(laneRect, moveEv.clientX)
      if (mode === "left") {
        pad.lowNote = Math.max(0, Math.min(pad.highNote, curNote))
      } else if (mode === "right") {
        pad.highNote = Math.min(127, Math.max(pad.lowNote, curNote))
      } else if (mode === "move") {
        const delta = curNote - startNote
        const span = origHigh - origLow
        const nextLow = Math.max(0, Math.min(127 - span, origLow + delta))
        const actualDelta = nextLow - origLow
        pad.lowNote = nextLow
        pad.highNote = origHigh + actualDelta
        pad.rootNote = Math.max(0, Math.min(127, origRoot + actualDelta))
      }
      renderPads()
      renderInspector()
      renderZoneLanes()
    }

    const onUp = () => {
      window.removeEventListener("pointermove", onMove)
      window.removeEventListener("pointerup", onUp)
    }

    window.addEventListener("pointermove", onMove)
    window.addEventListener("pointerup", onUp)
  }

  leftHandle.addEventListener("pointerdown", (ev) => startDrag("left", ev))
  rightHandle.addEventListener("pointerdown", (ev) => startDrag("right", ev))
  bar.addEventListener("pointerdown", (ev) => {
    if (ev.target === leftHandle || ev.target === rightHandle) return
    startDrag("move", ev)
  })
}

// ============================================================================
// Thick Vertical Faders, Waveform Trim & ADSR Canvas Dragging
// ============================================================================

function setupVerticalFaders() {
  const faders = [
    dom.attackFader,
    dom.decayFader,
    dom.sustainFader,
    dom.releaseFader,
    dom.levelFader,
  ]

  for (const faderEl of faders) {
    const paramName = faderEl.dataset.param
    const spec = FADER_SPECS[paramName]
    const track = faderEl.querySelector(".vfader-track")

    const applyFromClientY = (clientY) => {
      const rect = track.getBoundingClientRect()
      const norm = Math.max(0, Math.min(1, 1 - (clientY - rect.top) / rect.height))
      const val = spec.min + norm * (spec.max - spec.min)
      spec.set(selectedPad(), val)
      renderInspector()
    }

    faderEl.addEventListener("pointerdown", (ev) => {
      ev.preventDefault()
      faderEl.focus()
      applyFromClientY(ev.clientY)

      const onMove = (moveEv) => applyFromClientY(moveEv.clientY)
      const onUp = () => {
        window.removeEventListener("pointermove", onMove)
        window.removeEventListener("pointerup", onUp)
      }
      window.addEventListener("pointermove", onMove)
      window.addEventListener("pointerup", onUp)
    })

    faderEl.addEventListener(
      "wheel",
      (ev) => {
        ev.preventDefault()
        const pad = selectedPad()
        const step = (spec.max - spec.min) * 0.03
        const delta = ev.deltaY < 0 ? step : -step
        const next = Math.max(spec.min, Math.min(spec.max, spec.get(pad) + delta))
        spec.set(pad, next)
        renderInspector()
      },
      { passive: false },
    )

    faderEl.addEventListener("keydown", (ev) => {
      const pad = selectedPad()
      const step = (spec.max - spec.min) * (ev.shiftKey ? 0.1 : 0.02)
      if (ev.key === "ArrowUp" || ev.key === "ArrowRight") {
        ev.preventDefault()
        spec.set(pad, Math.min(spec.max, spec.get(pad) + step))
        renderInspector()
      } else if (ev.key === "ArrowDown" || ev.key === "ArrowLeft") {
        ev.preventDefault()
        spec.set(pad, Math.max(spec.min, spec.get(pad) - step))
        renderInspector()
      }
    })
  }
}

function setupWaveformTrimDrag() {
  dom.waveformCanvas.addEventListener("pointerdown", (ev) => {
    const pad = selectedPad()
    if (!pad.buffer) return
    const rect = dom.waveformCanvas.getBoundingClientRect()
    const normX = (ev.clientX - rect.left) / rect.width
    const handle = Math.abs(normX - pad.trimStart) < Math.abs(normX - pad.trimEnd) ? "start" : "end"

    const onMove = (moveEv) => {
      const nx = Math.max(0, Math.min(1, (moveEv.clientX - rect.left) / rect.width))
      if (handle === "start") {
        pad.trimStart = Math.min(pad.trimEnd - 0.02, nx)
      } else {
        pad.trimEnd = Math.max(pad.trimStart + 0.02, nx)
      }
      drawWaveform()
    }
    const onUp = () => {
      window.removeEventListener("pointermove", onMove)
      window.removeEventListener("pointerup", onUp)
    }
    window.addEventListener("pointermove", onMove)
    window.addEventListener("pointerup", onUp)
  })

  dom.waveformBay.addEventListener("dragover", (ev) => {
    ev.preventDefault()
    dom.waveformBay.classList.add("drag-over")
  })
  dom.waveformBay.addEventListener("dragleave", () => dom.waveformBay.classList.remove("drag-over"))
  dom.waveformBay.addEventListener("drop", (ev) => {
    ev.preventDefault()
    dom.waveformBay.classList.remove("drag-over")
    const file = ev.dataTransfer?.files?.[0]
    if (file) loadAudioFileIntoPad(state.selectedPadId, file)
  })
}

function setupAdsrCanvasDrag() {
  dom.adsrCanvas.addEventListener("pointerdown", (ev) => {
    const pad = selectedPad()
    const rect = dom.adsrCanvas.getBoundingClientRect()
    const x = ((ev.clientX - rect.left) / rect.width) * dom.adsrCanvas.width
    const y = ((ev.clientY - rect.top) / rect.height) * dom.adsrCanvas.height
    const pts = getAdsrPoints(dom.adsrCanvas.width, dom.adsrCanvas.height, pad)

    const dist = (p) => Math.hypot(p.x - x, p.y - y)
    const candidates = [
      { id: "attack", d: dist(pts.attack) },
      { id: "decay", d: dist(pts.decay) },
      { id: "release", d: dist(pts.release) },
    ]
    candidates.sort((a, b) => a.d - b.d)
    const target = candidates[0].id

    const onMove = (moveEv) => {
      const mx = ((moveEv.clientX - rect.left) / rect.width) * dom.adsrCanvas.width
      const my = ((moveEv.clientY - rect.top) / rect.height) * dom.adsrCanvas.height
      const padX = 10
      const padY = 8
      const innerW = dom.adsrCanvas.width - padX * 2
      const innerH = dom.adsrCanvas.height - padY * 2

      if (target === "attack") {
        const norm = Math.max(0, Math.min(1, (mx - padX) / (innerW * 0.3)))
        pad.adsr.attack = Math.round(norm * 2000)
      } else if (target === "decay") {
        const curPts = getAdsrPoints(dom.adsrCanvas.width, dom.adsrCanvas.height, pad)
        const dNorm = Math.max(0, Math.min(1, (mx - curPts.attack.x) / (innerW * 0.3)))
        const sNorm = Math.max(0, Math.min(1, 1 - (my - padY) / innerH))
        pad.adsr.decay = Math.max(5, Math.round(dNorm * 3000))
        pad.adsr.sustain = Number(sNorm.toFixed(2))
      } else if (target === "release") {
        const curPts = getAdsrPoints(dom.adsrCanvas.width, dom.adsrCanvas.height, pad)
        const rNorm = Math.max(0, Math.min(1, (mx - curPts.sustainEnd.x) / (innerW * 0.24)))
        pad.adsr.release = Math.max(5, Math.round(rNorm * 4000))
      }
      renderInspector()
    }

    const onUp = () => {
      window.removeEventListener("pointermove", onMove)
      window.removeEventListener("pointerup", onUp)
    }
    window.addEventListener("pointermove", onMove)
    window.addEventListener("pointerup", onUp)
  })
}

// ============================================================================
// Control Bindings & Keyboard Input
// ============================================================================

function bindControls() {
  dom.masterGain.addEventListener("input", () => {
    engine.setMasterGain(Number(dom.masterGain.value))
  })

  dom.panicBtn.addEventListener("click", () => {
    engine.allNotesOff()
    state.activeNotes.clear()
    updateKeyHighlights()
  })

  dom.loadStarterBtn.addEventListener("click", () => loadStarterKit())

  dom.clearAllBtn.addEventListener("click", () => {
    engine.allNotesOff()
    state.pads.forEach((p, idx) => Object.assign(p, createEmptyPad(idx)))
    renderAll()
  })

  dom.sampleNameInput.addEventListener("input", () => {
    selectedPad().name = dom.sampleNameInput.value || `Pad ${state.selectedPadId + 1}`
    renderPads()
    renderZoneLanes()
  })

  dom.recordBtn.addEventListener("pointerdown", (ev) => {
    ev.preventDefault()
    beginHoldRecording(state.selectedPadId)
  })

  dom.loadFileBtn.addEventListener("click", () => {
    dom.fileInput.value = ""
    dom.fileInput.click()
  })

  dom.fileInput.addEventListener("change", () => {
    const file = dom.fileInput.files?.[0]
    if (file) loadAudioFileIntoPad(state.selectedPadId, file)
  })

  dom.auditionBtn.addEventListener("pointerdown", () => {
    const pad = selectedPad()
    if (pad.buffer) {
      engine.triggerPad(pad, pad.rootNote, 0.9)
      flashPadTrigger(pad.id)
    }
  })
  dom.auditionBtn.addEventListener("pointerup", () => {
    const pad = selectedPad()
    if (pad.buffer && !pad.oneShot) engine.releaseNote(pad.rootNote)
  })

  dom.clearPadBtn.addEventListener("click", () => {
    const id = state.selectedPadId
    Object.assign(state.pads[id], createEmptyPad(id))
    renderAll()
  })

  // Key mapping selects
  dom.lowNoteSelect.addEventListener("change", () => {
    const pad = selectedPad()
    pad.lowNote = Number(dom.lowNoteSelect.value)
    if (pad.lowNote > pad.highNote) pad.highNote = pad.lowNote
    renderAll()
  })
  dom.rootNoteSelect.addEventListener("change", () => {
    selectedPad().rootNote = Number(dom.rootNoteSelect.value)
    renderAll()
  })
  dom.highNoteSelect.addEventListener("change", () => {
    const pad = selectedPad()
    pad.highNote = Number(dom.highNoteSelect.value)
    if (pad.highNote < pad.lowNote) pad.lowNote = pad.highNote
    renderAll()
  })

  // Toggles & pan
  dom.pitchTrackToggle.addEventListener("change", () => {
    selectedPad().pitchTrack = dom.pitchTrackToggle.checked
  })
  dom.oneShotToggle.addEventListener("change", () => {
    selectedPad().oneShot = dom.oneShotToggle.checked
  })
  dom.muteToggle.addEventListener("change", () => {
    selectedPad().muted = dom.muteToggle.checked
    renderAll()
  })
  dom.padPanSlider.addEventListener("input", () => {
    selectedPad().pan = Number(dom.padPanSlider.value)
    dom.padPanVal.textContent = formatPan(selectedPad().pan)
  })

  // Octave shift
  dom.octDownBtn.addEventListener("click", () => shiftOctave(-12))
  dom.octUpBtn.addEventListener("click", () => shiftOctave(12))

  // Ctrl-hold record arm + computer keyboard playback
  window.addEventListener("keydown", (ev) => {
    if (ev.key === "Control") {
      setCtrlArmed(true)
      return
    }
    if (ev.ctrlKey || ev.metaKey || ev.altKey) return
    if (ev.repeat || ev.target.matches("input, select, textarea")) return

    const key = ev.key.toLowerCase()
    if (key === "z") {
      shiftOctave(-12)
      return
    }
    if (key === "x") {
      shiftOctave(12)
      return
    }
    if (key in COMPUTER_KEY_OFFSETS) {
      const baseC = state.viewBaseNote + 24
      const midi = Math.min(127, baseC + COMPUTER_KEY_OFFSETS[key])
      state.pressedComputerKeys.set(key, midi)
      triggerNote(midi, 0.85)
    }
  })

  window.addEventListener("keyup", (ev) => {
    if (ev.key === "Control") {
      setCtrlArmed(false)
      return
    }
    const key = ev.key.toLowerCase()
    const midi = state.pressedComputerKeys.get(key)
    if (midi !== undefined) {
      state.pressedComputerKeys.delete(key)
      releaseNote(midi)
    }
  })

  window.addEventListener("blur", () => {
    setCtrlArmed(false)
  })
}

function shiftOctave(delta) {
  const next = Math.max(0, Math.min(127 - VISIBLE_SEMITONES + 1, state.viewBaseNote + delta))
  if (next === state.viewBaseNote) return
  state.viewBaseNote = next
  renderPiano()
  renderZoneLanes()
  updateKeyHighlights()
}

// ============================================================================
// Boot
// ============================================================================

populateNoteSelects()
bindControls()
setupVerticalFaders()
setupWaveformTrimDrag()
setupAdsrCanvasDrag()
loadStarterKit()

initWebMidi({
  onNoteOn: (note, velocity) => triggerNote(note, velocity, true),
  onNoteOff: (note) => releaseNote(note),
  onSustain: (down) => engine.setSustainPedal(down),
  onStatus: (connected, label) => {
    dom.midiLed.classList.toggle("connected", connected)
    dom.midiLabel.textContent = connected ? label.replace(/^MIDI:\s*/, "") : "No MIDI"
  },
})
