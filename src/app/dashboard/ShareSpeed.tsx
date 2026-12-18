import { useEffect, useRef, useState } from "react";
import { useMutation, useQuery } from "@tanstack/react-query";
import { Check, Copy, Share2 } from "lucide-react";
import { Button, Card, Dialog, Progress, toShownError, useLinkPrompt } from "../../components";
import { cancelBench, copyText, getTransportMode, isMobile, onProgress, prepareBenchShare, startBench } from "../../lib/api";
import type { BenchEntry } from "../../lib/api";

const MAX_NOTES = 200;

/** Basalt's rule for the shown name: one name, no spaces, up to 40 characters (docs/community.md). */
export function submitterProblem(raw: string): string | null {
  const name = raw.trim();
  if (name === "") return "Type the name you want shown next to your result.";
  if (name.length > 40) return "Use a name of 40 characters or fewer.";
  if (/\s/.test(name)) return "Use one name with no spaces, for example MyName or my-name.";
  if (name.toUpperCase() === "YOUR_NAME") return "Type your own name instead of YOUR_NAME.";
  return null;
}

type Step = "measure" | "review" | "share";
const STEPS: { id: Step; label: string }[] = [
  { id: "measure", label: "Measure" },
  { id: "review", label: "Review" },
  { id: "share", label: "Share" },
];

/** The card on the Dashboard. Only on the PC that runs the AI: hidden on phones and clients. */
export function ShareSpeedCard() {
  const [open, setOpen] = useState(false);
  if (isMobile() || getTransportMode() === "remote") return null;
  return (
    <Card aria-label="Share your speed" className="gap-3">
      <div className="flex flex-wrap items-center justify-between gap-3">
        <div className="flex min-w-0 flex-1 flex-col gap-1">
          <h2 className="m-0 text-base font-semibold text-stone-50">Share your speed with the Basalt community</h2>
          <p className="m-0 text-text-secondary">Measure how fast this PC runs your model and add it to Basalt&apos;s public list, so others with the same card know what to expect.</p>
        </div>
        <Button variant="ghost" onClick={() => setOpen(true)} leading={<Share2 size={14} aria-hidden="true" />}>
          Share my speed
        </Button>
      </div>
      {open ? <ShareSpeedDialog onClose={() => setOpen(false)} /> : null}
    </Card>
  );
}

/** What becomes public, in plain words (the file lists exactly these things). */
function publicList(entry: BenchEntry): string[] {
  const r = entry.row as Record<string, unknown>;
  const gpus = Array.isArray(r.gpus) ? (r.gpus as { name?: string; vram_gib?: number; power_w?: number }[]) : [];
  return [
    `Your name: ${entry.submitter}`,
    `The model and version: ${entry.model}${typeof r.quant === "string" ? `, ${r.quant}` : ""}`,
    `Your graphics card${gpus.length > 1 ? "s" : ""}: ${gpus.map((g) => `${g.name ?? "?"}, ${g.vram_gib ?? "?"} GB, ${g.power_w ?? "?"} W`).join("; ") || "not reported"}`,
    `Your processor and memory: ${typeof r.cpu === "string" ? r.cpu : "processor not reported"}, ${typeof r.ram_gib === "number" ? `${r.ram_gib} GB RAM` : "RAM not reported"}`,
    `Your system: ${typeof r.os === "string" ? r.os : "not reported"}, Basalt ${typeof r.engine_version === "string" ? r.engine_version : "(version not reported)"}`,
    "The speeds measured and today's date",
    "Your note, if you write one",
  ];
}

