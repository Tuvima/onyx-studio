import { describe, expect, it, vi } from "vitest";
import { screen, waitFor } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import App from "../../App";
import * as api from "../../lib/api";
import { listChats, startServer } from "../../lib/api";
import { renderWithProviders } from "../../test-utils";

describe("chat screen (browser preview API)", () => {
  it("sends a message, streams the answer in and keeps the chat", async () => {
    await startServer();
    renderWithProviders(<App />, "/chat");
    expect(await screen.findByText("What can I help with?")).toBeTruthy();
    await userEvent.type(screen.getByLabelText("Message"), "Hello there");
    await userEvent.click(screen.getByRole("button", { name: "Send" }));
    expect(await screen.findByText(/This is a preview answer/, undefined, { timeout: 3000 })).toBeTruthy();
    await waitFor(async () => expect((await listChats()).some((c) => c.title === "Hello there")).toBe(true));
    // Stats line appears under the finished reply.
    expect(await screen.findByText(/on this PC · 200 tokens\/s/)).toBeTruthy();
  });

  it("offers Off, Quick and Deep thinking", async () => {
    renderWithProviders(<App />, "/chat");
    await userEvent.click(await screen.findByRole("button", { name: /Thinking:/ }));
    expect(screen.getByRole("menuitem", { name: "Off" })).toBeTruthy();
    expect(screen.getByRole("menuitem", { name: "Quick" })).toBeTruthy();
    expect(screen.getByRole("menuitem", { name: "Deep" })).toBeTruthy();
  });

  it("opens the model picker with its three tabs", async () => {
    renderWithProviders(<App />, "/chat");
    await userEvent.click(await screen.findByRole("button", { name: /Choose a model|Qwen|Your AI/ }));
    expect(screen.getByRole("tab", { name: "On this PC" })).toBeTruthy();
    await userEvent.click(screen.getByRole("tab", { name: "Get models" }));
    expect(await screen.findByPlaceholderText("Search, or paste a Hugging Face link")).toBeTruthy();
    expect(await screen.findByRole("button", { name: "Download Gemma 4 (12B)" })).toBeTruthy();
    await userEvent.click(screen.getByRole("tab", { name: "Cloud" }));
    expect(screen.getByText("Paid per use · sends your chat to the company")).toBeTruthy();
  });

  it("without any model, says to pick one and does not let you send into nothing", async () => {
    const local = vi.spyOn(api, "listLocalModels").mockResolvedValue([]);
    const providers = vi.spyOn(api, "listProviders").mockResolvedValue([]);
    renderWithProviders(<App />, "/chat");
    expect(await screen.findByText("Pick a model to start chatting")).toBeTruthy();
    expect(screen.getByRole("link", { name: "Choose a model" }).getAttribute("href")).toBe("/models");
    expect((screen.getByRole("button", { name: "Send" }) as HTMLButtonElement).disabled).toBe(true);
    local.mockRestore();
    providers.mockRestore();
  });

  it("waits for the engine while it is still installing", async () => {
    const status = vi.spyOn(api, "getInstallStatus").mockResolvedValue({ installed: false, version: null, path: null, doctorOk: false });
    renderWithProviders(<App />, "/chat");
    expect(await screen.findByText(/still getting ready/)).toBeTruthy();
    await userEvent.type(screen.getByLabelText("Message"), "Hi");
    expect((screen.getByRole("button", { name: "Send" }) as HTMLButtonElement).disabled).toBe(true);
    status.mockRestore();
  });

  it("offers the video tool the first time a video is attached", async () => {
    const ff = vi.spyOn(api, "getFfmpegStatus").mockResolvedValue({ available: false, version: null, source: "none", fix: null });
    const install = vi.spyOn(api, "installFfmpeg").mockResolvedValue({ available: true, version: "8", source: "onyx", fix: null });
    renderWithProviders(<App />, "/chat");
    await screen.findByText("What can I help with?");
    const input = document.querySelector('input[type="file"]') as HTMLInputElement;
    await userEvent.upload(input, new File(["x"], "clip.mp4", { type: "video/mp4" }), { applyAccept: false });
    const dialog = await screen.findByRole("dialog", { name: "Add video support?" });
    expect(dialog.textContent).toMatch(/100 MB/);
    await userEvent.click(screen.getByRole("button", { name: "Download and attach" }));
    await waitFor(() => expect(install).toHaveBeenCalled());
    ff.mockRestore();
    install.mockRestore();
  });
});
