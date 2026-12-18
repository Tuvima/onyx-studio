// Turns what the microphone heard into what the speech model wants: 16 kHz, mono, 16-bit samples, as base64.

export const SPEECH_RATE = 16_000;
/** The longest recording the app accepts (two minutes). */
export const MAX_SECONDS = 120;

/** Joins the recorded chunks and resamples them to 16 kHz by averaging (enough for speech). */
export function toSpeechSamples(chunks: Float32Array[], sourceRate: number): Float32Array {
  const total = chunks.reduce((n, c) => n + c.length, 0);
  const all = new Float32Array(total);
  let at = 0;
  for (const c of chunks) {
    all.set(c, at);
    at += c.length;
  }
  if (sourceRate === SPEECH_RATE || total === 0) return all;
  const ratio = sourceRate / SPEECH_RATE;
  const out = new Float32Array(Math.floor(total / ratio));
  for (let i = 0; i < out.length; i++) {
    const start = Math.floor(i * ratio);
    const end = Math.min(total, Math.max(start + 1, Math.floor((i + 1) * ratio)));
    let sum = 0;
    for (let j = start; j < end; j++) sum += all[j];
    out[i] = sum / (end - start);
  }
  return out;
}

/** 16-bit little-endian samples as base64. */
export function samplesToBase64(samples: Float32Array): string {
  const bytes = new Uint8Array(samples.length * 2);
  const view = new DataView(bytes.buffer);
  for (let i = 0; i < samples.length; i++) {
    const v = Math.max(-1, Math.min(1, samples[i]));
    view.setInt16(i * 2, v < 0 ? v * 0x8000 : v * 0x7fff, true);
  }
  let bin = "";
  for (let i = 0; i < bytes.length; i += 0x8000) bin += String.fromCharCode(...bytes.subarray(i, i + 0x8000));
  return btoa(bin);
}
