import { memo } from "react";
import ReactMarkdown, { type Components } from "react-markdown";
import remarkGfm from "remark-gfm";
import { isHuggingFaceHost, parseExternalUrl } from "./links";

/** Turns a link or image address from a model card into a full address, relative to the repository's files. */
function resolve(raw: string | undefined, base: string): URL | null {
  if (!raw) return null;
  try {
    return new URL(raw, base);
  } catch {
    return null;
  }
}

/** A link is shown as a link only when it is a secure web address. */
export function safeLinkHref(raw: string | undefined, base: string): string | null {
  const u = resolve(raw, base);
  return u && parseExternalUrl(u.href) ? u.href : null;
}

/** An image is loaded only from huggingface.co (and its CDN), over https. Everything else shows its description. */
export function safeImageSrc(raw: string | undefined, base: string): string | null {
  const u = resolve(raw, base);
  const ok = u ? parseExternalUrl(u.href) : null;
  return ok && isHuggingFaceHost(ok.hostname) ? ok.href : null;
}

export interface SafeMarkdownProps {
  text: string;
  /** Where the card's own files live, e.g. `https://huggingface.co/<repo>/resolve/main/` (for relative pictures). */
  base?: string;
  /** Called with the full address when a link is clicked; the app asks before opening it. */
  onLink: (url: string) => void;
}

/**
 * Markdown for model cards, made safe: raw HTML (including scripts) is dropped, pictures load only from
 * huggingface.co, and links never navigate by themselves; they go to `onLink` (the "Open this page?" question).
 */
export const SafeMarkdown = memo(function SafeMarkdown({ text, base = "https://huggingface.co/", onLink }: SafeMarkdownProps) {
  const components: Components = {
    a: ({ href, children }) => {
      const safe = safeLinkHref(href, base);
      if (!safe) return <span>{children}</span>;
      return (
        <a
          href={safe}
          rel="noreferrer noopener"
          onClick={(e) => {
            e.preventDefault();
            onLink(safe);
          }}
          className="text-ember-400 hover:text-ember-300"
        >
          {children}
        </a>
      );
    },
    img: ({ src, alt }) => {
      const safe = safeImageSrc(typeof src === "string" ? src : undefined, base);
      return safe ? <img src={safe} alt={alt ?? ""} loading="lazy" referrerPolicy="no-referrer" className="max-w-full rounded-lg" /> : <span>{alt}</span>;
    },
  };
  return (
    <div className="md">
      <ReactMarkdown remarkPlugins={[remarkGfm]} skipHtml urlTransform={(u) => u} components={components}>
        {text}
      </ReactMarkdown>
    </div>
  );
});
