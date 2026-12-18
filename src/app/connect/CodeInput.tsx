import { useRef } from "react";

/** Six one-digit boxes that also accept a pasted code. */
export function CodeInput({ value, onChange }: { value: string; onChange: (v: string) => void }) {
  const refs = useRef<(HTMLInputElement | null)[]>([]);
  const digits = Array.from({ length: 6 }, (_, i) => value[i] ?? "");

  function set(i: number, raw: string) {
    const clean = raw.replace(/\D/g, "");
    if (clean.length === 0) {
      onChange(digits.map((d, j) => (j === i ? "" : d)).join("").replace(/\s/g, ""));
      return;
    }
    const next = (value.slice(0, i) + clean).slice(0, 6);
    onChange(next);
    refs.current[Math.min(next.length, 5)]?.focus();
  }

  return (
    <div className="flex flex-wrap gap-2">
      {digits.map((d, i) => (
        <input
          key={i}
          ref={(el) => {
            refs.current[i] = el;
          }}
          value={d}
          inputMode="numeric"
          autoComplete="one-time-code"
          aria-label={`Digit ${i + 1}`}
          onChange={(e) => set(i, e.target.value)}
          onKeyDown={(e) => {
            if (e.key === "Backspace" && !d && i > 0) refs.current[i - 1]?.focus();
          }}
          className="h-[60px] w-[52px] rounded-lg border border-stone-700 bg-stone-950 text-center text-2xl text-stone-50"
        />
      ))}
    </div>
  );
}
