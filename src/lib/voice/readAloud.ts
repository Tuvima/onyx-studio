// Read replies aloud with the system's own voices (the web view's speechSynthesis). Nothing is sent anywhere.

type Listener = (speakingId: string | null) => void;

let current: string | null = null;
const listeners = new Set<Listener>();

function set(id: string | null) {
  current = id;
  listeners.forEach((l) => l(id));
}

/** True when this computer's web view has voices to read with. */
export function canReadAloud(): boolean {
  return typeof window !== "undefined" && "speechSynthesis" in window && typeof SpeechSynthesisUtterance !== "undefined";
}

/** The words of a reply without the formatting marks, so the voice doesn't say "asterisk". */
export function speakable(markdown: string): string {
  return markdown
    .replace(/```[\s\S]*?```/g, " (code) ")
    .replace(/`([^`]*)`/g, "$1")
    .replace(/!\[[^\]]*\]\([^)]*\)/g, " ")
    .replace(/\[([^\]]*)\]\([^)]*\)/g, "$1")
    .replace(/^\s{0,3}#{1,6}\s+/gm, "")
    .replace(/^\s*[-*+]\s+/gm, "")
    .replace(/[*_~>|]/g, "")
    .replace(/\s+/g, " ")
    .trim();
}

/** Which reply is being read right now (null when none). */
export function speakingId(): string | null {
  return current;
}

/** Calls `fn` whenever reading starts or stops. Returns the way to stop listening. */
export function onSpeaking(fn: Listener): () => void {
  listeners.add(fn);
  return () => listeners.delete(fn);
}

/** Stops reading, if anything is being read. */
export function stopSpeaking(): void {
  if (canReadAloud()) window.speechSynthesis.cancel();
  set(null);
}

/** Reads a reply aloud, replacing whatever was being read. */
export function speak(id: string, markdown: string): void {
  if (!canReadAloud()) return;
  const text = speakable(markdown);
  if (!text) return;
  window.speechSynthesis.cancel();
  const u = new SpeechSynthesisUtterance(text);
  u.onend = () => current === id && set(null);
  u.onerror = () => current === id && set(null);
  set(id);
  window.speechSynthesis.speak(u);
}
