import { useEffect, useRef, useState, type RefObject } from "react";
import { ChevronDown, ChevronUp, X } from "lucide-react";
import { Button } from "../../components/Button";
import { clearMatches, findMatches, paintMatches, revealMatch, stepIndex } from "./findInChat";

/**
 * The find bar of a chat: type to mark every match in the conversation on screen, Enter or the arrows step
 * through them, Esc closes. `scope` holds the conversation; `version` changes when its text does.
 */
export function FindBar({ scope, version, onClose }: { scope: RefObject<HTMLElement | null>; version: unknown; onClose: () => void }) {
  const [query, setQuery] = useState("");
  const [current, setCurrent] = useState(0);
  const [count, setCount] = useState(0);
  const ranges = useRef<Range[]>([]);
  const input = useRef<HTMLInputElement>(null);

  useEffect(() => input.current?.focus(), []);

  // Search again whenever the words or the conversation change.
  useEffect(() => {
    const root = scope.current;
    ranges.current = root ? findMatches(root, query) : [];
    setCount(ranges.current.length);
    setCurrent((c) => (c < ranges.current.length ? c : 0));
  }, [query, version, scope]);

  useEffect(() => {
    paintMatches(ranges.current, current);
    revealMatch(ranges.current[current]);
  }, [current, count, query]);

  useEffect(() => clearMatches, []);

  const step = (dir: 1 | -1) => setCurrent((c) => stepIndex(c, ranges.current.length, dir));

  return (
    <div role="search" aria-label="Find in this chat" className="flex flex-wrap items-center gap-2 border-b border-stone-850 bg-stone-900 px-3 py-2 md:px-7">
      <input
        ref={input}
        type="search"
        aria-label="Find in this chat"
        placeholder="Find in this chat"
        value={query}
        onChange={(e) => {
          setQuery(e.target.value);
          setCurrent(0);
        }}
        onKeyDown={(e) => {
          if (e.key === "Enter") {
            e.preventDefault();
            step(e.shiftKey ? -1 : 1);
          } else if (e.key === "Escape") {
            onClose();
          }
        }}
        className="min-h-10 min-w-0 flex-1 rounded-lg border border-stone-700 bg-stone-950 px-3 text-stone-50"
      />
      <span role="status" className="min-w-16 text-[13px] text-text-secondary">
        {query.trim() === "" ? "" : count === 0 ? "No matches" : `${current + 1} of ${count}`}
      </span>
      <Button variant="ghost" size="md" iconOnly aria-label="Previous match" disabled={count === 0} onClick={() => step(-1)}>
        <ChevronUp size={16} aria-hidden="true" />
      </Button>
      <Button variant="ghost" size="md" iconOnly aria-label="Next match" disabled={count === 0} onClick={() => step(1)}>
        <ChevronDown size={16} aria-hidden="true" />
      </Button>
      <Button variant="ghost" size="md" iconOnly aria-label="Close find" onClick={onClose}>
        <X size={16} aria-hidden="true" />
      </Button>
    </div>
  );
}
