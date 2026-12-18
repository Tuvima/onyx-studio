// Rules for links that leave the app (P28). Pure helpers, tested in links.test.tsx.

/** What to do with an address: not allowed at all, open it straight away (the person said so for this site), or ask first. */
export type LinkDecision = { action: "refuse" } | { action: "open" | "ask"; url: string; host: string };

/** Only secure addresses with a real host name may leave the app. */
export function parseExternalUrl(raw: string): URL | null {
  if (raw.length > 16_384 || /\s/.test(raw) || [...raw].some((c) => c.charCodeAt(0) < 32 || c.charCodeAt(0) === 127)) return null;
  try {
    const u = new URL(raw);
    if (u.protocol !== "https:" || !u.hostname.includes(".") || u.username || u.password) return null;
    return u;
  } catch {
    return null;
  }
}

/** `trusted` is the list of sites the person chose "Don't ask again" for. */
export function decideLink(raw: string, trusted: string[]): LinkDecision {
  const u = parseExternalUrl(raw);
  if (!u) return { action: "refuse" };
  return { action: trusted.includes(u.hostname) ? "open" : "ask", url: u.href, host: u.hostname };
}

/** huggingface.co and its sub-domains (the CDN). */
export function isHuggingFaceHost(host: string): boolean {
  return host === "huggingface.co" || host.endsWith(".huggingface.co");
}
