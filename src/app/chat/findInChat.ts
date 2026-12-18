/** Find in chat (Ctrl/Cmd+F): finds the words in the text on screen, marks them and steps through them. */

type HighlightLike = { add(range: Range): void };
type HighlightRegistry = { set(name: string, value: unknown): void; delete(name: string): void };
type HighlightCtor = new (...ranges: Range[]) => HighlightLike;

/** Every case-insensitive match of `query` in the text under `root`, in reading order. */
export function findMatches(root: Element, query: string): Range[] {
  const needle = query.trim().toLowerCase();
  if (!needle) return [];
  const ranges: Range[] = [];
  const walker = document.createTreeWalker(root, NodeFilter.SHOW_TEXT, {
    acceptNode: (n) => (n.parentElement?.closest("[data-find-skip]") ? NodeFilter.FILTER_REJECT : NodeFilter.FILTER_ACCEPT),
  });
  for (let node = walker.nextNode(); node; node = walker.nextNode()) {
    const text = (node.nodeValue ?? "").toLowerCase();
    for (let at = text.indexOf(needle); at !== -1; at = text.indexOf(needle, at + needle.length)) {
      const r = document.createRange();
      r.setStart(node, at);
      r.setEnd(node, at + needle.length);
      ranges.push(r);
    }
  }
  return ranges;
}

const registry = (): { highlights: HighlightRegistry; Highlight: HighlightCtor } | null => {
  const css = (globalThis as { CSS?: { highlights?: HighlightRegistry } }).CSS;
  const Highlight = (globalThis as { Highlight?: HighlightCtor }).Highlight;
  return css?.highlights && Highlight ? { highlights: css.highlights, Highlight } : null;
};

/** Marks all matches, and the current one more strongly, with the browser's own highlighting (no changes to the page). */
export function paintMatches(ranges: Range[], current: number): void {
  const reg = registry();
  if (!reg) return;
  reg.highlights.set("find-all", new reg.Highlight(...ranges));
  if (ranges[current]) reg.highlights.set("find-current", new reg.Highlight(ranges[current]));
  else reg.highlights.delete("find-current");
}

export function clearMatches(): void {
  const reg = registry();
  reg?.highlights.delete("find-all");
  reg?.highlights.delete("find-current");
}

/** Scrolls the current match into view. */
export function revealMatch(range: Range | undefined): void {
  const el = range?.startContainer.parentElement;
  el?.scrollIntoView?.({ block: "center" });
}

/** Next index going forward or back, wrapping around. */
export function stepIndex(current: number, count: number, direction: 1 | -1): number {
  return count === 0 ? 0 : (current + direction + count) % count;
}
