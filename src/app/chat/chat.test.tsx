import { describe, expect, it } from "vitest";
import { screen, waitFor } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import App from "../../App";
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
});
