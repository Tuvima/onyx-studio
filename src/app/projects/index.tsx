import { useEffect, useMemo, useRef, useState } from "react";
import { Link, useNavigate, useParams } from "react-router";
import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query";
import { FileText, Folder } from "lucide-react";
import { addProjectFile, deleteProject, listChats, listProjects, removeProjectFile, saveProject } from "../../lib/api";
import type { ModelRef, Project } from "../../lib/api";
import { Button } from "../../components/Button";
import { Card } from "../../components/Card";
import { Dialog } from "../../components/Dialog";
import { EmptyState } from "../../components/EmptyState";
import { ErrorState } from "../../components/ErrorState";
import { ModelPicker } from "../../components/ModelPicker";
import { formatBytes, formatWhen } from "../../components/format";
import { toShownError } from "../../components/toError";
import { useModelDirectory } from "../../components/useModelDirectory";
import { readAttachment } from "../chat/attachments";

/** How long to wait after the last keystroke before saving the instructions. */
export const AUTOSAVE_MS = 600;

/** A project: its chats, instructions (saved as you type), files and starting model. */
export function ProjectPage() {
  const { projectId } = useParams();
  const projects = useQuery({ queryKey: ["projects"], queryFn: listProjects });
  const project = (projects.data ?? []).find((p) => p.id === projectId);

  if (projects.isError) {
    return (
      <div className="p-5 md:p-8">
        <ErrorState message={toShownError(projects.error).message} fixLabel="Try again" onFix={() => void projects.refetch()} />
      </div>
    );
  }
  if (projects.isLoading) return <p className="m-0 p-8 text-text-secondary">Opening your project…</p>;
  if (!project) {
    return (
      <EmptyState
        icon={<Folder size={32} aria-hidden="true" />}
        title="That project isn't here any more"
        description="It may have been deleted. You can start a new one from the sidebar."
        action={
          <Link to="/chat" className="no-underline">
            <Button variant="primary">Back to chat</Button>
          </Link>
        }
      />
    );
  }
  return <ProjectView key={project.id} project={project} />;
}

