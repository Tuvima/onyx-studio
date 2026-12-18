import { useState } from "react";
import { useNavigate } from "react-router";
import { useQuery } from "@tanstack/react-query";
import { AlertTriangle, CheckCircle2, RefreshCw, XCircle } from "lucide-react";
import { getHardwareReport, setRole } from "../../lib/api";
import type { Check, HardwareReport, Role } from "../../lib/api";
import { Button, Card, ErrorState, Progress, toShownError } from "../../components";
import { SetupShell, Title, type StepProps } from "./SetupShell";

const STATUS = {
  ok: { Icon: CheckCircle2, color: "text-ok", word: "Great" },
  warn: { Icon: AlertTriangle, color: "text-ember-300", word: "OK" },
  fail: { Icon: XCircle, color: "text-error", word: "Needs attention" },
} as const;

const ROLE_CARD: Record<Role, { title: string; body: string }> = {
  host: { title: "Host", body: "This PC will run the AI models itself. Your other computers, and later your phone, can use them too once you pair them." },
  "limited-host": {
    title: "Host (smaller models)",
    body: "This PC can run smaller AI models itself. Your other computers, and later your phone, can use them too once you pair them.",
  },
  client: { title: "Client", body: "This computer will connect to a PC that runs the AI, or use cloud AI with your own key." },
};

function headline(r: HardwareReport): { title: string; sub: string } {
  const warns = r.checks.filter((c) => c.status === "warn").length;
  if (r.role === "client") {
    const kind = r.os.family === "macos" ? "Mac" : r.os.family === "windows" ? "PC" : "computer";
    return {
      title: `This ${kind} can't run AI models, but it can use them`,
      sub: "Running models needs an NVIDIA RTX 50-series graphics card. You can still chat, browse models and change settings by connecting to a PC that has one, or by using a cloud AI.",
    };
  }
  if (r.role === "limited-host") {
    return { title: "Your PC can run smaller AI models", sub: "Some things are below what we recommend, so we'll pick models and settings that suit this PC." };
  }
  return {
    title: "Your PC can run AI models",
    sub:
      warns > 0
        ? `Everything Onyx Studio needs is here. ${warns === 1 ? "One item is" : `${warns} items are`} below what we recommend, so we'll adjust the settings to suit ${warns === 1 ? "it" : "them"}. You don't need to do anything.`
        : "Everything Onyx Studio needs is here. You don't need to do anything.",
  };
}

function CheckRow({ check, last }: { check: Check; last: boolean }) {
  const s = STATUS[check.status];
  return (
    <li className={`flex items-center gap-4 px-5 py-4 ${last ? "" : "border-b border-stone-850"}`}>
      <s.Icon size={24} aria-hidden="true" className={`shrink-0 ${s.color}`} />
      <div className="flex min-w-0 flex-1 flex-col gap-0.5">
        <span className="font-semibold text-stone-50">{check.title}</span>
        <span className="text-text-secondary">{check.detail}</span>
        {check.fix ? <span className="text-stone-200">{check.fix}</span> : null}
      </div>
      <span className={`text-[13px] ${s.color}`}>{s.word}</span>
    </li>
  );
}

