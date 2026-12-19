import type { ReactNode } from "react";
import { Link, useSearchParams } from "react-router";
import { ChevronLeft, ChevronRight } from "lucide-react";
import { getTransportMode, isMobile } from "../../lib/api";
import { cx } from "../../components";
import { CloudTab } from "./CloudTab";
import { ComputerTab } from "./ComputerTab";
import { ConnectTab } from "./ConnectTab";
import { DevicesTab } from "./DevicesTab";
import { GeneralTab } from "./GeneralTab";
import { InstructionsTab } from "./InstructionsTab";
import { ManageTab } from "./ManageTab";
import { PhoneTab } from "./PhoneTab";
import { PowerTab } from "./PowerTab";
import { SourcesTab } from "./SourcesTab";
import { ToolsTab } from "./ToolsTab";

export const SETTINGS_TABS = [
  { id: "phone", label: "This phone", group: "This phone", about: "The PC this phone uses, and the name it goes by." },
  { id: "general", label: "General", group: "This app", about: "How your AI runs on this PC, and app updates." },
  { id: "instructions", label: "Instructions", group: "This app", about: "Standing directions you can apply to any chat." },
  { id: "tools", label: "Tools", group: "This app", about: "What the AI may ask to do for you, such as work out a sum or read a folder." },
  { id: "connect", label: "Connect an app", group: "This app", about: "Let coding apps and other programs use the AI on this PC." },
  { id: "sources", label: "Where models come from", group: "Models", about: "Where Onyx Studio looks for models, and where it keeps them." },
  { id: "power", label: "When it runs", group: "Models", about: "When your AI starts, sleeps and wakes." },
  { id: "cloud", label: "Cloud models", group: "Models", about: "Optional paid models from other companies. Chats with them leave this PC." },
  { id: "devices", label: "Devices", group: "This computer", about: "Phones and other computers that may use this PC." },
  { id: "computer", label: "Engine and folders", group: "This computer", about: "The engine that runs your models, and where things are kept." },
  { id: "manage", label: "Manage this PC", group: "This computer", about: "Change the host PC from here, if it allows it." },
] as const;

export type SettingsTabId = (typeof SETTINGS_TABS)[number]["id"];

/** What a phone can change on its own: the PC it uses and its name, and its own cloud keys. Everything else is on the PC. */
const PHONE_TABS: SettingsTabId[] = ["phone", "instructions", "cloud", "manage"];

/** The tabs this device shows (a phone shows only its own). */
export function visibleTabs(phone: boolean = isMobile()) {
  // Tools and Connect an app belong to the PC that runs the AI, so a device that uses another PC doesn't show them.
  const here = getTransportMode() === "local";
  // "Manage this PC" is for a device that uses another PC (the host decides whether it may).
  return SETTINGS_TABS.filter((t) => t.id !== "manage" || !here).filter((t) => (phone ? PHONE_TABS.includes(t.id) : t.id !== "phone" && (here || (t.id !== "tools" && t.id !== "connect"))));
}

/** The tab named in `?tab=`, or the first one (General, or This phone on a phone) when it is missing or unknown. */
export function tabFromParam(param: string | null, phone: boolean = isMobile()): SettingsTabId {
  const tabs = visibleTabs(phone);
  return tabs.find((t) => t.id === param)?.id ?? tabs[0].id;
}

const PANELS: Record<SettingsTabId, () => ReactNode> = {
  phone: () => <PhoneTab />,
  general: () => <GeneralTab />,
  instructions: () => <InstructionsTab />,
  tools: () => <ToolsTab />,
  connect: () => <ConnectTab />,
  sources: () => <SourcesTab />,
  power: () => <PowerTab />,
  cloud: () => <CloudTab />,
  devices: () => <DevicesTab />,
  computer: () => <ComputerTab />,
  manage: () => <ManageTab />,
};

/** Settings area (route `/settings`). Sections down the left; `?tab=<id>` picks one. On a narrow screen the sections are a list page you tap into. */
export function SettingsPage() {
  const [params] = useSearchParams();
  const tab = tabFromParam(params.get("tab"));
  const chosen = visibleTabs().some((t) => t.id === params.get("tab"));
  const current = SETTINGS_TABS.find((t) => t.id === tab) ?? SETTINGS_TABS[1];
  const groups = visibleTabs().reduce<Array<{ name: string; tabs: Array<(typeof SETTINGS_TABS)[number]> }>>((all, t) => {
    const last = all[all.length - 1];
    if (last && last.name === t.group) last.tabs.push(t);
    else all.push({ name: t.group, tabs: [t] });
    return all;
  }, []);

  return (
    <div className="flex min-h-full flex-col min-[900px]:flex-row">
      <nav aria-label="Settings sections" className={cx("shrink-0 flex-col gap-px p-3 min-[900px]:flex min-[900px]:w-[210px] min-[900px]:border-r min-[900px]:border-stone-850 min-[900px]:px-2 min-[900px]:py-3.5", chosen ? "hidden" : "flex")}>
        <h2 className="m-0 px-2.5 pb-2 text-xl font-bold text-stone-50 min-[900px]:sr-only">Settings</h2>
        {groups.map((g) => (
          <div key={g.name} role="group" aria-label={g.name} className="flex flex-col gap-px">
            <span className="px-2.5 pb-1 pt-3 text-[11px] font-semibold text-text-secondary">{g.name}</span>
            {g.tabs.map((t) => (
              <Link
                key={t.id}
                to={`/settings?tab=${t.id}`}
                replace
                aria-current={t.id === tab ? "page" : undefined}
                className={cx(
                  "flex min-h-12 items-center justify-between rounded-[7px] px-2.5 text-[13px] no-underline min-[900px]:min-h-[30px]",
                  t.id === tab ? "text-stone-50 min-[900px]:bg-stone-800" : "text-stone-200 hover:bg-stone-850/60 hover:text-stone-200",
                )}
              >
                {t.label}
                <ChevronRight size={16} aria-hidden="true" className="text-text-secondary min-[900px]:hidden" />
              </Link>
            ))}
          </div>
        ))}
      </nav>
      <section className={cx("min-w-0 max-w-[820px] flex-1 flex-col gap-4 px-5 py-5 min-[900px]:flex min-[900px]:px-8 min-[900px]:py-6", chosen ? "flex" : "hidden")}>
        <Link to="/settings" replace className="inline-flex min-h-10 items-center gap-1 self-start text-[13px] text-text-secondary no-underline hover:text-stone-50 min-[900px]:hidden">
          <ChevronLeft size={16} aria-hidden="true" />
          Settings
        </Link>
        <header className="flex flex-col gap-1">
          <h1 className="m-0 text-xl font-bold leading-tight text-stone-50">{current.label}</h1>
          <p className="m-0 text-xs text-text-secondary">{current.about}</p>
        </header>
        <div>{PANELS[tab]()}</div>
      </section>
    </div>
  );
}
