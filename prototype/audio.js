// Web Audio polyphonic sampler engine, mic recorder, starter kit synth, and Web MIDI handler

export class SamplerEngine {
  constructor(onVoiceCountChange) {
    this.ctx = null
    this.masterGain = null
    this.masterLevel = 0.8
    this.activeVoices = new Set()
    this.sustainPedal = false
    this.sustainedVoices = new Set()
    this.onVoiceCountChange = onVoiceCountChange
  }

  ensureContext() {
    if (!this.ctx) {
      const AudioCtx = window.AudioContext || window.webkitAudioContext
      this.ctx = new AudioCtx()
      this.masterGain = this.ctx.createGain()
      this.masterGain.gain.value = this.masterLevel
      this.masterGain.connect(this.ctx.destination)
    }
    if (this.ctx.state === "suspended") {
      this.ctx.resume()
    }
    return this.ctx
  }

  setMasterGain(value) {
    this.masterLevel = Math.max(0, Math.min(1, value))
    if (this.masterGain && this.ctx) {
      this.masterGain.gain.setTargetAtTime(this.masterLevel, this.ctx.currentTime, 0.01)
    }
  }

  async decodeFile(file) {
    const ctx = this.ensureContext()
    const arrayBuffer = await file.arrayBuffer()
    return ctx.decodeAudioData(arrayBuffer.slice(0))
  }

  async decodeBlob(blob) {
    const ctx = this.ensureContext()
    const arrayBuffer = await blob.arrayBuffer()
    return ctx.decodeAudioData(arrayBuffer.slice(0))
  }

  triggerPad(pad, midiNote, velocity = 0.85) {
    if (!pad.buffer || pad.muted) return null
    const ctx = this.ensureContext()
    const now = ctx.currentTime

    const source = ctx.createBufferSource()
    source.buffer = pad.buffer

    if (pad.pitchTrack) {
      const semitones = midiNote - pad.rootNote
      source.playbackRate.setValueAtTime(Math.pow(2, semitones / 12), now)
    } else {
      source.playbackRate.setValueAtTime(1.0, now)
    }

    const envGain = ctx.createGain()
    const panner = ctx.createStereoPanner()
    panner.pan.setValueAtTime(pad.pan, now)

    const peakGain = Math.max(0.0001, pad.gain * Math.max(0.05, Math.min(1, velocity)))
    const attackSec = Math.max(0.002, pad.adsr.attack / 1000)
    const decaySec = Math.max(0.005, pad.adsr.decay / 1000)
    const sustainLevel = Math.max(0.0001, peakGain * pad.adsr.sustain)

    envGain.gain.setValueAtTime(0.0001, now)
    envGain.gain.linearRampToValueAtTime(peakGain, now + attackSec)
    envGain.gain.exponentialRampToValueAtTime(sustainLevel, now + attackSec + decaySec)

    source.connect(envGain)
    envGain.connect(panner)
    panner.connect(this.masterGain)

    const duration = pad.buffer.duration
    const trimStart = Math.max(0, Math.min(duration - 0.005, pad.trimStart * duration))
    const trimEnd = Math.max(trimStart + 0.005, Math.min(duration, pad.trimEnd * duration))
    const playDuration = trimEnd - trimStart

    const voice = {
      padId: pad.id,
      midiNote,
      oneShot: pad.oneShot,
      releaseSec: Math.max(0.005, pad.adsr.release / 1000),
      source,
      envGain,
      panner,
      released: false,
      stopped: false,
    }

    this.activeVoices.add(voice)
    this.notifyVoices()

    source.onended = () => {
      voice.stopped = true
      this.activeVoices.delete(voice)
      this.sustainedVoices.delete(voice)
      source.disconnect()
      envGain.disconnect()
      panner.disconnect()
      this.notifyVoices()
    }

    source.start(now, trimStart, playDuration)
    return voice
  }

  releaseNote(midiNote) {
    if (!this.ctx) return
    for (const voice of this.activeVoices) {
      if (voice.midiNote !== midiNote || voice.released || voice.oneShot) continue
      if (this.sustainPedal) {
        this.sustainedVoices.add(voice)
      } else {
        this.releaseVoice(voice)
      }
    }
  }

  setSustainPedal(down) {
    this.sustainPedal = down
    if (!down) {
      for (const voice of this.sustainedVoices) {
        if (!voice.released && !voice.stopped) {
          this.releaseVoice(voice)
        }
      }
      this.sustainedVoices.clear()
    }
  }

