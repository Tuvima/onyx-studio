import { useEffect, useState } from "react";
import { Link, NavLink, useLocation, useMatch, useNavigate } from "react-router";
import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query";
import { BarChart3, Box, Folder, MessageCircle, Plus, Settings as SettingsIcon, PanelLeft } from "lucide-react";
import { getMetrics, getServerStatus, getTransportMode, listChats, listProjects, onServerStatus, saveProject, startServer } from "../lib/api";
import type { ChatSummary, Project } from "../lib/api";
import { Button } from "./Button";
import { Dialog } from "./Dialog";
import { DownloadsIndicator } from "./Downloads";
import { ChatSearchBox, ChatSearchResults } from "./ChatSearch";
import { ErrorState } from "./ErrorState";
import { cx } from "./cx";
import { toShownError } from "./toError";
import { useModelDirectory } from "./useModelDirectory";
import { UpdateNotice } from "./UpdateNotice";

/** The main screens. Other screen packets add their routes under these. */
export const navItems = [
  { to: "/chat", label: "Chat", Icon: MessageCircle },
  { to: "/models", label: "Models", Icon: Box },
  { to: "/dashboard", label: "Dashboard", Icon: BarChart3 },
  { to: "/settings", label: "Settings", Icon: SettingsIcon },
] as const;

/**
 * Main navigation. A sidebar from 768 px wide (logo, nav, Projects with their chats, Other chats,
 * running model status); below that, a top bar with the nav and a button that opens the chat lists.
 */
export function Sidebar() {
  const location = useLocation();
  const [listsOpen, setListsOpen] = useState(false);
  const [newProject, setNewProject] = useState(false);

  // Close the mobile list after moving somewhere.
  useEffect(() => setListsOpen(false), [location.pathname, location.search]);

  return (
    <nav
      aria-label="Main"
      className="flex shrink-0 flex-col gap-3 border-b border-stone-850 bg-stone-900 p-3 md:h-full md:w-60 md:gap-4 md:overflow-y-auto md:border-r md:border-b-0 md:px-3.5 md:py-5"
    >
      <div className="flex items-center justify-between">
        <img src="/brand/onyx-studio-wordmark-on-dark.svg" alt="Onyx Studio" className="h-6 w-auto self-start md:mx-2" />
        <Button variant="secondary" size="sm" iconOnly className="md:hidden" aria-label="Chats and projects" aria-expanded={listsOpen} onClick={() => setListsOpen(!listsOpen)}>
          <PanelLeft size={16} aria-hidden="true" />
        </Button>
      </div>
      <ul className="m-0 flex list-none flex-row gap-1 p-0 md:flex-col md:gap-0.5">
        {navItems.map(({ to, label, Icon }) => (
          <li key={to} className="flex-1 md:flex-none">
            <NavLink
              to={to}
              className={({ isActive }) =>
                cx(
                  "flex min-h-10 items-center justify-center gap-2.5 rounded-lg px-2.5 no-underline md:justify-start",
                  isActive ? "bg-stone-850 font-semibold text-stone-50 hover:text-stone-50" : "text-stone-200 hover:bg-stone-850/60 hover:text-stone-200",
                )
              }
            >
              {({ isActive }) => (
                <>
                  <Icon size={18} aria-hidden="true" className={cx("hidden md:block", isActive ? "text-ember-500" : "text-current")} />
                  {label}
                </>
              )}
            </NavLink>
          </li>
        ))}
      </ul>
      <DownloadsIndicator className="md:hidden" />
      <div className={cx("flex-col gap-4 md:flex md:flex-1", listsOpen ? "flex" : "hidden")}>
        <ChatLists onNewProject={() => setNewProject(true)} />
        <div className="mt-auto flex flex-col gap-3">
          <DownloadsIndicator className="max-md:hidden" />
          <RunningModel />
          <UpdateNotice />
        </div>
      </div>
      <NewProjectDialog open={newProject} onClose={() => setNewProject(false)} />
    </nav>
  );
}

