import { describe, expect, it } from "vitest";
import { Route, Routes } from "react-router";
import { screen, waitFor, fireEvent } from "@testing-library/react";
import { listProjects, saveProject } from "../../lib/api";
import { renderWithProviders } from "../../test-utils";
import { ProjectPage } from ".";

describe("project page", () => {
  it("saves the instructions by itself a moment after typing", async () => {
    const p = await saveProject({ id: "", name: "Bike repair", instructions: "", files: [], defaultModel: null, createdAt: "" });
    renderWithProviders(
      <Routes>
        <Route path="/projects/:projectId" element={<ProjectPage />} />
      </Routes>,
      `/projects/${p.id}`,
    );
    const box = (await screen.findByLabelText("Instructions")) as HTMLTextAreaElement;
    fireEvent.change(box, { target: { value: "Keep answers short." } });
    // not yet
    expect((await listProjects()).find((x) => x.id === p.id)?.instructions).toBe("");
    await waitFor(async () => expect((await listProjects()).find((x) => x.id === p.id)?.instructions).toBe("Keep answers short."), { timeout: 3000 });
    expect(await screen.findByText("Saved")).toBeTruthy();
  });

  it("shows its heading, files and the starting model", async () => {
    const p = await saveProject({ id: "", name: "Colorado trip", instructions: "", files: [], defaultModel: null, createdAt: "" });
    renderWithProviders(
      <Routes>
        <Route path="/projects/:projectId" element={<ProjectPage />} />
      </Routes>,
      `/projects/${p.id}`,
    );
    expect(await screen.findByRole("heading", { name: "Colorado trip" })).toBeTruthy();
    expect(screen.getByRole("heading", { name: "Files" })).toBeTruthy();
    expect(screen.getByRole("heading", { name: "Starting model" })).toBeTruthy();
    expect(screen.getByRole("button", { name: "New chat in this project" })).toBeTruthy();
  });

  it("explains when the project is gone", async () => {
    renderWithProviders(
      <Routes>
        <Route path="/projects/:projectId" element={<ProjectPage />} />
      </Routes>,
      "/projects/nope",
    );
    expect(await screen.findByText(/isn't here any more/)).toBeTruthy();
  });
});