  releaseVoice(voice) {
    if (!this.ctx || voice.released || voice.stopped) return
    voice.released = true
    const now = this.ctx.currentTime
    const gainParam = voice.envGain.gain
    const current = Math.max(0.0001, gainParam.value)

    gainParam.cancelScheduledValues(now)
    gainParam.setValueAtTime(current, now)
    gainParam.exponentialRampToValueAtTime(0.0001, now + voice.releaseSec)

    try {
      voice.source.stop(now + voice.releaseSec + 0.015)
    } catch {
      // Source may already be scheduled to finish before release ends
    }
  }

  allNotesOff() {
    this.sustainPedal = false
    this.sustainedVoices.clear()
    if (!this.ctx) return
    const now = this.ctx.currentTime
    for (const voice of this.activeVoices) {
      if (voice.stopped) continue
      voice.released = true
      voice.envGain.gain.cancelScheduledValues(now)
      voice.envGain.gain.setTargetAtTime(0.0001, now, 0.01)
      try {
        voice.source.stop(now + 0.04)
      } catch {
        // Ignore already-stopped voices
      }
    }
  }

  notifyVoices() {
    if (this.onVoiceCountChange) {
      this.onVoiceCountChange(this.activeVoices.size)
    }
  }

  createStarterBuffers() {
    const ctx = this.ensureContext()
    const sr = ctx.sampleRate

    // 1. Warm electric-piano style bell tone (C4 = 261.63 Hz)
    const keysBuf = ctx.createBuffer(2, Math.floor(sr * 2.2), sr)
    const freqKeys = 261.6256
    for (let ch = 0; ch < 2; ch++) {
      const data = keysBuf.getChannelData(ch)
      const detune = ch === 0 ? 1.0 : 1.0018
      for (let i = 0; i < data.length; i++) {
        const t = i / sr
        const env = Math.exp(-t * 1.45) * Math.min(1, t / 0.004)
        const tine = Math.exp(-t * 11.0) * 0.28 * Math.sin(2 * Math.PI * freqKeys * 4 * t)
        const body =
          0.65 * Math.sin(2 * Math.PI * freqKeys * detune * t) +
          0.22 * Math.sin(2 * Math.PI * freqKeys * 2 * detune * t) * Math.exp(-t * 2.8)
        data[i] = (body + tine) * env * 0.65
      }
    }

    // 2. Warm analog sub layer (C3 = 130.81 Hz)
    const bassBuf = ctx.createBuffer(2, Math.floor(sr * 2.4), sr)
    const freqBass = 130.8128
    for (let ch = 0; ch < 2; ch++) {
      const data = bassBuf.getChannelData(ch)
      for (let i = 0; i < data.length; i++) {
        const t = i / sr
        const env = Math.min(1, t / 0.008) * Math.exp(-t * 0.55)
        const s =
          0.8 * Math.sin(2 * Math.PI * freqBass * t) +
          0.25 * Math.sin(2 * Math.PI * freqBass * 2 * t) * Math.exp(-t * 1.6) +
          0.08 * Math.sin(2 * Math.PI * freqBass * 3 * t) * Math.exp(-t * 3.0)
        data[i] = Math.tanh(s * 1.1) * env * 0.65
      }
    }

    // 3. Soft airy pad shimmer (C4 = 261.63 Hz, fifth + octave)
    const shimmerBuf = ctx.createBuffer(2, Math.floor(sr * 2.8), sr)
    for (let ch = 0; ch < 2; ch++) {
      const data = shimmerBuf.getChannelData(ch)
      const spread = ch === 0 ? 0.997 : 1.003
      for (let i = 0; i < data.length; i++) {
        const t = i / sr
        const env = Math.min(1, t / 0.08) * Math.exp(-t * 0.45)
        const s =
          0.45 * Math.sin(2 * Math.PI * freqKeys * spread * t) +
          0.35 * Math.sin(2 * Math.PI * freqKeys * 1.5 * (2 - spread) * t) +
          0.2 * Math.sin(2 * Math.PI * freqKeys * 2.0 * spread * t)
        data[i] = s * env * 0.5
      }
    }

    // 4. Tight percussive thump (one-shot drum hit)
    const kickBuf = ctx.createBuffer(2, Math.floor(sr * 0.45), sr)
    for (let ch = 0; ch < 2; ch++) {
      const data = kickBuf.getChannelData(ch)
      let phase = 0
      for (let i = 0; i < data.length; i++) {
        const t = i / sr
        const freq = 46 + 135 * Math.exp(-t * 28)
        phase += (2 * Math.PI * freq) / sr
        const env = Math.exp(-t * 11) * Math.min(1, t / 0.002)
        const click = Math.exp(-t * 95) * (Math.random() * 2 - 1) * 0.2
        data[i] = (Math.sin(phase) + click) * env * 0.85
      }
    }

    return { keysBuf, bassBuf, shimmerBuf, kickBuf }
  }
}

