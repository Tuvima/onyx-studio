import { useEffect, useState, type ReactNode } from "react";
import { Link, NavLink, useLocation } from "react-router";
import { useQuery } from "@tanstack/react-query";
import { Box, MessageCircle, Menu as MenuIcon, Plus, Settings as SettingsIcon, X } from "lucide-react";
import { getPairedHost } from "../lib/api";
import { Button } from "./Button";
import { ChatLists, NewProjectDialog } from "./Sidebar";
import { cx } from "./cx";

/** The three screens on a phone. Dashboard detail is a compact card in Settings, not a tab. */
export const phoneTabs = [
  { to: "/chat", label: "Chat", Icon: MessageCircle },
  { to: "/models", label: "Models", Icon: Box },
  { to: "/settings", label: "Settings", Icon: SettingsIcon },
] as const;

/**
 * The phone layout: a slim top bar (chat list drawer, which PC you are using, new chat), the screen, and a
 * bottom tab bar. Safe-area insets keep it clear of notches and the home bar.
 */
export function PhoneShell({ children }: { children: ReactNode }) {
  const location = useLocation();
  const [drawer, setDrawer] = useState(false);
  const [newProject, setNewProject] = useState(false);
  const paired = useQuery({ queryKey: ["paired-host"], queryFn: getPairedHost });

  useEffect(() => setDrawer(false), [location.pathname, location.search]);
  useEffect(() => {
    if (!drawer) return;
    const onKey = (e: KeyboardEvent) => e.key === "Escape" && setDrawer(false);
    document.addEventListener("keydown", onKey);
    return () => document.removeEventListener("keydown", onKey);
  }, [drawer]);

  return (
    <div className="flex h-dvh flex-col bg-stone-950">
      <header className="flex shrink-0 items-center gap-2 border-b border-stone-850 bg-stone-900 px-2 pb-1.5 pt-[max(0.5rem,env(safe-area-inset-top))]">
        <Button variant="secondary" iconOnly aria-label="Chats and projects" aria-expanded={drawer} className="size-11" onClick={() => setDrawer(true)}>
          <MenuIcon size={20} aria-hidden="true" />
        </Button>
        <div className="flex min-w-0 flex-1 flex-col px-1">
          <img src="/brand/onyx-studio-wordmark-on-dark.svg" alt="Onyx Studio" className="h-4 w-auto self-start" />
          <span role="status" className="truncate text-xs text-text-secondary">
            {paired.data ? `On ${paired.data.hostName} · home network` : paired.isLoading ? "Checking…" : "Not connected to a PC"}
          </span>
        </div>
        <Link
          to="/chat"
          aria-label="New chat"
          className="inline-flex size-11 items-center justify-center rounded-lg bg-stone-850 text-stone-200 no-underline hover:bg-stone-800"
        >
          <Plus size={20} aria-hidden="true" />
        </Link>
      </header>

      <main className="min-h-0 min-w-0 flex-1 overflow-auto">{children}</main>

      <nav aria-label="Main" className="shrink-0 border-t border-stone-850 bg-stone-900 pb-[env(safe-area-inset-bottom)]">
        <ul className="m-0 flex list-none gap-1 p-1">
          {phoneTabs.map(({ to, label, Icon }) => (
            <li key={to} className="flex-1">
              <NavLink
                to={to}
                className={({ isActive }) =>
                  cx(
                    "flex min-h-12 flex-col items-center justify-center gap-0.5 rounded-lg text-[12px] no-underline",
                    isActive ? "bg-stone-850 font-semibold text-stone-50 hover:text-stone-50" : "text-stone-200 hover:text-stone-200",
                  )
                }
              >
                {({ isActive }) => (
                  <>
                    <Icon size={20} aria-hidden="true" className={isActive ? "text-ember-500" : "text-current"} />
                    {label}
                  </>
                )}
              </NavLink>
            </li>
          ))}
        </ul>
      </nav>

      {drawer ? (
        <div className="fixed inset-0 z-40 flex bg-black/60" onMouseDown={(e) => e.target === e.currentTarget && setDrawer(false)}>
          <aside
            role="dialog"
            aria-modal="true"
            aria-label="Chats and projects"
            className="flex h-full w-[85%] max-w-[340px] flex-col gap-4 overflow-y-auto border-r border-stone-850 bg-stone-900 p-3 pb-[max(0.75rem,env(safe-area-inset-bottom))] pt-[max(0.75rem,env(safe-area-inset-top))]"
          >
            <div className="flex items-center justify-between">
              <span className="px-1 text-base font-semibold text-stone-50">Chats and projects</span>
              <Button variant="secondary" iconOnly aria-label="Close" onClick={() => setDrawer(false)}>
                <X size={18} aria-hidden="true" />
              </Button>
            </div>
            <ChatLists onNewProject={() => setNewProject(true)} />
          </aside>
        </div>
      ) : null}
      <NewProjectDialog open={newProject} onClose={() => setNewProject(false)} />
    </div>
  );
}
