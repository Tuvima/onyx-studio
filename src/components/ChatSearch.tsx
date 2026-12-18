import { useEffect, useState } from "react";
import { Link } from "react-router";
import { useQuery } from "@tanstack/react-query";
import { Search, X } from "lucide-react";
import { searchChats } from "../lib/api";
import type { SearchHit } from "../lib/api";
import { toShownError } from "./toError";
import { formatWhen } from "./format";
import { ErrorState } from "./ErrorState";

/** The search box at the top of the chat list. `onQuery` tells the list whether to show results instead of chats. */
export function ChatSearchBox({ value, onChange }: { value: string; onChange: (q: string) => void }) {
  return (
    <div className="relative">
      <Search size={15} aria-hidden="true" className="pointer-events-none absolute top-1/2 left-2.5 -translate-y-1/2 text-text-secondary" />
      <input
        type="search"
        aria-label="Search all chats"
        placeholder="Search all chats"
        value={value}
        onChange={(e) => onChange(e.target.value)}
        className="min-h-10 w-full rounded-lg border border-stone-800 bg-stone-950 pr-9 pl-8 text-stone-50 placeholder:text-text-secondary"
      />
      {value ? (
        <button type="button" aria-label="Clear search" onClick={() => onChange("")} className="absolute top-1/2 right-1 flex size-8 -translate-y-1/2 cursor-pointer items-center justify-center rounded-md border-0 bg-transparent text-text-secondary hover:text-stone-50">
          <X size={14} aria-hidden="true" />
        </button>
      ) : null}
    </div>
  );
}

/** Waits a moment after typing before searching. */
function useDebounced<T>(value: T, ms = 200): T {
  const [v, setV] = useState(value);
  useEffect(() => {
    const t = setTimeout(() => setV(value), ms);
    return () => clearTimeout(t);
  }, [value, ms]);
  return v;
}

function Hit({ hit }: { hit: SearchHit }) {
  const to = hit.messageId ? `/chat/${hit.chatId}?message=${encodeURIComponent(hit.messageId)}` : `/chat/${hit.chatId}`;
  return (
    <Link to={to} className="flex flex-col gap-0.5 rounded-lg px-2.5 py-2 text-stone-200 no-underline hover:bg-stone-850/60 hover:text-stone-200">
      <span className="flex items-baseline justify-between gap-2">
        <span className="truncate font-semibold text-stone-50">{hit.chatTitle || "New chat"}</span>
        <span className="shrink-0 text-xs text-text-secondary">{formatWhen(hit.date)}</span>
      </span>
      {hit.matched ? (
        <span className="line-clamp-2 text-[13px] text-text-secondary">
          {hit.before}
          <mark className="rounded-sm bg-ember-500/30 px-0.5 text-stone-50">{hit.matched}</mark>
          {hit.after}
        </span>
      ) : null}
    </Link>
  );
}

/** Results of a search across all chats: title, the matching words in context, and the date. Opens at the message. */
export function ChatSearchResults({ query }: { query: string }) {
  const q = useDebounced(query.trim());
  const results = useQuery({ queryKey: ["chat-search", q], queryFn: () => searchChats(q), enabled: q !== "", staleTime: 0 });
  if (q === "") return null;
  return (
    <div role="region" aria-label="Search results" className="flex flex-col gap-0.5">
      {results.isError ? <ErrorState message={toShownError(results.error).message} fixLabel="Try again" onFix={() => void results.refetch()} /> : null}
      {results.isLoading ? <span className="px-2.5 text-text-secondary">Searching…</span> : null}
      {results.data && results.data.length === 0 ? <span className="px-2.5 text-[13px] text-text-secondary">No chats match “{q}”.</span> : null}
      {(results.data ?? []).map((h, i) => (
        <Hit key={`${h.chatId}:${h.messageId ?? "title"}:${i}`} hit={h} />
      ))}
    </div>
  );
}