export function ChatLists({ onNewProject }: { onNewProject: () => void }) {
  const projects = useQuery({ queryKey: ["projects"], queryFn: listProjects });
  const chats = useQuery({ queryKey: ["chats"], queryFn: listChats });
  const chatMatch = useMatch("/chat/:chatId");
  const projectMatch = useMatch("/projects/:projectId");
  const [search, setSearch] = useState("");

  const all = chats.data ?? [];
  const activeChat = all.find((c) => c.id === chatMatch?.params.chatId);
  const openProjectId = projectMatch?.params.projectId ?? activeChat?.projectId ?? null;
  const known = new Set((projects.data ?? []).map((p) => p.id));
  const others = all.filter((c) => !c.projectId || !known.has(c.projectId));

  if (search.trim() !== "") {
    return (
      <>
        <ChatSearchBox value={search} onChange={setSearch} />
        <ChatSearchResults query={search} />
      </>
    );
  }

  return (
    <>
      <ChatSearchBox value={search} onChange={setSearch} />
      <div className="flex flex-col gap-0.5">
        <span className="flex items-center justify-between pb-1.5 pl-2.5 pr-1 text-xs font-semibold text-text-secondary">
          Projects
          <Button variant="ghost" size="sm" iconOnly className="size-7 min-h-0 border-0" aria-label="New project" onClick={onNewProject}>
            <Plus size={16} aria-hidden="true" />
          </Button>
        </span>
        {projects.isError ? <ErrorState message={toShownError(projects.error).message} fixLabel="Try again" onFix={() => void projects.refetch()} /> : null}
        {projects.isLoading ? <span className="px-2.5 text-text-secondary">Loading…</span> : null}
        {projects.data && projects.data.length === 0 ? <span className="px-2.5 pb-1 text-[13px] text-text-secondary">Projects keep related chats, files and instructions together.</span> : null}
        {(projects.data ?? []).map((p) => (
          <ProjectItem key={p.id} project={p} chats={all.filter((c) => c.projectId === p.id)} open={openProjectId === p.id} activeChatId={chatMatch?.params.chatId} current={projectMatch?.params.projectId === p.id} />
        ))}
      </div>
      <div className="flex flex-col gap-0.5">
        <span className="px-2.5 pb-1.5 text-xs font-semibold text-text-secondary">Other chats</span>
        {chats.isError ? <ErrorState message={toShownError(chats.error).message} fixLabel="Try again" onFix={() => void chats.refetch()} /> : null}
        {chats.isLoading ? <span className="px-2.5 text-text-secondary">Loading…</span> : null}
        {chats.data && others.length === 0 ? <span className="px-2.5 text-[13px] text-text-secondary">No chats yet. Start one with Chat.</span> : null}
        {others.map((c) => (
          <Link
            key={c.id}
            to={`/chat/${c.id}`}
            aria-current={chatMatch?.params.chatId === c.id ? "page" : undefined}
            className={cx("flex min-h-9 items-center rounded-lg px-2.5 no-underline hover:text-stone-200", chatMatch?.params.chatId === c.id ? "bg-stone-850 text-stone-50" : "text-stone-200 hover:bg-stone-850/60")}
          >
            <span className="truncate">{c.title || "New chat"}</span>
          </Link>
        ))}
      </div>
    </>
  );
}

function ProjectItem({ project, chats, open, activeChatId, current }: { project: Project; chats: ChatSummary[]; open: boolean; activeChatId?: string; current: boolean }) {
  return (
    <>
      <Link
        to={`/projects/${project.id}`}
        aria-current={current ? "page" : undefined}
        className={cx("flex min-h-9 items-center gap-2.5 rounded-lg px-2.5 no-underline hover:text-stone-50", open ? "bg-stone-950 text-stone-50" : "text-stone-200 hover:bg-stone-850/60")}
      >
        <Folder size={16} aria-hidden="true" className={open ? "text-ember-500" : "text-current"} />
        <span className="flex-1 truncate">{project.name}</span>
        <span className="text-xs text-text-secondary">{chats.length}</span>
      </Link>
      {open && chats.length > 0 ? (
        <div className="ml-[22px] flex flex-col gap-0.5 border-l border-stone-800 pl-2">
          {chats.map((c) => (
            <Link
              key={c.id}
              to={`/chat/${c.id}`}
              aria-current={activeChatId === c.id ? "page" : undefined}
              className={cx("flex min-h-8 items-center rounded-md px-2 text-[13px] no-underline hover:text-stone-200", activeChatId === c.id ? "bg-stone-850 text-stone-50" : "text-stone-200 hover:bg-stone-850/60")}
            >
              <span className="truncate">{c.title || "New chat"}</span>
            </Link>
          ))}
        </div>
      ) : null}
    </>
  );
}

