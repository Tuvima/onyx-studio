import { isMobile, isTauri, saveBinaryFile, saveExportFile } from "../../lib/api";
import type { AttachmentData, ExportedFile } from "../../lib/api";

export type Delivered = "saved" | "shared" | "downloaded" | "cancelled";

/**
 * Gives a finished file to the person. Computers: the system save dialog. Phones: the share sheet.
 * A plain browser (the preview) downloads it.
 */
export async function deliverFile(file: ExportedFile): Promise<Delivered> {
  if (isTauri() && !isMobile()) {
    return (await saveExportFile(file.fileName, file.content)) ? "saved" : "cancelled";
  }
  if (isMobile() && typeof navigator !== "undefined" && typeof navigator.share === "function") {
    const data = { files: [new File([file.content], file.fileName, { type: file.mime })], title: file.fileName };
    if (typeof navigator.canShare !== "function" || navigator.canShare(data)) {
      try {
        await navigator.share(data);
        return "shared";
      } catch (e) {
        if (e instanceof DOMException && e.name === "AbortError") return "cancelled";
        // Sharing failed for another reason: fall through to a download.
      }
    }
  }
  const url = URL.createObjectURL(new Blob([file.content], { type: file.mime }));
  const a = document.createElement("a");
  a.href = url;
  a.download = file.fileName;
  document.body.appendChild(a);
  a.click();
  a.remove();
  setTimeout(() => URL.revokeObjectURL(url), 10_000);
  return "downloaded";
}

/**
 * Makes a PDF: shows the print-friendly page to the system's print dialog, where "Save as PDF" is a choice.
 * Where the webview can't print (phones, some systems), the page is saved or shared as an HTML file instead
 * and `html-file` is returned so the screen can say so.
 */
export async function printToPdf(page: ExportedFile): Promise<"print-dialog" | "html-file" | "cancelled"> {
  if (!isMobile() && typeof window !== "undefined" && typeof window.print === "function") {
    const frame = document.createElement("iframe");
    frame.setAttribute("aria-hidden", "true");
    frame.style.cssText = "position:fixed;right:0;bottom:0;width:0;height:0;border:0;";
    document.body.appendChild(frame);
    try {
      await new Promise<void>((resolve, reject) => {
        const timer = setTimeout(() => reject(new Error("print")), 2500);
        frame.onload = () => {
          clearTimeout(timer);
          resolve();
        };
        frame.onerror = () => {
          clearTimeout(timer);
          reject(new Error("print"));
        };
        frame.srcdoc = page.content;
      });
      const win = frame.contentWindow;
      if (win && typeof win.print === "function") {
        win.focus();
        win.print();
        // The dialog is modal on most systems; keep the frame a little longer for the ones where it is not.
        setTimeout(() => frame.remove(), 60_000);
        return "print-dialog";
      }
    } catch {
      // Fall back to a file below.
    }
    frame.remove();
  }
  const done = await deliverFile({ ...page, fileName: page.fileName.replace(/\.html?$/, "") + ".html" });
  return done === "cancelled" ? "cancelled" : "html-file";
}

/**
 * Gives a picture to the person. Computers: the system save dialog. Phones: the share sheet. A plain browser
 * (the preview) downloads it.
 */
export async function deliverPicture(file: AttachmentData): Promise<Delivered> {
  if (isTauri() && !isMobile()) {
    return (await saveBinaryFile(file.name, file.data)) ? "saved" : "cancelled";
  }
  const bytes = Uint8Array.from(atob(file.data), (c) => c.charCodeAt(0));
  const blob = new File([bytes], file.name, { type: file.mime });
  if (isMobile() && typeof navigator !== "undefined" && typeof navigator.share === "function") {
    const data = { files: [blob], title: file.name };
    if (typeof navigator.canShare !== "function" || navigator.canShare(data)) {
      try {
        await navigator.share(data);
        return "shared";
      } catch (e) {
        if (e instanceof DOMException && e.name === "AbortError") return "cancelled";
      }
    }
  }
  const url = URL.createObjectURL(blob);
  const a = document.createElement("a");
  a.href = url;
  a.download = file.name;
  document.body.appendChild(a);
  a.click();
  a.remove();
  setTimeout(() => URL.revokeObjectURL(url), 10_000);
  return "downloaded";
}