export class MicRecorder {
  constructor(engine, onLevel, onTick) {
    this.engine = engine
    this.onLevel = onLevel
    this.onTick = onTick
    this.stream = null
    this.recorder = null
    this.chunks = []
    this.analyser = null
    this.sourceNode = null
    this.rafId = null
    this.startTime = 0
    this.activePadId = null
  }

  get isRecording() {
    return this.recorder !== null && this.recorder.state === "recording"
  }

  async start(padId) {
    const ctx = this.engine.ensureContext()
    this.stream = await navigator.mediaDevices.getUserMedia({ audio: true })
    this.chunks = []
    this.activePadId = padId

    this.sourceNode = ctx.createMediaStreamSource(this.stream)
    this.analyser = ctx.createAnalyser()
    this.analyser.fftSize = 256
    this.sourceNode.connect(this.analyser)

    const mimeType = MediaRecorder.isTypeSupported("audio/webm") ? "audio/webm" : ""
    this.recorder = mimeType
      ? new MediaRecorder(this.stream, { mimeType })
      : new MediaRecorder(this.stream)

    this.recorder.ondataavailable = (ev) => {
      if (ev.data.size > 0) this.chunks.push(ev.data)
    }

    this.startTime = performance.now()
    this.recorder.start()
    this.pumpMeter()
  }

  pumpMeter() {
    if (!this.analyser) return
    const data = new Uint8Array(this.analyser.frequencyBinCount)
    const tick = () => {
      if (!this.isRecording) return
      this.analyser.getByteTimeDomainData(data)
      let peak = 0
      for (let i = 0; i < data.length; i++) {
        const v = Math.abs((data[i] - 128) / 128)
        if (v > peak) peak = v
      }
      this.onLevel(Math.min(1, peak * 1.8))
      this.onTick((performance.now() - this.startTime) / 1000)
      this.rafId = requestAnimationFrame(tick)
    }
    this.rafId = requestAnimationFrame(tick)
  }

  stop() {
    return new Promise((resolve) => {
      if (!this.recorder || this.recorder.state === "inactive") {
        this.cleanup()
        resolve(null)
        return
      }
      const padId = this.activePadId
      this.recorder.onstop = async () => {
        const blob = new Blob(this.chunks, { type: this.recorder?.mimeType || "audio/webm" })
        this.cleanup()
        try {
          const buffer = await this.engine.decodeBlob(blob)
          resolve({ padId, buffer })
        } catch {
          resolve(null)
        }
      }
      this.recorder.stop()
    })
  }

  cleanup() {
    if (this.rafId) cancelAnimationFrame(this.rafId)
    this.rafId = null
    if (this.sourceNode) this.sourceNode.disconnect()
    this.sourceNode = null
    this.analyser = null
    if (this.stream) {
      for (const track of this.stream.getTracks()) track.stop()
    }
    this.stream = null
    this.recorder = null
    this.activePadId = null
    this.onLevel(0)
  }
}

export async function initWebMidi({ onNoteOn, onNoteOff, onSustain, onStatus }) {
  if (!navigator.requestMIDIAccess) {
    onStatus(false, "MIDI: unsupported browser")
    return
  }
  try {
    const access = await navigator.requestMIDIAccess()
    const bindInputs = () => {
      const names = []
      for (const input of access.inputs.values()) {
        names.push(input.name || "MIDI device")
        input.onmidimessage = (msg) => {
          const [status, data1, data2 = 0] = msg.data
          const cmd = status & 0xf0
          if (cmd === 0x90 && data2 > 0) {
            onNoteOn(data1, data2 / 127)
          } else if (cmd === 0x80 || (cmd === 0x90 && data2 === 0)) {
            onNoteOff(data1)
          } else if (cmd === 0xb0 && data1 === 64) {
            onSustain(data2 >= 64)
          }
        }
      }
      if (names.length === 0) {
        onStatus(false, "MIDI: no device connected")
      } else if (names.length === 1) {
        onStatus(true, `MIDI: ${names[0]}`)
      } else {
        onStatus(true, `MIDI: ${names.length} devices`)
      }
    }
    bindInputs()
    access.onstatechange = bindInputs
  } catch {
    onStatus(false, "MIDI: permission blocked")
  }
}
