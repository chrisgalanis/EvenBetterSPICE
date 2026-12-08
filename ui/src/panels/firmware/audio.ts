// This computer's microphone and speaker for the parts on the sheet (Web Audio).

export type Source = 'mic' | 'tone' | 'silence';
/** Sound is started this much ahead, so a late answer leaves no gap. */
const LEAD_S = 0.1, MAX_LEAD_S = 0.4;
const MIC_KEEP_S = 0.25;

export class Audio {
  private ctx = new AudioContext();
  private out = this.ctx.createGain();
  private stream: MediaStream | null = null;
  private node: AudioNode | null = null;
  private heard: Float32Array[] = [];
  private at = 0;
  private toneT = 0;
  private toneAt = 0;
  private source: Source = 'silence';
  private ask = 0;
  readonly rate = this.ctx.sampleRate;

  constructor() { this.out.connect(this.ctx.destination); void this.ctx.resume(); }

  setVolume(v: number) { this.out.gain.value = v; }

  /** Switches what the microphone part hears. Fails when the computer's microphone is refused or missing. */
  async listen(source: Source): Promise<void> {
    const mine = ++this.ask;
    this.drop();
    this.source = source;
    this.toneAt = performance.now();
    if (source !== 'mic') return;
    if (!navigator.mediaDevices?.getUserMedia) throw new Error('This window cannot use the microphone.');
    let stream: MediaStream;
    try {
      // the raw sound: no echo or noise filter between the voice and the circuit
      stream = await navigator.mediaDevices.getUserMedia({ audio: { echoCancellation: false, noiseSuppression: false, autoGainControl: false } });
    } catch (e) {
      const name = (e as DOMException)?.name;
      throw new Error(name === 'NotAllowedError' ? 'The microphone is blocked. Allow BetterSPICE in the system settings under Privacy, Microphone.'
        : name === 'NotFoundError' ? 'This computer has no microphone.' : `The microphone did not start (${(e as Error)?.message ?? e}).`);
    }
    const stopIt = () => stream.getTracks().forEach(t => t.stop());
    if (mine !== this.ask) { stopIt(); return; }
    this.stream = stream;
    const input = this.ctx.createMediaStreamSource(stream);
    const take = (b: Float32Array) => {
      if (mine !== this.ask) return;
      this.heard.push(b);
      while (this.heard.length * b.length > MIC_KEEP_S * this.rate) this.heard.shift();
    };
    try {
      await this.ctx.audioWorklet.addModule(new URL('mic-worklet.js', document.baseURI).href);
      if (mine !== this.ask) return;
      const w = new AudioWorkletNode(this.ctx, 'bs-mic', { numberOfOutputs: 0 });
      w.port.onmessage = e => take(e.data);
      this.node = input.connect(w);
    } catch {
      if (mine !== this.ask) return;
      const p = this.ctx.createScriptProcessor(512, 1, 1);
      p.onaudioprocess = e => take(e.inputBuffer.getChannelData(0).slice());
      input.connect(p).connect(this.ctx.destination);
      this.node = p;
    }
  }

  private drop() {
    this.stream?.getTracks().forEach(t => t.stop());
    this.stream = null;
    this.node?.disconnect();
    this.node = null;
    this.heard = [];
  }

  /** The sound since the last call, as the microphone part gets it. */
  take(): Int16Array {
    if (this.source === 'mic') {
      const n = this.heard.reduce((s, b) => s + b.length, 0), out = new Int16Array(n);
      let k = 0;
      for (const b of this.heard) for (const x of b) out[k++] = Math.max(-1, Math.min(1, x)) * 32767;
      this.heard = [];
      return out;
    }
    const now = performance.now(), n = Math.round(Math.min(MIC_KEEP_S, (now - this.toneAt) / 1000) * this.rate);
    this.toneAt = now;
    const out = new Int16Array(n);
    if (this.source === 'tone') for (let k = 0; k < n; k++) out[k] = 8000 * Math.sin(2 * Math.PI * 440 * this.toneT++ / this.rate);
    return out;
  }

  /** Plays samples (-1 ... 1) right after the ones before. */
  play(rate: number, x: Float32Array<ArrayBuffer>) {
    if (!x.length || rate < 3000) return;
    const now = this.ctx.currentTime;
    if (this.at < now) this.at = now + LEAD_S;
    if (this.at > now + MAX_LEAD_S) return;
    const b = this.ctx.createBuffer(1, x.length, rate);
    b.copyToChannel(x, 0);
    const s = this.ctx.createBufferSource();
    s.buffer = b;
    s.connect(this.out);
    s.start(this.at);
    this.at += x.length / rate;
  }

  close() { this.ask++; this.drop(); void this.ctx.close(); }
}
