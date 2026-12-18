import type { BasaltCandidate } from "../../lib/api";
import { AdoptBasalt } from "./AdoptBasalt";

/** P29: shown before the engine is installed, when a Basalt is already on this PC. Nothing runs until "Use it". */
export function FoundBasalt({ candidate, onFresh, onUsed }: { candidate: BasaltCandidate; onFresh: () => void; onUsed: () => void }) {
  return (
    <div role="status" className="flex flex-col gap-2 border-b border-stone-850 bg-stone-900 px-4 py-3">
      <span className="text-stone-50">
        Found Basalt in <span className="break-all">{candidate.dir}</span>. Use it instead of downloading the engine again?
      </span>
      <span className="text-xs text-text-secondary">Onyx Studio only looks at it once you click “Use it”, and never changes your folder.</span>
      <AdoptBasalt dir={candidate.dir} onUsed={onUsed} onInstallFresh={onFresh} />
    </div>
  );
}
