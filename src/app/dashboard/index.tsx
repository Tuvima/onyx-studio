import { useEffect, useState, type ReactNode } from "react";
import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query";
import { Link } from "react-router";
import { Activity, Copy, Gauge, MemoryStick, Play, RotateCw, Square } from "lucide-react";
import { Button, Card, EmptyState, ErrorState, Progress, cx, formatBytes, toShownError, useModelDirectory } from "../../components";
import { getBasaltConfig, getHardwareReport, getMetrics, getServerStatus, getSpeedHistory, onServerStatus, runSpeedTest, startServer, stopServer } from "../../lib/api";
import type { GpuLive, HardwareReport, Metrics, ServerStatus, SpeedResult } from "../../lib/api";
import { aliasFrom, baseUrlFor, curlExample, describeState, formatContextShare, formatMib, formatRate, formatSeconds, formatTokensPerSecond, sharePercent, speedTestBlocker, vramSplit, wordsNote, wordsPerSecondNote } from "./format";
import { useStreamStore } from "../chat/streamStore";
import { BasaltUpdateBanner } from "./BasaltUpdate";
import { AutoTuneCard } from "./AutoTune";
import { ShareSpeedCard } from "./ShareSpeed";
import { usePageVisible } from "./usePageVisible";

/** Metrics refresh every 1.5 s, and only while the window is visible. */
const METRICS_MS = 1500;
/** Server status refresh while the dashboard is open (the sidebar reads the same entry). */
const STATUS_MS = 4000;

const LIVE_STATES: ServerStatus["state"][] = ["running", "external"];

