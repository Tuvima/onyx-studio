import { afterEach, beforeEach } from "vitest";
import { cleanup } from "@testing-library/react";

// Screens other than setup expect a finished first-run setup in the browser preview.
// Setup's own tests clear storage in their own beforeEach, which runs after this one.
beforeEach(() => {
  try {
    localStorage.setItem("onyx-preview-setup-state", JSON.stringify({ done: true, step: 6 }));
  } catch {
    // no storage in this environment
  }
});

afterEach(() => {
  cleanup();
});
