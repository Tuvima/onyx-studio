import { Navigate, Route, Routes } from "react-router";
import { Sidebar } from "./components/Sidebar";
import { ChatPage } from "./app/chat";
import { ModelsPage } from "./app/models";
import { DashboardPage } from "./app/dashboard";
import { SettingsPage } from "./app/settings";

/** App shell: navigation beside (or above, on narrow screens) the current screen. */
export default function App() {
  return (
    <div className="flex min-h-full flex-col md:h-screen md:flex-row">
      <Sidebar />
      <main className="min-w-0 flex-1 overflow-auto">
        <Routes>
          <Route path="/" element={<Navigate to="/chat" replace />} />
          <Route path="/chat" element={<ChatPage />} />
          <Route path="/models" element={<ModelsPage />} />
          <Route path="/dashboard" element={<DashboardPage />} />
          <Route path="/settings" element={<SettingsPage />} />
        </Routes>
      </main>
    </div>
  );
}