/** Step 2: check this PC and show its role. Clients branch to the Connect screen instead of steps 3 to 6. */
export function CheckPcStep({ save, go }: StepProps) {
  const navigate = useNavigate();
  const [details, setDetails] = useState(false);
  const [fail, setFail] = useState<ReturnType<typeof toShownError> | null>(null);
  const report = useQuery({ queryKey: ["hardware-report"], queryFn: () => getHardwareReport(), staleTime: 0 });
  const r = report.data;

  async function next() {
    if (!r) return;
    try {
      await setRole(r.role);
      if (r.role === "client") {
        await save({ step: 2 });
        navigate("/connect");
      } else {
        await save({ step: 3 });
        go(3);
      }
    } catch (e) {
      setFail(toShownError(e));
    }
  }

  const head = r ? headline(r) : null;
  return (
    <SetupShell
      step={2}
      footer={
        <>
          <Button variant="ghost" size="lg" onClick={() => go(1)}>
            Back
          </Button>
          <Button variant="primary" size="lg" disabled={!r} onClick={next}>
            Continue
          </Button>
        </>
      }
    >
      <section className="flex min-w-0 flex-[999_1_560px] flex-col gap-6">
        {report.isLoading ? (
          <>
            <Title sub="Looking at your graphics card, memory and drives. This takes a moment.">Checking this PC…</Title>
            <Progress label="Checking this PC" />
          </>
        ) : report.isError ? (
          <ErrorState message={toShownError(report.error).message} details={toShownError(report.error).details} fixLabel="Check again" onFix={() => void report.refetch()} />
        ) : r && head ? (
          <>
            <Title sub={head.sub}>{head.title}</Title>
            <ul className="m-0 flex list-none flex-col rounded-xl border border-stone-850 bg-stone-900 p-0">
              {r.checks.map((c, i) => (
                <CheckRow key={c.id} check={c} last={i === r.checks.length - 1} />
              ))}
            </ul>
            <div className="flex flex-wrap items-center gap-4">
              <button
                type="button"
                className="min-h-11 cursor-pointer border-0 bg-transparent py-2 text-text-secondary underline"
                aria-expanded={details}
                onClick={() => setDetails(!details)}
              >
                {details ? "Hide details" : "Show details"}
              </button>
              <Button variant="ghost" size="md" leading={<RefreshCw size={14} aria-hidden="true" />} disabled={report.isFetching} onClick={() => void report.refetch()}>
                {report.isFetching ? "Checking…" : "Re-check"}
              </Button>
            </div>
            {details ? (
              <pre className="m-0 overflow-auto whitespace-pre-wrap rounded-lg bg-stone-900 p-3 text-xs text-text-secondary">
                {[
                  `Operating system: ${r.os.name} ${r.os.version} (${r.os.arch})`,
                  `Processor: ${r.cpu.name}, ${r.cpu.cores} cores, ${r.cpu.threads} threads`,
                  ...r.gpus.map((g) => `Graphics card ${g.index}: ${g.name}, ${Math.round(g.vramMib / 1024)} GB, driver ${g.driver}, compute ${g.computeCap}`),
                  `Memory: ${Math.round(r.ram.totalBytes / 1024 ** 3)} GB total`,
                  `Role reason: ${r.roleReason}`,
                ].join("\n")}
              </pre>
            ) : null}
            {fail ? <ErrorState message={fail.message} details={fail.details} fixLabel={fail.fix ?? "Try again"} onFix={() => void next()} /> : null}
          </>
        ) : null}
      </section>
      <aside className="flex min-w-0 flex-[1_1_320px] flex-col gap-4">
        {r ? (
          <>
            <Card className="border-ember-500 !p-6">
              <span className="text-[13px] font-semibold text-ember-400">This PC&apos;s role</span>
              <h2 className="m-0 text-2xl font-semibold text-stone-50">{ROLE_CARD[r.role].title}</h2>
              <p className="m-0 leading-relaxed">{ROLE_CARD[r.role].body}</p>
              <p className="m-0 text-text-secondary">{r.roleReason}</p>
              <p className="m-0 leading-relaxed text-text-secondary">You can change this any time in Settings, under This computer.</p>
            </Card>
            <Card title="What happens next">
              <p className="m-0 leading-relaxed">
                {r.role === "client"
                  ? "Next you'll connect to a PC on your network, or add a cloud AI. Nothing is downloaded."
                  : "Next you'll choose where Onyx Studio, Basalt and your models go, then what you'd like to do. Nothing is downloaded until you say so."}
              </p>
            </Card>
          </>
        ) : null}
      </aside>
    </SetupShell>
  );
}
