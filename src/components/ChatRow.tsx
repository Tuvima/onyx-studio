import { useEffect, useRef, useState } from "react";
import { Link, useNavigate } from "react-router";
import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query";
import { FolderInput, MoreHorizontal, Pencil, Trash2 } from "lucide-react";
import { deleteChat, getChat, listProjects, saveChat, stopGeneration } from "../lib/api";
import type { ChatSummary } from "../lib/api";
import { Button } from "./Button";
import { Dialog } from "./Dialog";
import { ErrorState } from "./ErrorState";
import { Menu } from "./Menu";
import { cx } from "./cx";
import { toShownError } from "./toError";

/**
 * One chat in the sidebar: a link, and a ⋯ button (on hover or focus; always there on touch) with
 * Rename (in place), Move to project… and Delete (asks first).
 */
export function ChatRow({ chat, active, small }: { chat: ChatSummary; active: boolean; small?: boolean }) {
  const qc = useQueryClient();
  const navigate = useNavigate();
  const [renaming, setRenaming] = useState(false);
  const [name, setName] = useState(chat.title);
  const [moving, setMoving] = useState(false);
  const [deleting, setDeleting] = useState(false);
  const input = useRef<HTMLInputElement>(null);
  const label = chat.title || "New chat";

  useEffect(() => {
    if (renaming) input.current?.select();
  }, [renaming]);

  const change = useMutation({
    mutationFn: async (patch: { title?: string; projectId?: string | null }) => saveChat({ ...(await getChat(chat.id)), ...patch }),
    onSuccess: async (saved) => {
      await qc.invalidateQueries({ queryKey: ["chats"] });
      void qc.invalidateQueries({ queryKey: ["chat", saved.id] });
      setMoving(false);
    },
  });
  const remove = useMutation({
    mutationFn: async () => {
      await stopGeneration(chat.id).catch(() => undefined);
      return deleteChat(chat.id);
    },
    onSuccess: async () => {
      await qc.invalidateQueries({ queryKey: ["chats"] });
      setDeleting(false);
      if (active) void navigate("/chat", { replace: true });
    },
  });

  function finishRename(save: boolean) {
    setRenaming(false);
    const next = name.trim();
    if (save && next !== "" && next !== chat.title) change.mutate({ title: next });
  }

  const row = cx("group flex items-center rounded-lg pl-2.5 pr-1", small ? "min-h-8 text-[13px]" : "min-h-9", active ? "bg-stone-850 text-stone-50" : "text-stone-200 focus-within:bg-stone-850/60 hover:bg-stone-850/60");

  return (
    <div className={row}>
      {renaming ? (
        <input
          ref={input}
          aria-label={`Rename ${label}`}
          value={name}
          autoFocus
          maxLength={120}
          onChange={(e) => setName(e.target.value)}
          onBlur={() => finishRename(true)}
          onKeyDown={(e) => {
            if (e.key === "Enter") {
              e.preventDefault();
              finishRename(true);
            } else if (e.key === "Escape") {
              e.stopPropagation();
              finishRename(false);
            }
          }}
          className="my-1 h-7 min-w-0 flex-1 rounded-md border border-stone-700 bg-stone-950 px-2 text-[13px] text-stone-50"
        />
      ) : (
        <Link to={`/chat/${chat.id}`} aria-current={active ? "page" : undefined} className="flex min-h-[inherit] min-w-0 flex-1 items-center text-inherit no-underline hover:text-inherit">
          <span className="truncate">{label}</span>
        </Link>
      )}
      {renaming ? null : (
        <Menu
          align="right"
          ariaLabel={`Options for ${label}`}
          label={<MoreHorizontal size={15} aria-hidden="true" />}
          triggerClassName="size-7 border-0 shrink-0 bg-transparent px-0 text-text-secondary hover:bg-stone-800 hover:text-stone-50 opacity-0 group-hover:opacity-100 group-focus-within:opacity-100 focus-visible:opacity-100 aria-expanded:opacity-100 [@media(hover:none)]:opacity-100"
          menuClassName="min-w-44"
          items={[
            { id: "rename", label: "Rename", icon: <Pencil size={14} />, onSelect: () => { setName(chat.title); setRenaming(true); } },
            { id: "move", label: "Move to project…", icon: <FolderInput size={14} />, onSelect: () => setMoving(true) },
            { id: "delete", label: "Delete", icon: <Trash2 size={14} />, danger: true, onSelect: () => setDeleting(true) },
          ]}
        />
      )}
      <MoveDialog open={moving} onClose={() => setMoving(false)} current={chat.projectId} busy={change.isPending} onPick={(projectId) => change.mutate({ projectId })} error={change.isError && moving ? toShownError(change.error).message : null} />
      <Dialog
        open={deleting}
        onClose={() => setDeleting(false)}
        title="Delete this chat?"
        description="The conversation is removed from this PC. This can't be undone."
        footer={
          <>
            <Button variant="ghost" onClick={() => setDeleting(false)}>
              Keep it
            </Button>
            <Button variant="danger" disabled={remove.isPending} onClick={() => remove.mutate()}>
              Delete chat
            </Button>
          </>
        }
      >
        {remove.isError ? <ErrorState message={toShownError(remove.error).message} fixLabel="Try again" onFix={() => remove.mutate()} /> : null}
      </Dialog>
    </div>
  );
}

function MoveDialog({ open, onClose, current, busy, onPick, error }: { open: boolean; onClose: () => void; current: string | null; busy: boolean; onPick: (projectId: string | null) => void; error: string | null }) {
  const projects = useQuery({ queryKey: ["projects"], queryFn: listProjects, enabled: open });
  return (
    <Dialog open={open} onClose={onClose} title="Move to project" description="Pick where this chat should live." footer={<Button variant="ghost" onClick={onClose}>Cancel</Button>}>
      <div className="flex flex-col gap-0.5">
        {[{ id: null as string | null, name: "No project" }, ...(projects.data ?? [])].map((p) => (
          <button key={p.id ?? "none"} type="button" disabled={busy || p.id === current || (p.id === null && current === null)} onClick={() => onPick(p.id)} className="flex min-h-10 cursor-pointer items-center rounded-lg border-0 bg-transparent px-2.5 text-left text-stone-200 hover:bg-stone-850 disabled:cursor-default disabled:text-text-secondary">
            {p.name}
            {p.id === current || (p.id === null && current === null) ? <span className="ml-auto text-xs">Here now</span> : null}
          </button>
        ))}
      </div>
      {error ? <p role="alert" className="m-0 mt-2 text-sm text-error">{error}</p> : null}
    </Dialog>
  );
}