function ProjectView({ project }: { project: Project }) {
  const navigate = useNavigate();
  const qc = useQueryClient();
  const directory = useModelDirectory();
  const chats = useQuery({ queryKey: ["chats"], queryFn: listChats });
  const mine = useMemo(() => (chats.data ?? []).filter((c) => c.projectId === project.id), [chats.data, project.id]);

  // The latest saved copy, kept in a ref so autosave never overwrites other fields with stale values.
  const latest = useRef(project);
  latest.current = project;

  const [instructions, setInstructions] = useState(project.instructions);
  const [saved, setSaved] = useState<"idle" | "saving" | "saved">("idle");
  const [saveError, setSaveError] = useState<string | null>(null);
  const dirty = useRef(false);
  const timer = useRef<ReturnType<typeof setTimeout> | null>(null);
  const draft = useRef(instructions);
  draft.current = instructions;

  const save = useMutation({
    mutationFn: (next: Project) => saveProject(next),
    onSuccess: (p) => {
      qc.setQueryData<Project[]>(["projects"], (old = []) => old.map((x) => (x.id === p.id ? p : x)));
    },
  });

  async function flush() {
    if (timer.current) clearTimeout(timer.current);
    timer.current = null;
    if (!dirty.current) return;
    dirty.current = false;
    setSaved("saving");
    try {
      await save.mutateAsync({ ...latest.current, instructions: draft.current });
      setSaveError(null);
      setSaved("saved");
    } catch (e) {
      dirty.current = true;
      setSaveError(toShownError(e).message);
      setSaved("idle");
    }
  }

  function onInstructions(value: string) {
    setInstructions(value);
    dirty.current = true;
    setSaved("idle");
    if (timer.current) clearTimeout(timer.current);
    timer.current = setTimeout(() => void flush(), AUTOSAVE_MS);
  }

  // Save anything still waiting when leaving the page.
  useEffect(
    () => () => {
      if (dirty.current) void saveProject({ ...latest.current, instructions: draft.current });
    },
    [],
  );

  const setModel = useMutation({
    mutationFn: (ref: ModelRef) => saveProject({ ...latest.current, instructions: draft.current, defaultModel: ref }),
    onSuccess: (p) => qc.setQueryData<Project[]>(["projects"], (old = []) => old.map((x) => (x.id === p.id ? p : x))),
  });

  const [fileError, setFileError] = useState<string | null>(null);
  const picker = useRef<HTMLInputElement>(null);
  const addFiles = useMutation({
    mutationFn: async (files: File[]) => {
      let p = latest.current;
      for (const file of files) {
        const a = await readAttachment(file);
        p = await addProjectFile(project.id, a.name, a.data);
      }
      return p;
    },
    onSuccess: () => {
      setFileError(null);
      return qc.invalidateQueries({ queryKey: ["projects"] });
    },
    onError: (e) => setFileError(toShownError(e).message),
  });
  const removeFile = useMutation({
    mutationFn: (name: string) => removeProjectFile(project.id, name),
    onSuccess: () => qc.invalidateQueries({ queryKey: ["projects"] }),
    onError: (e) => setFileError(toShownError(e).message),
  });

  const [renaming, setRenaming] = useState(false);
  const [name, setName] = useState(project.name);
  const [confirmDelete, setConfirmDelete] = useState(false);
  const rename = useMutation({
    mutationFn: () => saveProject({ ...latest.current, instructions: draft.current, name: name.trim() }),
    onSuccess: (p) => {
      qc.setQueryData<Project[]>(["projects"], (old = []) => old.map((x) => (x.id === p.id ? p : x)));
      setRenaming(false);
    },
  });
  const remove = useMutation({
    mutationFn: () => deleteProject(project.id),
    onSuccess: async () => {
      dirty.current = false;
      await qc.invalidateQueries({ queryKey: ["projects"] });
      await qc.invalidateQueries({ queryKey: ["chats"] });
      void navigate("/chat", { replace: true });
    },
  });

  const hasPictures = project.files.some((f) => /\.(png|jpe?g|gif|webp|bmp|heic)$/i.test(f.name));
  const modelNote = hasPictures ? "Picked because this project has pictures. You can still switch in any chat." : "You can still switch in any chat.";

  return (
    <div className="flex flex-col gap-5 p-5 md:p-8">
      <div className="flex flex-wrap items-end justify-between gap-4">
        <div className="flex flex-col gap-1.5">
          <span className="text-[13px] text-text-secondary">Project</span>
          <h1 className="m-0 text-[28px] font-semibold leading-tight text-stone-50">{project.name}</h1>
        </div>
        <div className="flex flex-wrap gap-2">
          <Button variant="ghost" onClick={() => { setName(project.name); setRenaming(true); }}>
            Rename
          </Button>
          <Button variant="ghost" onClick={() => setConfirmDelete(true)}>
            Delete project
          </Button>
          <Button variant="primary" size="lg" onClick={() => void flush().then(() => navigate(`/chat?project=${project.id}`))}>
            New chat in this project
          </Button>
        </div>
      </div>

      <div className="flex flex-wrap items-start gap-5">
        <div className="flex min-w-0 flex-[999_1_480px] flex-col gap-5">
          <Card title="Chats">
            {chats.isError ? <ErrorState message={toShownError(chats.error).message} fixLabel="Try again" onFix={() => void chats.refetch()} /> : null}
            {chats.isLoading ? <p className="m-0 text-text-secondary">Loading chats…</p> : null}
            {chats.data && mine.length === 0 ? (
              <EmptyState title="No chats yet" description="Start one and it will be kept here, with these instructions and files." />
            ) : null}
            {mine.map((c) => (
              <Link key={c.id} to={`/chat/${c.id}`} className="flex min-h-[52px] items-center gap-3 rounded-lg bg-stone-950 px-3 py-2 no-underline hover:bg-stone-850">
                <span className="flex min-w-0 flex-1 flex-col gap-0.5">
                  <span className="truncate text-stone-50">{c.title || "New chat"}</span>
                  <span className="text-xs text-text-secondary">{directory.describe(c.model).name}</span>
                </span>
                <span className="text-xs text-text-secondary">{formatWhen(c.updatedAt)}</span>
              </Link>
            ))}
          </Card>
          <Card title="Instructions for this project" description="Every chat in this project starts with these. Plain words are fine.">
            <label htmlFor="instructions" className="sr-only">
              Instructions
            </label>
            <textarea
              id="instructions"
              rows={4}
              value={instructions}
              onChange={(e) => onInstructions(e.target.value)}
              onBlur={() => void flush()}
              className="resize-y rounded-lg border border-stone-700 bg-stone-950 px-3.5 py-3 leading-normal text-stone-50"
            />
            <span role="status" className="min-h-4 text-xs text-text-secondary">
              {saved === "saving" ? "Saving…" : saved === "saved" ? "Saved" : ""}
            </span>
            {saveError ? <ErrorState message={saveError} fixLabel="Try again" onFix={() => void flush()} /> : null}
          </Card>
        </div>

        <aside className="flex min-w-0 flex-[1_1_320px] flex-col gap-5">
          <Card title="Files" description="The model can read these in every chat. They stay on this PC.">
            {project.files.map((f) => (
              <div key={f.name} className="flex min-h-10 items-center gap-2.5 rounded-lg bg-stone-950 px-3">
                <FileText size={16} aria-hidden="true" className="shrink-0 text-text-secondary" />
                <span className="min-w-0 flex-1 truncate text-stone-50">{f.name}</span>
                <span className="text-xs text-text-secondary">{formatBytes(f.size)}</span>
                <Button variant="ghost" size="sm" className="border-0" aria-label={`Remove ${f.name}`} disabled={removeFile.isPending} onClick={() => removeFile.mutate(f.name)}>
                  Remove
                </Button>
              </div>
            ))}
            {project.files.length === 0 ? <p className="m-0 text-[13px] text-text-secondary">No files yet.</p> : null}
            {addFiles.isPending ? <span role="status" className="text-text-secondary">Adding files…</span> : null}
            {fileError ? <ErrorState message={fileError} fixLabel="Dismiss" onFix={() => setFileError(null)} /> : null}
            <input ref={picker} type="file" multiple hidden data-testid="project-file-input" onChange={(e) => { const files = Array.from(e.target.files ?? []); e.target.value = ""; if (files.length) addFiles.mutate(files); }} />
            <Button variant="ghost" className="self-start" onClick={() => picker.current?.click()}>
              Add files
            </Button>
          </Card>
          <Card title="Starting model">
            <ModelPicker variant="field" align="left" value={project.defaultModel} placeholder="Use the last model I chose" onChange={(ref) => setModel.mutate(ref)} />
            {setModel.isError ? <ErrorState message={toShownError(setModel.error).message} fixLabel="Try again" onFix={() => setModel.reset()} /> : null}
            <p className="m-0 text-[13px] text-text-secondary">{modelNote}</p>
          </Card>
        </aside>
      </div>

      <Dialog
        open={renaming}
        onClose={() => setRenaming(false)}
        title="Rename project"
        footer={
          <>
            <Button variant="ghost" onClick={() => setRenaming(false)}>
              Cancel
            </Button>
            <Button variant="primary" disabled={!name.trim() || rename.isPending} onClick={() => rename.mutate()}>
              Save name
            </Button>
          </>
        }
      >
        <div className="flex flex-col gap-1.5">
          <label htmlFor="project-name" className="text-[13px] text-text-secondary">
            Project name
          </label>
          <input id="project-name" value={name} onChange={(e) => setName(e.target.value)} className="min-h-10 rounded-lg border border-stone-700 bg-stone-950 px-3 text-stone-50" />
        </div>
        {rename.isError ? <ErrorState message={toShownError(rename.error).message} fixLabel="Try again" onFix={() => rename.mutate()} /> : null}
      </Dialog>
      <Dialog
        open={confirmDelete}
        onClose={() => setConfirmDelete(false)}
        title={`Delete “${project.name}”?`}
        description="The project's instructions and files are removed from this PC. Its chats are kept, and move to Other chats."
        footer={
          <>
            <Button variant="ghost" onClick={() => setConfirmDelete(false)}>
              Keep it
            </Button>
            <Button variant="danger" disabled={remove.isPending} onClick={() => remove.mutate()}>
              Delete project
            </Button>
          </>
        }
      >
        {remove.isError ? <ErrorState message={toShownError(remove.error).message} fixLabel="Try again" onFix={() => remove.mutate()} /> : null}
      </Dialog>
    </div>
  );
}