function RunningModel() {
  const queryClient = useQueryClient();
  const status = useQuery({ queryKey: ["server-status"], queryFn: getServerStatus, refetchInterval: 4000 });
  const running = status.data?.state === "running";
  const metrics = useQuery({ queryKey: ["metrics-sidebar"], queryFn: getMetrics, enabled: running, refetchInterval: 5000 });
  const directory = useModelDirectory();
  const start = useMutation({
    mutationFn: () => startServer(),
    onSuccess: (s) => queryClient.setQueryData(["server-status"], s),
  });

  useEffect(() => {
    let off: (() => void) | undefined;
    let cancelled = false;
    void onServerStatus((s) => queryClient.setQueryData(["server-status"], s)).then((unsub) => {
      if (cancelled) unsub();
      else off = unsub;
    });
    return () => {
      cancelled = true;
      off?.();
    };
  }, [queryClient]);

  const s = status.data;
  const where = getTransportMode() === "remote" ? "On your host PC" : "On this PC";
  const name = directory.describe({ provider: "local", model: s?.model ?? "" }).name;
  let title = "Checking your AI…";
  let note = "";
  let dot = "bg-stone-600";
  if (s) {
    switch (s.state) {
      case "running":
      case "external":
        title = `${name} running`;
        dot = "bg-ember-500";
        note = metrics.data?.tokSLast ? `${where} · ${Math.round(metrics.data.tokSLast)} tokens/s` : where;
        break;
      case "starting":
        title = `Starting ${name}…`;
        dot = "bg-ember-500";
        note = s.percent !== null ? `${Math.round(s.percent)}% loaded` : where;
        break;
      case "asleep":
        title = "Your AI is asleep";
        note = "It wakes up when you chat";
        break;
      case "crashed":
        title = "Your AI stopped";
        dot = "bg-error";
        note = s.message ?? "It stopped unexpectedly.";
        break;
      default:
        title = "Your AI is stopped";
        note = where;
    }
  }
  return (
    <div role="status" className="mt-auto flex flex-col gap-1 rounded-[10px] bg-stone-950 p-3">
      <span className="flex items-center gap-2 font-semibold text-stone-50">
        <span aria-hidden="true" className={cx("size-2 rounded-full", dot)} />
        {title}
      </span>
      {note ? <span className="text-xs text-text-secondary">{note}</span> : null}
      {s && (s.state === "stopped" || s.state === "crashed") && getTransportMode() === "local" ? (
        <Button size="sm" variant="secondary" className="mt-1 self-start" disabled={start.isPending} onClick={() => start.mutate()}>
          {s.state === "crashed" ? "Start it again" : "Start your AI"}
        </Button>
      ) : null}
      {start.isError ? <span className="text-xs text-error">{toShownError(start.error).message}</span> : null}
    </div>
  );
}

export function NewProjectDialog({ open, onClose }: { open: boolean; onClose: () => void }) {
  const navigate = useNavigate();
  const queryClient = useQueryClient();
  const [name, setName] = useState("");
  const create = useMutation({
    mutationFn: () => saveProject({ id: "", name: name.trim(), instructions: "", files: [], defaultModel: null, createdAt: "" }),
    onSuccess: async (project) => {
      await queryClient.invalidateQueries({ queryKey: ["projects"] });
      setName("");
      onClose();
      void navigate(`/projects/${project.id}`);
    },
  });
  const submit = () => name.trim() && create.mutate();
  return (
    <Dialog
      open={open}
      onClose={onClose}
      title="New project"
      description="A project keeps related chats, files and instructions together."
      footer={
        <>
          <Button variant="ghost" onClick={onClose}>
            Cancel
          </Button>
          <Button variant="primary" disabled={!name.trim() || create.isPending} onClick={submit}>
            Create project
          </Button>
        </>
      }
    >
      <form
        className="flex flex-col gap-1.5"
        onSubmit={(e) => {
          e.preventDefault();
          submit();
        }}
      >
        <label htmlFor="new-project-name" className="text-[13px] text-text-secondary">
          Project name
        </label>
        <input id="new-project-name" value={name} onChange={(e) => setName(e.target.value)} placeholder="Bike repair" className="min-h-10 rounded-lg border border-stone-700 bg-stone-950 px-3 text-stone-50" />
      </form>
      {create.isError ? <ErrorState message={toShownError(create.error).message} fixLabel="Try again" onFix={submit} /> : null}
    </Dialog>
  );
}
