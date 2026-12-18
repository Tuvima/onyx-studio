import { describe, expect, it } from "vitest";
import { screen } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { useRef } from "react";
import { renderWithProviders } from "../../test-utils";
import { FindBar } from "./FindBar";
import { findMatches, stepIndex } from "./findInChat";

describe("finding words on screen", () => {
  it("finds every match, ignoring case, in reading order, and skips marked-off text", () => {
    const root = document.createElement("div");
    root.innerHTML = "<p>Tomato soup and <b>tomatoes</b></p><p data-find-skip>tomato (skipped)</p><p>TOMATO</p>";
    document.body.appendChild(root);
    const found = findMatches(root, "tomato");
    expect(found.map((r) => r.toString())).toEqual(["Tomato", "tomato", "TOMATO"]);
    expect(findMatches(root, "  ")).toEqual([]);
    expect(findMatches(root, "zebra")).toEqual([]);
    root.remove();
  });

  it("steps forward and back around the ends", () => {
    expect(stepIndex(0, 3, 1)).toBe(1);
    expect(stepIndex(2, 3, 1)).toBe(0);
    expect(stepIndex(0, 3, -1)).toBe(2);
    expect(stepIndex(0, 0, 1)).toBe(0);
  });
});

function Harness({ onClose }: { onClose: () => void }) {
  const ref = useRef<HTMLDivElement>(null);
  return (
    <>
      <FindBar scope={ref} version="1" onClose={onClose} />
      <div ref={ref}>
        <p>one cat, two cats</p>
        <p>a Cat again</p>
      </div>
    </>
  );
}

describe("the find bar", () => {
  it("counts matches, steps with Enter and the arrows, and closes with Esc", async () => {
    let closed = false;
    renderWithProviders(<Harness onClose={() => (closed = true)} />);
    const box = screen.getByRole("searchbox", { name: "Find in this chat" });
    await userEvent.type(box, "cat");
    expect(await screen.findByText("1 of 3")).toBeTruthy();
    await userEvent.keyboard("{Enter}");
    expect(screen.getByText("2 of 3")).toBeTruthy();
    await userEvent.click(screen.getByRole("button", { name: "Previous match" }));
    expect(screen.getByText("1 of 3")).toBeTruthy();
    await userEvent.click(screen.getByRole("button", { name: "Previous match" }));
    expect(screen.getByText("3 of 3")).toBeTruthy();
    await userEvent.clear(box);
    await userEvent.type(box, "zebra");
    expect(await screen.findByText("No matches")).toBeTruthy();
    expect((screen.getByRole("button", { name: "Next match" }) as HTMLButtonElement).disabled).toBe(true);
    await userEvent.keyboard("{Escape}");
    expect(closed).toBe(true);
  });
});