export function DashboardPage() {
  const visible = usePageVisible();
  const queryClient = useQueryClient();
  const directory = useModelDirectory();

  const status = useQuery({
    queryKey: ["server-status"],
    queryFn: getServerStatus,
    refetchInterval: visible ? STATUS_MS : false,
  });
  const s = status.data;
  const live = s !== undefined && LIVE_STATES.includes(s.state);

  const metrics = useQuery({
    queryKey: ["metrics"],
    queryFn: getMetrics,
    enabled: live,
    refetchInterval: visible ? METRICS_MS : false,
  });
  const hardware = useQuery({ queryKey: ["hardware"], queryFn: () => getHardwareReport(), staleTime: 60_000 });
  const config = useQuery({ queryKey: ["basalt-config"], queryFn: () => getBasaltConfig(), enabled: live });

  // Pushed status changes update the same cache entry the sidebar reads.
  useEffect(() => {
    let off: (() => void) | undefined;
    let cancelled = false;
    void onServerStatus((next) => queryClient.setQueryData(["server-status"], next)).then((unsub) => {
      if (cancelled) unsub();
      else off = unsub;
    });
    return () => {
      cancelled = true;
      off?.();
    };
  }, [queryClient]);

  const start = useMutation({
    mutationFn: () => startServer(),
    onSuccess: (next) => queryClient.setQueryData(["server-status"], next),
  });
  const stop = useMutation({
    mutationFn: () => stopServer(),
    onSuccess: () => queryClient.invalidateQueries({ queryKey: ["server-status"] }),
  });
  const restart = useMutation({
    mutationFn: async () => {
      await stopServer();
      return startServer();
    },
    onSuccess: (next) => queryClient.setQueryData(["server-status"], next),
  });
  const speedHistory = useQuery({ queryKey: ["speed-history"], queryFn: getSpeedHistory });
  const speedTest = useMutation({
    mutationFn: () => runSpeedTest(),
    onSuccess: () => queryClient.invalidateQueries({ queryKey: ["speed-history"] }),
  });
  const replyStreaming = useStreamStore((st) => Object.values(st.streams).some((x) => !x.done)) || metrics.data?.state === "generating";
  const speedBlocker = speedTest.isPending ? "A speed test is running." : speedTestBlocker(s?.state, replyStreaming);
  const busy = start.isPending || stop.isPending || restart.isPending;
  const starting = s?.state === "starting" || start.isPending || restart.isPending;

  const modelName = directory.describe({ provider: "local", model: s?.model ?? "" }).name;
  const actionError = start.error ?? stop.error ?? restart.error;

  return (
    <section className="flex flex-col gap-5 p-5 md:p-7">
      <header className="flex flex-wrap items-center justify-between gap-4">
        <div className="flex flex-col gap-1.5">
          <h1 className="m-0 text-[28px] font-semibold leading-tight text-stone-50">Dashboard</h1>
          <p className="m-0 text-text-secondary">{s ? `${modelName} on this PC · ${describeState(s.state)}` : "Checking your AI…"}</p>
        </div>
        {s ? (
          <ServerButtons
            state={s.state}
            busy={busy}
            onStart={() => start.mutate()}
            onStop={() => stop.mutate()}
            onRestart={() => restart.mutate()}
            speedTest={{ pending: speedTest.isPending, blocker: speedBlocker, onRun: () => speedTest.mutate() }}
          />
        ) : null}
      </header>
      {speedTest.isError ? <ShownError error={speedTest.error} onRetry={() => speedTest.mutate()} /> : null}
      {live || (speedHistory.data && speedHistory.data.length > 0) ? <SpeedTests result={speedTest.data} history={speedHistory.data ?? []} directory={directory} /> : null}

      <AutoTuneCard />
      <ShareSpeedCard />

      <BasaltUpdateBanner />

      {status.isError ? <ShownError error={status.error} onRetry={() => void status.refetch()} /> : null}
      {actionError ? (
        <ShownError
          error={actionError}
          onRetry={() => {
            start.reset();
            stop.reset();
            restart.reset();
            void status.refetch();
          }}
        />
      ) : null}

      {s?.state === "crashed" ? (
        <ErrorState
          message={s.message ?? "Your AI stopped unexpectedly."}
          fixLabel="Start the AI"
          onFix={() => start.mutate()}
          details={s.lastLines.length > 0 ? s.lastLines.join("\n") : null}
        />
      ) : null}

      {starting ? (
        <div className="flex flex-col gap-3 rounded-xl border border-stone-850 bg-stone-900 p-4">
          <Progress label={`Starting ${modelName}`} value={s?.percent ?? null} />
          <div className="flex flex-wrap items-center justify-between gap-3">
            <span className="text-text-secondary">
              {s?.percent !== null && s?.percent !== undefined ? `Loading the model… ${Math.round(s.percent)}%` : "Loading the model…"}
            </span>
            <Button size="sm" variant="ghost" onClick={() => stop.mutate()} disabled={stop.isPending}>
              Cancel
            </Button>
          </div>
        </div>
      ) : null}

      {live ? (
        <LiveNumbers metrics={metrics.data} loading={metrics.isPending} error={metrics.error} onRetry={() => void metrics.refetch()} />
      ) : s && s.state !== "crashed" && !starting ? (
        <EmptyState
          icon={<Activity size={28} aria-hidden="true" />}
          title="Your AI isn't running"
          description="Start it to see live speed, memory and placement numbers."
        />
      ) : null}

      {!s && status.isPending ? <p className="m-0 text-text-secondary">Loading…</p> : null}

      <div className="grid grid-cols-1 gap-4 lg:grid-cols-2">
        <ConnectApps status={s} alias={aliasFrom(config.data, s?.model ?? null)} live={live} />
        <MemoryCard hardware={hardware.data} error={hardware.error} onRetry={() => void hardware.refetch()} />
      </div>

      {s && s.lastLines.length > 0 && s.state !== "crashed" ? <LogCard lines={s.lastLines} /> : null}
    </section>
  );
}

export default DashboardPage;

/** Shows a caught API error as message + one fix button, with the technical detail behind "Show details". */
function ShownError({ error, onRetry }: { error: unknown; onRetry: () => void }) {
  const shown = toShownError(error);
  return <ErrorState message={shown.message} details={shown.details} fixLabel="Try again" onFix={onRetry} />;
}

interface SpeedTestButton {
  pending: boolean;
  /** Why the button is off (shown next to it), or null when it can run. */
  blocker: string | null;
  onRun: () => void;
}

