/**
 * 0.9.1: file drops now reach the screens (Tauri's own drop handling is off so the chat can take pictures). A file
 * dropped anywhere that doesn't take files must not make the window open that file in place of the app, so this
 * refuses such drops. Screens that take files (the chat) handle the drop first and are left alone.
 */
export function installDropGuard(target: Window = window): () => void {
  const hasFiles = (e: DragEvent) => !!e.dataTransfer && Array.from(e.dataTransfer.types ?? []).includes("Files");
  const over = (e: DragEvent) => {
    if (e.defaultPrevented || !hasFiles(e)) return;
    e.preventDefault();
    if (e.dataTransfer) e.dataTransfer.dropEffect = "none";
  };
  const drop = (e: DragEvent) => {
    if (hasFiles(e)) e.preventDefault();
  };
  target.addEventListener("dragover", over);
  target.addEventListener("drop", drop);
  return () => {
    target.removeEventListener("dragover", over);
    target.removeEventListener("drop", drop);
  };
}
