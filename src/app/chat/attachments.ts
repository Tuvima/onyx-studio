import type { IncomingPart } from "../../lib/api";

export const MAX_ATTACHMENT_BYTES = 50 * 1024 * 1024;

export type Attachment = Extract<IncomingPart, { kind: "image" | "document" }>;

/** Reads a dropped or chosen file into the base64 form the Onyx API takes. */
export function readAttachment(file: File): Promise<Attachment> {
  return new Promise((resolve, reject) => {
    if (file.size > MAX_ATTACHMENT_BYTES) {
      reject({ message: `${file.name} is bigger than 50 MB, which is too large to attach.`, fix: null });
      return;
    }
    const reader = new FileReader();
    reader.onerror = () => reject({ message: `Couldn't read ${file.name}.`, fix: null });
    reader.onload = () => {
      const url = String(reader.result ?? "");
      const data = url.slice(url.indexOf(",") + 1);
      const mime = file.type || "application/octet-stream";
      resolve(mime.startsWith("image/") ? { kind: "image", name: file.name, mime, data } : { kind: "document", name: file.name, mime, data });
    };
    reader.readAsDataURL(file);
  });
}