function ServerButtons(props: { state: ServerStatus["state"]; busy: boolean; onStart: () => void; onStop: () => void; onRestart: () => void; speedTest: SpeedTestButton }) {
  const { state, busy, onStart, onStop, onRestart, speedTest } = props;
  if (state === "running" || state === "external") {
    return (
      <div className="flex flex-wrap items-center gap-2.5">
        <SpeedButton speedTest={speedTest} busy={busy} />
        <Button variant="ghost" leading={<RotateCw size={16} aria-hidden="true" />} onClick={onRestart} disabled={busy}>
          Restart
        </Button>
        <Button variant="primary" leading={<Square size={16} aria-hidden="true" />} onClick={onStop} disabled={busy}>
          Free the graphics card
        </Button>
      </div>
    );
  }
  if (state === "starting") return null;
  return (
    <div className="flex flex-wrap items-center gap-2.5">
      <SpeedButton speedTest={speedTest} busy={busy} />
      <Button variant="primary" leading={<Play size={16} aria-hidden="true" />} onClick={onStart} disabled={busy}>
        Start the AI
      </Button>
    </div>
  );
}

/** "Test my speed": off, with the reason written next to it, when the AI isn't running or a reply is streaming. */
function SpeedButton({ speedTest, busy }: { speedTest: SpeedTestButton; busy: boolean }) {
  return (
    <div className="flex flex-col items-start gap-1">
      <Button variant="ghost" leading={<Gauge size={16} aria-hidden="true" />} onClick={speedTest.onRun} disabled={speedTest.blocker !== null || busy} aria-describedby="speed-test-reason">
        {speedTest.pending ? "Testing…" : "Test my speed"}
      </Button>
      {speedTest.blocker !== null && !speedTest.pending ? (
        <span id="speed-test-reason" className="text-xs text-text-secondary">
          {speedTest.blocker}
        </span>
      ) : null}
    </div>
  );
}

function SpeedTests({ result, history, directory }: { result: SpeedResult | undefined; history: SpeedResult[]; directory: ReturnType<typeof useModelDirectory> }) {
  if (!result && history.length === 0) return null;
  const when = (iso: string) => new Date(iso).toLocaleString("en-US", { month: "short", day: "numeric", hour: "numeric", minute: "2-digit" });
  return (
    <section aria-labelledby="speed-tests-title" className="flex flex-col gap-3 rounded-xl border border-stone-850 bg-stone-900 p-5">
      <h2 id="speed-tests-title" className="m-0 text-base font-semibold text-stone-50">
        Speed tests
      </h2>
      {result ? (
        <p role="status" className="m-0 text-stone-50">
          <span className="text-[28px] font-bold leading-none text-ember-300">{Math.round(result.tokensPerSecond)}</span> <span className="text-text-secondary">tokens/s · {wordsNote(result.wordsPerSecond)}</span>
        </p>
      ) : null}
      {history.length > 0 ? (
        <ul className="m-0 flex list-none flex-col gap-1.5 p-0 text-[13px]" aria-label="Last speed tests">
          {history.map((h) => (
            <li key={h.date} className="flex flex-wrap items-center justify-between gap-x-4 gap-y-0.5 text-stone-200">
              <span>
                {when(h.date)} · {directory.describe({ provider: "local", model: h.model }).name} · {h.preset}
              </span>
              <span className="text-stone-50">{Math.round(h.tokensPerSecond)} tokens/s</span>
            </li>
          ))}
        </ul>
      ) : null}
      <p className="m-0 text-xs text-text-secondary">Sends one short fixed request to the model on this PC. Nothing leaves your computer.</p>
    </section>
  );
}

