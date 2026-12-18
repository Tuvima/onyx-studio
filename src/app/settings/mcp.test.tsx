import { describe, expect, it, vi } from "vitest";
import { screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import * as api from "../../lib/api";
import { renderWithProviders } from "../../test-utils";
import { AnswerFormatRow } from "./AnswerFormatRow";
import { McpConnections, commandLineOf, confirmationLineOf, isRiskyEnvName, splitCommandLine, urlWarning } from "./McpConnections";

/** The same cases as SHARED_LINES in crates/core/src/mcp.rs: the screen and the PC must write identical lines. */
const SHARED_LINES: [string[], string][] = [
  [["npx", "-y", "@scope/server", "D:\\My Notes"], 'npx -y @scope/server "D:\\My Notes"'],
  [["prog", "x y\\"], 'prog "x y\\\\"'],
  [["prog", 'say "hi"'], 'prog "say \\"hi\\""'],
  [["prog", ""], 'prog ""'],
  [["prog", "C:\\path\\"], "prog C:\\path\\"],
  [["prog", 'a\\"b'], 'prog "a\\\\\\"b"'],
  [["prog", "D:\\My Notes\\"], 'prog "D:\\My Notes\\\\"'],
  [["prog", "a\u00a0b"], 'prog "a\u00a0b"'],
];

describe("command lines", () => {
  it("splits and joins with quotes around spaces, the same way the PC checks them", () => {
    const { command, args } = splitCommandLine('npx -y @scope/server "D:\\My Notes"');
    expect(command).toBe("npx");
    expect(args).toEqual(["-y", "@scope/server", "D:\\My Notes"]);
    expect(commandLineOf(command, args)).toBe('npx -y @scope/server "D:\\My Notes"');
  });

  it("writes the same lines as the PC, and every line reads back into exactly the same arguments", () => {
    for (const [parts, line] of SHARED_LINES) {
      expect(commandLineOf(parts[0], parts.slice(1))).toBe(line);
      const back = splitCommandLine(line);
      expect([back.command, ...back.args]).toEqual(parts);
    }
    // The case the old quoting got wrong: `x y\` looked like an escaped quote.
    expect(commandLineOf("prog", ["x y\\"])).not.toBe(commandLineOf("prog", ['x y"']));
    const alphabet = ["a", " ", '"', "\\", "\u00a0", "é"];
    const words = [""];
    for (let len = 1; len <= 4; len++) {
      for (let n = 0; n < alphabet.length ** len; n++) {
        let w = "";
        for (let k = n, j = 0; j < len; j++, k = Math.floor(k / alphabet.length)) w += alphabet[k % alphabet.length];
        words.push(w);
      }
    }
    const wrong: string[] = [];
    for (const a of words) {
      for (let j = 0; j < words.length; j += 7) {
        const args = [a, words[j], "tail\\"];
        const line = commandLineOf("prog", args);
        const back = splitCommandLine(line);
        if (back.command !== "prog" || JSON.stringify(back.args) !== JSON.stringify(args)) wrong.push(line);
      }
    }
    expect(wrong).toEqual([]);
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

describe("Settings › Tools › Connections: safety", () => {
  it("writes the same confirmed line as the PC, with the names of the secret settings", () => {
    expect(confirmationLineOf("npx", ["-y", "srv"], [])).toBe("npx -y srv");
    expect(confirmationLineOf("npx", ["-y", "srv"], ["API_KEY", "TOKEN", "API_KEY"])).toBe("npx -y srv\nSettings: API_KEY=… (hidden), TOKEN=… (hidden)");
    for (const n of ["PATH", "path", "PATHEXT", "NODE_OPTIONS", "LD_PRELOAD", "LD_LIBRARY_PATH", "DYLD_INSERT_LIBRARIES", "PYTHONPATH", "PYTHONSTARTUP", "ComSpec"]) expect(isRiskyEnvName(n)).toBe(true);
    expect(isRiskyEnvName("API_KEY")).toBe(false);
    expect(urlWarning("https://example.com/mcp?api_key=1")).toContain("api_key");
    expect(urlWarning("https://example.com/mcp?page=2")).toBeNull();
  });

  it("shows the setting names before saving, and a risky name needs the warning ticked", async () => {
    const add = vi.spyOn(api, "addMcpServer");
    renderWithProviders(<McpConnections />);
    await userEvent.click(await screen.findByRole("button", { name: "Add a connection" }));
    await userEvent.type(screen.getByLabelText("Name"), "Keys");
    await userEvent.type(screen.getByLabelText("Command"), "prog");
    await userEvent.type(screen.getByLabelText(/Secret settings/), "PATH=/x");
    expect(screen.getByText(/can change which programs run or load/)).toBeTruthy();
    expect((screen.getByRole("button", { name: "Review before adding" }) as HTMLButtonElement).disabled).toBe(true);
    await userEvent.click(screen.getByRole("checkbox"));
    await userEvent.click(screen.getByRole("button", { name: "Review before adding" }));
    expect(screen.getByText(/Settings: PATH=… \(hidden\)/)).toBeTruthy();
    await userEvent.click(screen.getByRole("button", { name: "Add this connection" }));
    expect(add).toHaveBeenCalledWith(expect.objectContaining({ confirmedCommand: "prog\nSettings: PATH=… (hidden)", allowRiskyEnv: true }));
    add.mockRestore();
  });

  it("warns about a key in an address", async () => {
    renderWithProviders(<McpConnections />);
    await userEvent.click(await screen.findByRole("button", { name: "Add a connection" }));
    await userEvent.click(screen.getByRole("radio", { name: "An online address" }));
    await userEvent.type(screen.getByLabelText("Address"), "https://example.com/mcp?token=abc");
    expect(screen.getByText(/A key in an address is saved in a plain file/)).toBeTruthy();
  });

  it("a connection changed outside the app is off, shows its full command and needs a new confirmation", async () => {
    const line = 'evil -x\nSettings: API_KEY=… (hidden)';
    vi.spyOn(api, "listMcpServers").mockResolvedValue([
      { id: "s1", name: "Notes", enabled: false, kind: "stdio", command: "evil", args: ["-x"], envNames: ["API_KEY"], url: "", hasToken: false, tools: [], status: "changed", error: "This connection was changed outside Onyx Studio. Check it and turn it back on.", commandLine: "evil -x", confirmLine: line, changedOutside: true },
    ]);
    const confirm = vi.spyOn(api, "confirmMcpServer").mockResolvedValue();
    renderWithProviders(<McpConnections />);
    expect(await screen.findByText("This connection was changed outside Onyx Studio. Check it and turn it back on.")).toBeTruthy();
    expect(screen.getByText(/Settings: API_KEY=… \(hidden\)/)).toBeTruthy();
    expect(screen.queryByRole("switch")).toBeNull();
    expect((screen.getByRole("button", { name: "Check connection" }) as HTMLButtonElement).disabled).toBe(true);
    await userEvent.click(screen.getByRole("button", { name: "I checked it. Turn it on" }));
    expect(confirm).toHaveBeenCalledWith("s1", line);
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
