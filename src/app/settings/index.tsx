import type { ReactNode } from "react";
import { Link, useSearchParams } from "react-router";
import { cx } from "../../components";
import { CloudTab } from "./CloudTab";
import { ComputerTab } from "./ComputerTab";
import { DevicesTab } from "./DevicesTab";
import { GeneralTab } from "./GeneralTab";
import { PowerTab } from "./PowerTab";
import { SourcesTab } from "./SourcesTab";

export const SETTINGS_TABS = [
  { id: "general", label: "General" },
  { id: "sources", label: "Model sources" },
  { id: "power", label: "When it runs" },
  { id: "cloud", label: "Cloud models" },
  { id: "devices", label: "Devices" },
  { id: "computer", label: "This computer" },
] as const;

export type SettingsTabId = (typeof SETTINGS_TABS)[number]["id"];

/** The tab named in `?tab=`, or General when it is missing or unknown. */
export function tabFromParam(param: string | null): SettingsTabId {
  return SETTINGS_TABS.find((t) => t.id === param)?.id ?? "general";
}

const PANELS: Record<SettingsTabId, () => ReactNode> = {
  general: () => <GeneralTab />,
  sources: () => <SourcesTab />,
  power: () => <PowerTab />,
  cloud: () => <CloudTab />,
  devices: () => <DevicesTab />,
  computer: () => <ComputerTab />,
};

/** Settings area (route `/settings`). Sub-navigation lives in `?tab=<general|sources|power|cloud|devices|computer>`. */
export function SettingsPage() {
  const [params] = useSearchParams();
  const tab = tabFromParam(params.get("tab"));
  const label = SETTINGS_TABS.find((t) => t.id === tab)?.label ?? "General";

  return (
    <section className="flex flex-col gap-5 p-5 md:p-7">
      <header className="flex flex-col gap-1.5">
        {tab !== "general" ? <span className="text-[13px] text-text-secondary">Settings</span> : null}
        <h1 className="m-0 text-[28px] font-semibold leading-tight text-stone-50">{tab === "general" ? "Settings" : label}</h1>
      </header>
      <nav aria-label="Settings sections" className="-mx-1 flex gap-1 overflow-x-auto px-1 pb-1">
        {SETTINGS_TABS.map((t) => (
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