function LiveNumbers({ metrics, loading, error, onRetry }: { metrics: Metrics | undefined; loading: boolean; error: unknown; onRetry: () => void }) {
  if (error) return <ShownError error={error} onRetry={onRetry} />;
  if (loading || !metrics) return <p className="m-0 text-text-secondary">Reading live numbers…</p>;
  const vram = vramSplit(metrics);
  const shareOnGpu = sharePercent(metrics.expertsOnGpu, metrics.expertsTotal);
  const shareSpilled = sharePercent(metrics.expertsSpilled, metrics.expertsTotal);
  return (
    <div className="flex flex-col gap-4">
      <div className="grid grid-cols-1 gap-4 sm:grid-cols-2 xl:grid-cols-3">
        <Tile label="Speed, last reply">
          <span className="text-[40px] font-bold leading-none">
            <span className="text-ember-300">{formatTokensPerSecond(metrics.tokSLast)}</span>{" "}
            <span className="text-base font-medium text-text-secondary">tokens/s</span>
          </span>
          <span className="text-text-secondary">{wordsPerSecondNote(metrics.tokSLast)}</span>
          <span className="text-text-secondary">First word after {formatSeconds(metrics.ttftS)}</span>
        </Tile>
        <Tile label="Speed-up helper">
          <span className="text-[40px] font-bold leading-none text-stone-50">{formatRate(metrics.draftsAcceptRate)}</span>
          <span className="text-text-secondary">{metrics.draftsAcceptRate === null ? "No guesses yet" : "of its guesses were kept"}</span>
        </Tile>
        <Tile label="Conversation memory">
          <span className="text-[40px] font-bold leading-none text-stone-50">
            {formatContextShare(metrics.contextUsed, metrics.contextCapacity)} <span className="text-base font-medium text-text-secondary">used</span>
          </span>
          <span className="text-text-secondary">
            {metrics.contextUsed.toLocaleString("en-US")} of {metrics.contextCapacity.toLocaleString("en-US")} tokens
          </span>
        </Tile>
      </div>

      <div className="grid grid-cols-1 gap-4 lg:grid-cols-2">
        <section aria-labelledby="vram-title" className="flex flex-col gap-3 rounded-xl border border-stone-850 bg-stone-900 p-5">
          <h2 id="vram-title" className="m-0 text-base font-semibold text-stone-50">
            {(metrics.gpus?.length ?? 0) > 1 ? "Graphics cards memory" : "Graphics card memory"}
          </h2>
          <div aria-hidden="true" className="flex h-[22px] overflow-hidden rounded-md bg-stone-850">
            <span className="bg-ember-500" style={{ width: `${vram.usedPct}%` }} />
          </div>
          {(metrics.gpus?.length ?? 0) > 1 ? <PerCard cards={metrics.gpus ?? []} /> : null}
          <p className="m-0 text-text-secondary">
            {formatMib(metrics.vramUsedMib)} of {formatMib(metrics.vramTotalMib)} in use, {formatMib(vram.freeMib)} free. Closing games, browsers or recorders frees
            room for more of the model, which makes replies faster.
          </p>
        </section>

        <section aria-labelledby="experts-title" className="flex flex-col gap-3 rounded-xl border border-stone-850 bg-stone-900 p-5">
          <h2 id="experts-title" className="m-0 text-base font-semibold text-stone-50">
            Where the model's {metrics.expertsTotal.toLocaleString("en-US")} experts are
          </h2>
          <ExpertRow label="Graphics card (fastest)" count={metrics.expertsOnGpu} percent={shareOnGpu} barClass="bg-ember-500" />
          <ExpertRow label="Memory and SSD" count={metrics.expertsSpilled} percent={shareSpilled} barClass="bg-stone-600" />
          <p className="m-0 text-text-secondary">
            Experts are parts of the model that each handle certain topics. Onyx Studio keeps the ones your chats use most on the graphics card and moves them as you talk.
          </p>
        </section>
      </div>
    </div>
  );
}

function Tile({ label, children }: { label: string; children: ReactNode }) {
  return (
    <div className="flex flex-col gap-3 rounded-xl border border-stone-850 bg-stone-900 p-5">
      <span className="text-text-secondary">{label}</span>
      {children}
    </div>
  );
}

function ExpertRow({ label, count, percent, barClass }: { label: string; count: number; percent: number; barClass: string }) {
  return (
    <div className="flex flex-col gap-1">
      <div className="flex justify-between gap-3">
        <span className="text-stone-200">{label}</span>
        <span className="text-stone-50">
          {count.toLocaleString("en-US")} · {percent}%
        </span>
      </div>
      <div aria-hidden="true" className="h-2 overflow-hidden rounded-full bg-stone-850">
        <div className={cx("h-full rounded-full", barClass)} style={{ width: `${percent}%` }} />
      </div>
    </div>
  );
}

