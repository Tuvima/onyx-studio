import { describe, expect, it, vi } from "vitest";
import { screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import * as api from "../../lib/api";
import { renderWithProviders } from "../../test-utils";
import { AnswerFormatRow } from "./AnswerFormatRow";
import { McpConnections, commandLineOf, splitCommandLine } from "./McpConnections";

describe("command lines", () => {
  it("splits and joins with quotes around spaces, the same way the PC checks them", () => {
    const { command, args } = splitCommandLine('npx -y @scope/server "D:\\My Notes"');
    expect(command).toBe("npx");
    expect(args).toEqual(["-y", "@scope/server", "D:\\My Notes"]);
    expect(commandLineOf(command, args)).toBe('npx -y @scope/server "D:\\My Notes"');
  });
});

describe("Settings › Tools › Connections", () => {
  it("shows the full command and adds nothing until the second button", async () => {
    const add = vi.spyOn(api, "addMcpServer");
    renderWithProviders(<McpConnections />);
    expect(await screen.findByText("No connections yet.")).toBeTruthy();
    await userEvent.click(screen.getByRole("button", { name: "Add a connection" }));
    await userEvent.type(screen.getByLabelText("Name"), "Notes");
    await userEvent.type(screen.getByLabelText("Command"), "npx -y server D:\\Notes");
    expect(screen.queryByRole("button", { name: "Add this connection" })).toBeNull();
    await userEvent.click(screen.getByRole("button", { name: "Review before adding" }));
    expect(screen.getByText("npx -y server D:\\Notes")).toBeTruthy();
    expect(add).not.toHaveBeenCalled();
    await userEvent.click(screen.getByRole("button", { name: "Add this connection" }));
    expect(add).toHaveBeenCalledWith(expect.objectContaining({ command: "npx", args: ["-y", "server", "D:\\Notes"], confirmedCommand: "npx -y server D:\\Notes" }));
    expect(await screen.findByText("Not checked yet")).toBeTruthy();
    add.mockRestore();
  });

  it("changing the command after reviewing asks for a new review", async () => {
    renderWithProviders(<McpConnections />);
    await userEvent.click(await screen.findByRole("button", { name: "Add a connection" }));
    await userEvent.type(screen.getByLabelText("Name"), "X");
    await userEvent.type(screen.getByLabelText("Command"), "prog");
    await userEvent.click(screen.getByRole("button", { name: "Review before adding" }));
    await userEvent.type(screen.getByLabelText("Command"), " --more");
    expect(screen.queryByRole("button", { name: "Add this connection" })).toBeNull();
    expect(screen.getByRole("button", { name: "Review before adding" })).toBeTruthy();
  });

  it("checking a connection lists its tools, and each tool asks every time by default", async () => {
    for (const old of await api.listMcpServers()) await api.removeMcpServer(old.id);
    await api.addMcpServer({ name: "Docs", kind: "http", command: "", args: [], env: [], url: "https://example.com/mcp", token: null, confirmedCommand: "" });
    renderWithProviders(<McpConnections />);
    await userEvent.click(await screen.findByRole("button", { name: "Check connection" }));
    await userEvent.click(await screen.findByRole("button", { name: /1 tool/ }));
    const pick = (await screen.findByLabelText("example_tool: when the AI wants to use it")) as HTMLSelectElement;
    expect(pick.value).toBe("ask");
    await userEvent.selectOptions(pick, "allow");
    await waitFor(() => expect((screen.getByLabelText("example_tool: when the AI wants to use it") as HTMLSelectElement).value).toBe("allow"));
    await userEvent.click(screen.getByRole("button", { name: /Remove/ }));
    expect(await screen.findByText("No connections yet.")).toBeTruthy();
  });

  it("an imported file shows each command and explains what can't be added", async () => {
    vi.spyOn(api, "previewMcpImport").mockResolvedValue([
      { name: "files", kind: "stdio", command: "npx", args: ["-y", "srv"], env: [{ name: "API_KEY", value: "abc" }], url: "", token: null, commandLine: "npx -y srv", problem: null },
      { name: "odd", kind: "http", command: "", args: [], env: [], url: "http://example.com", token: null, commandLine: "http://example.com", problem: "The address must start with https://" },
    ]);
    renderWithProviders(<McpConnections />);
    await userEvent.click(await screen.findByRole("button", { name: "Import from an mcp.json file" }));
    await userEvent.type(screen.getByLabelText("Paste your mcp.json"), "x");
    await userEvent.click(screen.getByRole("button", { name: "Look at it" }));
    expect(await screen.findByText("npx -y srv")).toBeTruthy();
    expect(screen.getByText(/API_KEY/)).toBeTruthy();
    expect(screen.queryByText("abc")).toBeNull();
    const odd = screen.getByText("odd").closest("li") as HTMLElement;
    expect(within(odd).getByText(/Can’t be added/)).toBeTruthy();
    expect(within(odd).queryByRole("button", { name: /Add/ })).toBeNull();
  });
});

describe("Settings › Advanced › Answer format", () => {
  it("is Text by default, shows the schema box only for a schema, and saves", async () => {
    const save = vi.spyOn(api, "saveAnswerFormat");
    renderWithProviders(<AnswerFormatRow />);
    const text = await screen.findByRole("radio", { name: "Text" });
    expect(text.getAttribute("aria-checked")).toBe("true");
    expect(screen.queryByLabelText("JSON Schema")).toBeNull();
    await userEvent.click(screen.getByRole("radio", { name: "JSON matching a schema" }));
    await userEvent.type(screen.getByLabelText("JSON Schema"), "{{}");
    await userEvent.click(screen.getByRole("button", { name: "Save answer format" }));
    expect(save).toHaveBeenCalledWith({ mode: "schema", schema: "{}" });
    save.mockRestore();
  });

  it("shows the PC's plain-words complaint about a broken schema", async () => {
    vi.spyOn(api, "saveAnswerFormat").mockRejectedValue({ code: "invalid", message: "That isn't valid JSON (line 1, column 2).", fix: null });
    renderWithProviders(<AnswerFormatRow />);
    await userEvent.click(await screen.findByRole("radio", { name: "JSON matching a schema" }));
    await userEvent.type(screen.getByLabelText("JSON Schema"), "oops");
    await userEvent.click(screen.getByRole("button", { name: "Save answer format" }));
    expect(await screen.findByText(/isn't valid JSON/)).toBeTruthy();
  });
});
