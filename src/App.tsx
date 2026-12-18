import { Navigate, Route, Routes } from "react-router";
import { Sidebar } from "./components/Sidebar";
import { ChatPage } from "./app/chat";
import { useChatEvents } from "./app/chat/useChatEvents";
import { ProjectPage } from "./app/projects";
import { ModelsPage } from "./app/models";
import { DashboardPage } from "./app/dashboard";
import { SettingsPage } from "./app/settings";

/**
 * App shell: navigation beside (or above, on narrow screens) the current screen.
 * Needs a `QueryClientProvider` and a router around it (see `main.tsx`).
 * New screens add a `<Route>` here and keep their own folder under `src/app/`.
 */
export default function App() {
  useChatEvents();
  return (
    <div className="flex h-dvh flex-col md:flex-row">
      <Sidebar />
      <main className="min-h-0 min-w-0 flex-1 overflow-auto">
        <Routes>
          <Route path="/" element={<Navigate to="/chat" replace />} />
          <Route path="/chat" element={<ChatPage />} />
          <Route path="/chat/:chatId" element={<ChatPage />} />
          <Route path="/projects/:projectId" element={<ProjectPage />} />
          <Route path="/models" element={<ModelsPage />} />
          <Route path="/dashboard" element={<DashboardPage />} />
          <Route path="/settings" element={<SettingsPage />} />
        </Routes>
      </main>
    </div>
  );
}
