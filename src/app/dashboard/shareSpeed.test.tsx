import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { renderWithProviders } from "../../test-utils";
import * as api from "../../lib/api";
import type { BenchEntry } from "../../lib/api";
import { ShareSpeedCard, submitterProblem } from "./ShareSpeed";

const entry: BenchEntry = {
  id: "abf32eb6b9ba",
  model: "Qwen4-35B-A3B",
  submitter: "Shy",
  decodeTps: 201.4,
  prefill16kTps: 5120.3,
  prefill64kTps: 5400.9,
  row: { submitter: "Shy", model: "Qwen4-35B-A3B", quant: "NVFP4", gpus: [{ name: "RTX 5080", vram_gib: 16, power_w: 360 }], cpu: "Intel Core Ultra 9", ram_gib: 31, os: "Windows" },
};

beforeEach(() => {
  localStorage.clear();
  vi.restoreAllMocks();
});
afterEach(() => api.setMobilePlatformForTests(undefined));

async function openDialog() {
  renderWithProviders(<ShareSpeedCard />, "/dashboard");
  await userEvent.click(screen.getByRole("button", { name: "Share my speed" }));
  return screen.findByRole("dialog", { name: "Share your speed" });
}

describe("name rule (Basalt: one name, no spaces, 40 characters)", () => {
  it("accepts and refuses the way Basalt does", () => {
    expect(submitterProblem("My-Name")).toBeNull();
    expect(submitterProblem("two words")).not.toBeNull();
    expect(submitterProblem("a".repeat(41))).not.toBeNull();
    expect(submitterProblem("a".repeat(40))).toBeNull();
    expect(submitterProblem("YOUR_NAME")).not.toBeNull();
    expect(submitterProblem("  ")).not.toBeNull();
  });
});

describe("Share your speed", () => {
  it("is hidden on phones and on clients", () => {
    api.setMobilePlatformForTests("android");
    const { container } = renderWithProviders(<ShareSpeedCard />, "/dashboard");
    expect(container.textContent).toBe("");
    api.setMobilePlatformForTests(undefined);
    vi.spyOn(api, "getTransportMode").mockReturnValue("remote");
    const second = renderWithProviders(<ShareSpeedCard />, "/dashboard");
    expect(second.container.textContent).toBe("");
  });

  it("measures, reviews with the exact entry, copies it and opens GitHub through the question", async () => {
    const start = vi.spyOn(api, "startBench").mockResolvedValue({ kind: "done", entry });
    const share = {
      fileName: "abf32eb6b9ba.json",
      path: "docs/community/runs/qwen4-35b-a3b/abf32eb6b9ba.json",
      contents: '{\n  "submitter": "Shy"\n}\n',
      newFileUrl: "https://github.com/jesdga95/basalt/new/main/docs/community/runs/qwen4-35b-a3b?filename=abf32eb6b9ba.json&value=x",
    };
    const prepare = vi.spyOn(api, "prepareBenchShare").mockResolvedValue(share);
    const copy = vi.spyOn(api, "copyText").mockResolvedValue();
    const open = vi.spyOn(api, "openExternalUrl").mockResolvedValue();

    const dialog = await openDialog();
    const go = within(dialog).getByRole("button", { name: "Start measuring" });
    expect((go as HTMLButtonElement).disabled).toBe(true);
    await userEvent.type(within(dialog).getByLabelText(/name shown next to your result/), "bad name");
    expect(within(dialog).getByText(/one name with no spaces/i)).toBeTruthy();
    expect((go as HTMLButtonElement).disabled).toBe(true);
    await userEvent.clear(within(dialog).getByLabelText(/name shown next to your result/));
    await userEvent.type(within(dialog).getByLabelText(/name shown next to your result/), "Shy");
    await userEvent.click(go);
    expect(start).toHaveBeenCalledWith("Shy");

    // Review
    const speeds = await within(dialog).findByRole("list", { name: "What is public" });
    expect(within(speeds).getByText(/RTX 5080, 16 GB, 360 W/)).toBeTruthy();
    expect(within(dialog).getByText("201")).toBeTruthy();
    await userEvent.type(within(dialog).getByLabelText(/A note for others/), "quiet fans");
    await userEvent.click(within(dialog).getByRole("button", { name: "Show the exact entry" }));
    await waitFor(() => expect(prepare).toHaveBeenLastCalledWith(entry, "quiet fans"));
    expect((await within(dialog).findByLabelText("The exact entry")).textContent).toContain('"submitter": "Shy"');
    await userEvent.click(within(dialog).getByRole("button", { name: "Looks good" }));

    // Share: copy, then the question, then (only after yes) GitHub
    await userEvent.click(await within(dialog).findByRole("button", { name: "Copy and open GitHub" }));
    expect(copy).toHaveBeenCalledWith(share.contents);
    const ask = await screen.findByRole("dialog", { name: "Open this page in your browser?" });
    expect(within(ask).getByTestId("link-address").textContent).toBe(share.newFileUrl);
    expect(open).not.toHaveBeenCalled();
    await userEvent.click(within(ask).getByRole("button", { name: "Open page" }));
    expect(open).toHaveBeenCalledWith(share.newFileUrl);
  });

  it("shows Basalt's own refusal text and lets the person try again", async () => {
    vi.spyOn(api, "startBench").mockResolvedValue({ kind: "refused", message: "3 experts would be read from the SSD; free more RAM" });
    const dialog = await openDialog();
    await userEvent.type(within(dialog).getByLabelText(/name shown next to your result/), "Shy");
    await userEvent.click(within(dialog).getByRole("button", { name: "Start measuring" }));
    const alert = await within(dialog).findByRole("alert");
    expect(alert.textContent).toContain("Basalt says: 3 experts would be read from the SSD; free more RAM");
    // still on step 1, can start again
    expect(within(dialog).getByRole("button", { name: "Start measuring" })).toBeTruthy();
  });

  it("can stop a running measurement", async () => {
    let finish: (v: api.BenchOutcome) => void = () => {};
    vi.spyOn(api, "startBench").mockReturnValue(new Promise((r) => (finish = r)));
    const cancel = vi.spyOn(api, "cancelBench").mockResolvedValue();
    const dialog = await openDialog();
    await userEvent.type(within(dialog).getByLabelText(/name shown next to your result/), "Shy");
    await userEvent.click(within(dialog).getByRole("button", { name: "Start measuring" }));
    expect(await within(dialog).findByRole("progressbar", { name: "Measuring your speed" })).toBeTruthy();
    await userEvent.click(within(dialog).getByRole("button", { name: "Stop measuring" }));
    expect(cancel).toHaveBeenCalled();
    finish({ kind: "refused", message: "Cancelled." });
  });
});
