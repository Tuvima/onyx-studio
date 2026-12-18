import { mobilePlatform } from "../../lib/api";

const KEY = "onyx.phoneName";

/** What this phone is called on the PC's list of paired devices. */
export function defaultPhoneName(): string {
  return mobilePlatform() === "ios" ? "iPhone" : "Android phone";
}

/** The name this phone uses when it pairs (the person can change it). */
export function getPhoneName(): string {
  try {
    const saved = window.localStorage.getItem(KEY)?.trim();
    if (saved) return saved.slice(0, 40);
  } catch {
    // storage unavailable: use the default
  }
  return defaultPhoneName();
}

export function savePhoneName(name: string): void {
  try {
    window.localStorage.setItem(KEY, name.trim().slice(0, 40));
  } catch {
    // not saved; the default is used next time
  }
}