export function ShareSpeedDialog({ onClose }: { onClose: () => void }) {
  const [step, setStep] = useState<Step>("measure");
  const [name, setName] = useState("");
  const [notes, setNotes] = useState("");
  const [entry, setEntry] = useState<BenchEntry | null>(null);
  const [refused, setRefused] = useState<string | null>(null);
  const [message, setMessage] = useState("Getting ready…");
  const [showExact, setShowExact] = useState(false);
  const [copied, setCopied] = useState(false);
  const { openLink, dialog: linkDialog } = useLinkPrompt();
  const alive = useRef(true);

  useEffect(() => {
    alive.current = true;
    let off: (() => void) | undefined;
    void onProgress((p) => {
      if (p.job === "bench" && p.message) setMessage(p.message);
    }).then((u) => (alive.current ? (off = u) : u()));
    return () => {
      alive.current = false;
      off?.();
    };
  }, []);

  const measure = useMutation({
    mutationFn: () => startBench(name.trim()),
    onSuccess: (out) => {
      if (out.kind === "done") {
        setEntry(out.entry);
        setRefused(null);
        setStep("review");
      } else {
        setRefused(out.message);
      }
    },
  });

  const share = useQuery({
    queryKey: ["bench-share", entry?.id, notes],
    queryFn: () => prepareBenchShare(entry as BenchEntry, notes.trim()),
    enabled: entry !== null && notes.length <= MAX_NOTES,
    retry: false,
  });

  const nameProblem = name === "" ? null : submitterProblem(name);
  const measuring = measure.isPending;

  async function copyAndOpen() {
    if (!share.data) return;
    try {
      await copyText(share.data.contents);
      setCopied(true);
    } catch {
      setCopied(false);
    }
    openLink(share.data.newFileUrl);
  }

  function close() {
    if (measuring) void cancelBench();
    onClose();
  }

  return (
    <>
      <Dialog
        open
        onClose={close}
        title="Share your speed"
        description="Add your result to Basalt's public community list. Nothing is sent until you press GitHub's own buttons."
        footer={
          step === "measure" ? (
            measuring ? (
              <Button variant="ghost" onClick={() => void cancelBench()}>
                Stop measuring
              </Button>
            ) : (
              <>
                <Button variant="ghost" onClick={close}>
                  Cancel
                </Button>
                <Button variant="primary" disabled={name.trim() === "" || nameProblem !== null} onClick={() => measure.mutate()}>
                  Start measuring
                </Button>
              </>
            )
          ) : step === "review" ? (
            <>
              <Button variant="ghost" onClick={close}>
                Cancel
              </Button>
              <Button variant="primary" disabled={notes.length > MAX_NOTES || !share.data} onClick={() => setStep("share")}>
                Looks good
              </Button>
            </>
          ) : (
            <>
              <Button variant="ghost" onClick={() => setStep("review")}>
                Back
              </Button>
              <Button variant="primary" disabled={!share.data} onClick={() => void copyAndOpen()} leading={<Copy size={14} aria-hidden="true" />}>
                Copy and open GitHub
              </Button>
            </>
          )
        }
      >
        <ol aria-label="Steps" className="m-0 flex list-none gap-2 p-0 text-xs">
          {STEPS.map((s, i) => (
            <li key={s.id} aria-current={s.id === step ? "step" : undefined} className={s.id === step ? "font-semibold text-ember-400" : "text-text-secondary"}>
              {i + 1}. {s.label}
              {i < STEPS.length - 1 ? <span aria-hidden="true"> ›</span> : null}
            </li>
          ))}
        </ol>

        {step === "measure" ? (
          <div className="flex flex-col gap-3">
            <p className="m-0 text-stone-200">
              Onyx Studio will stop your AI for a few minutes, run Basalt&apos;s own community speed test on your current model, and start your AI again. Don&apos;t use the PC for anything heavy meanwhile.
            </p>
            <label htmlFor="bench-name" className="text-[13px] text-text-secondary">
              The name shown next to your result (one name, no spaces)
            </label>
            <input
              id="bench-name"
              value={name}
              disabled={measuring}
              maxLength={60}
              onChange={(e) => setName(e.target.value)}
              placeholder="For example: MyName"
              className="min-h-10 rounded-lg border border-stone-800 bg-stone-850 px-3.5 text-stone-50"
            />
            {nameProblem ? <p className="m-0 text-[13px] text-ember-300">{nameProblem}</p> : null}
            {measuring ? (
              <div className="flex flex-col gap-2" role="status">
                <Progress value={null} label="Measuring your speed" />
                <span className="text-[13px] text-stone-200">{message}</span>
              </div>
            ) : null}
            {refused ? (
              <div role="alert" className="flex flex-col gap-1 rounded-lg border border-error/60 p-3">
                <span className="font-semibold text-error">Basalt didn&apos;t take a result</span>
                <span className="text-stone-200">Basalt says: {refused}</span>
              </div>
            ) : null}
            {measure.isError ? (
              <p role="alert" className="m-0 text-error">
                {toShownError(measure.error).message}
              </p>
            ) : null}
          </div>
        ) : null}

        {step === "review" && entry ? (
          <div className="flex flex-col gap-3">
            <dl aria-label="Your speeds" className="m-0 grid grid-cols-3 gap-3 text-center">
              {[
                ["Writing", entry.decodeTps, "tokens/s"],
                ["Reading 16K", entry.prefill16kTps, "tokens/s"],
                ["Reading 64K", entry.prefill64kTps, "tokens/s"],
              ].map(([label, value, unit]) => (
                <div key={label as string} className="flex flex-col rounded-lg bg-stone-850 p-2.5">
                  <dt className="text-xs text-text-secondary">{label}</dt>
                  <dd className="m-0 text-xl font-bold text-ember-300">{Math.round(value as number).toLocaleString("en-US")}</dd>
                  <span className="text-xs text-text-secondary">{unit}</span>
                </div>
              ))}
            </dl>
            <label htmlFor="bench-notes" className="text-[13px] text-text-secondary">
              A note for others (optional, up to {MAX_NOTES} characters)
            </label>
            <textarea
              id="bench-notes"
              value={notes}
              rows={2}
              onChange={(e) => setNotes(e.target.value.replace(/[\r\n]+/g, " "))}
              className="rounded-lg border border-stone-800 bg-stone-850 p-3 text-stone-50"
              placeholder="For example: stock clocks, quiet fan profile"
            />
            <span className={notes.length > MAX_NOTES ? "text-[13px] text-error" : "text-xs text-text-secondary"}>
              {notes.length} / {MAX_NOTES}
            </span>
            <div className="flex flex-col gap-1.5">
              <span className="font-semibold text-stone-50">This becomes public</span>
              <ul aria-label="What is public" className="m-0 flex list-disc flex-col gap-0.5 pl-5 text-[13px] text-stone-200">
                {publicList(entry).map((t) => (
                  <li key={t}>{t}</li>
                ))}
              </ul>
              <span className="text-xs text-text-secondary">Your name isn&apos;t verified, and nothing else about you or your PC is included.</span>
            </div>
            <button type="button" aria-expanded={showExact} onClick={() => setShowExact(!showExact)} className="min-h-9 cursor-pointer self-start border-0 bg-transparent p-0 text-ember-400">
              {showExact ? "Hide the exact entry" : "Show the exact entry"}
            </button>
            {showExact ? (
              <pre aria-label="The exact entry" className="m-0 max-h-56 overflow-auto rounded-lg bg-stone-950 p-3 text-xs text-stone-200">
                {share.data?.contents ?? "Preparing…"}
              </pre>
            ) : null}
            {share.isError ? (
              <p role="alert" className="m-0 text-error">
                {toShownError(share.error).message}
              </p>
            ) : null}
          </div>
        ) : null}

        {step === "share" && entry && share.data ? (
          <div className="flex flex-col gap-3">
            <p className="m-0 text-stone-200">
              Press <strong>Copy and open GitHub</strong>. Your entry is copied, and GitHub opens on a page with the file name <code>{share.data.fileName}</code> and its contents already filled in.
            </p>
            <ol className="m-0 flex list-decimal flex-col gap-1 pl-5 text-[13px] text-stone-200">
              <li>Sign in to GitHub if it asks (a free account is enough).</li>
              <li>Press &ldquo;Commit changes…&rdquo;, then &ldquo;Propose changes&rdquo;.</li>
              <li>Basalt&apos;s maintainers check it and add it to the list.</li>
            </ol>
            <p className="m-0 text-xs text-text-secondary">
              It goes to <code>{share.data.path}</code> in the Basalt community repository. If the page opens empty, paste the copied entry into it.
            </p>
            {copied ? (
              <p role="status" className="m-0 inline-flex items-center gap-1.5 text-ok">
                <Check size={14} aria-hidden="true" /> Entry copied to your clipboard.
              </p>
            ) : null}
          </div>
        ) : null}
      </Dialog>
      {linkDialog}
    </>
  );
}
