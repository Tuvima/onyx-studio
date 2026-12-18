import type { ReactNode } from "react";
import { Link, useSearchParams } from "react-router";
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
  { id: "phone", label: "This phone" },
  { id: "general", label: "General" },
  { id: "instructions", label: "Instructions" },
  { id: "tools", label: "Tools" },
  { id: "connect", label: "Connect an app" },
  { id: "sources", label: "Model sources" },
  { id: "power", label: "When it runs" },
  { id: "cloud", label: "Cloud models" },
  { id: "devices", label: "Devices" },
  { id: "computer", label: "This computer" },
  { id: "manage", label: "Manage this PC" },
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

/** Settings area (route `/settings`). Sub-navigation lives in `?tab=<general|instructions|sources|power|cloud|devices|computer>`. */
export function SettingsPage() {
  const [params] = useSearchParams();
  const tab = tabFromParam(params.get("tab"));
  const label = SETTINGS_TABS.find((t) => t.id === tab)?.label ?? "General";
  const first = visibleTabs()[0].id;

  return (
    <section className="flex flex-col gap-5 p-5 md:p-7">
      <header className="flex flex-col gap-1.5">
        {tab !== first ? <span className="text-[13px] text-text-secondary">Settings</span> : null}
        <h1 className="m-0 text-[28px] font-semibold leading-tight text-stone-50">{tab === first ? "Settings" : label}</h1>
      </header>
      <nav aria-label="Settings sections" className="-mx-1 flex gap-1 overflow-x-auto px-1 pb-1">
        {visibleTabs().map((t) => (
          <Link
            key={t.id}
            to={`/settings?tab=${t.id}`}
            replace
            aria-current={t.id === tab ? "page" : undefined}
            className={cx(
              "inline-flex min-h-10 shrink-0 items-center rounded-lg px-3.5 no-underline",
              t.id === tab ? "bg-stone-850 font-semibold text-stone-50" : "text-stone-200 hover:bg-stone-900",
            )}
          >
            {t.label}
          </Link>
        ))}
      </nav>
      <div>{PANELS[tab]()}</div>
    </section>
  );
}