function ConnectApps({ status, alias, live }: { status: ServerStatus | undefined; alias: string | null; live: boolean }) {
  const [copied, setCopied] = useState<"url" | "curl" | null>(null);
  const url = live && alias !== null ? baseUrlFor(status?.port ?? null) : null;

  async function copy(text: string, which: "url" | "curl") {
    try {
      await navigator.clipboard.writeText(text);
      setCopied(which);
      window.setTimeout(() => setCopied(null), 1500);
    } catch {
      setCopied(null);
    }
  }

  return (
    <Card title="Connect other apps" description="Tools such as Claude Code, Cursor or your own apps can use the model on this PC. Point them at this address.">
      {url !== null && alias !== null ? (
        <>
          <div className="flex flex-wrap items-center gap-2">
            <code className="break-all rounded-md bg-stone-950 px-2.5 py-1.5 text-stone-50">{url}</code>
            <Button size="sm" variant="ghost" iconOnly aria-label="Copy base URL" onClick={() => void copy(url, "url")}>
              <Copy size={14} aria-hidden="true" />
            </Button>
            {copied === "url" ? <span className="text-xs text-ok">Copied</span> : null}
          </div>
          <p className="m-0 text-text-secondary">
            Model name: <code className="text-stone-50">{alias}</code>
          </p>
          <div className="flex items-start gap-2">
            <pre className="m-0 min-w-0 flex-1 overflow-x-auto whitespace-pre rounded-md bg-stone-950 p-3 text-xs text-stone-200">{curlExample(url, alias)}</pre>
            <Button size="sm" variant="ghost" iconOnly aria-label="Copy curl example" onClick={() => void copy(curlExample(url, alias), "curl")}>
              <Copy size={14} aria-hidden="true" />
            </Button>
          </div>
          {copied === "curl" ? <span className="text-xs text-ok">Copied</span> : null}
        </>
      ) : (
        <p className="m-0 text-text-secondary">Start the AI to see its address and an example.</p>
      )}
    </Card>
  );
}

function MemoryCard({ hardware, error, onRetry }: { hardware: HardwareReport | undefined; error: unknown; onRetry: () => void }) {
  if (error) {
    return (
      <Card title="This PC's memory">
        <ShownError error={error} onRetry={onRetry} />
      </Card>
    );
  }
  if (!hardware) {
    return (
      <Card title="This PC's memory">
        <p className="m-0 text-text-secondary">Checking memory…</p>
      </Card>
    );
  }
  const total = hardware.ram.totalBytes;
  const used = Math.max(0, total - hardware.ram.availableBytes);
  const pct = sharePercent(used, total);
  return (
    <Card title="This PC's memory">
      <div aria-hidden="true" className="h-3 overflow-hidden rounded-full bg-stone-850">
        <div className="h-full rounded-full bg-ember-300" style={{ width: `${pct}%` }} />
      </div>
      <div className="flex flex-wrap items-center justify-between gap-3">
        <span className="text-stone-200">
          {formatBytes(used)} of {formatBytes(total)} in use
        </span>
        <Link to="/settings" className="inline-flex min-h-8 items-center gap-1.5 text-ember-400 hover:text-ember-300">
          <MemoryStick size={14} aria-hidden="true" />
          Memory settings
        </Link>
      </div>
    </Card>
  );
}

function LogCard({ lines }: { lines: string[] }) {
  return (
    <details className="rounded-xl border border-stone-850 bg-stone-900 p-4">
      <summary className="cursor-pointer text-stone-200">Show details: last lines from Basalt</summary>
      <pre className="m-0 mt-3 max-h-64 overflow-auto whitespace-pre-wrap rounded-md bg-stone-950 p-3 text-xs text-text-secondary">{lines.join("\n")}</pre>
    </details>
  );
}

/** One row per graphics card: memory in use and how busy it is (only when this PC has several cards). */
export function PerCard({ cards }: { cards: GpuLive[] }) {
  return (
    <ul aria-label="Each graphics card" className="m-0 flex list-none flex-col gap-2.5 p-0">
      {cards.map((c) => {
        const pct = c.vramTotalMib > 0 ? Math.min(100, Math.round((c.vramUsedMib / c.vramTotalMib) * 100)) : 0;
        return (
          <li key={c.index} className="flex flex-col gap-1">
            <span className="text-stone-50">
              Card {c.index + 1}
              {c.name ? `: ${c.name}` : ""}
            </span>
            <div aria-hidden="true" className="flex h-2.5 overflow-hidden rounded-md bg-stone-850">
              <span className="bg-ember-500" style={{ width: `${pct}%` }} />
            </div>
            <span className="text-[13px] text-text-secondary">
              {formatMib(c.vramUsedMib)} of {formatMib(c.vramTotalMib)} in use
              {c.utilPercent === null ? "" : `, ${Math.round(c.utilPercent)}% busy`}
            </span>
          </li>
        );
      })}
    </ul>
  );
}
