import { useEffect } from "react";
import { Navigate, Route, Routes, useLocation } from "react-router";
import { isMobile } from "./lib/api";
import { PhoneShell } from "./components/PhoneNav";
import { Sidebar } from "./components/Sidebar";
import { ChatPage } from "./app/chat";
import { useChatEvents } from "./app/chat/useChatEvents";
import { ProjectPage } from "./app/projects";
import { ModelsPage } from "./app/models";
import { DashboardPage } from "./app/dashboard";
import { SettingsPage } from "./app/settings";
import { SetupRoute, useNeedsSetup } from "./app/setup";
import { ConnectRoute } from "./app/connect";
import "./styles/phone.css";

/**
 * App shell: the full-page setup and connect flows, or navigation beside (or above, on narrow
 * screens) the current screen. Sends a first launch to setup.
 * Needs a `QueryClientProvider` and a router around it (see `main.tsx`).
 */
export default function App() {
  useChatEvents();
  const { pathname } = useLocation();
  const { needsSetup, loading } = useNeedsSetup();
  const fullPage = pathname.startsWith("/setup") || pathname.startsWith("/connect");
  // A phone is always a client: it starts at Connect, never at the hardware check, and has no Dashboard.
  const phone = isMobile();
  useEffect(() => {
    document.documentElement.classList.toggle("onyx-phone", phone);
  }, [phone]);

  if (loading) return <div className="h-dvh bg-stone-950" aria-busy="true" />;
  if (needsSetup && !fullPage) return <Navigate to={phone ? "/connect" : "/setup"} replace />;

  if (fullPage) {
    return (
      <Routes>
        <Route path="/setup" element={phone ? <Navigate to="/connect" replace /> : <SetupRoute />} />
        <Route path="/connect" element={<ConnectRoute />} />
      </Routes>
    );
  }

  if (phone) {
    return (
      <PhoneShell>
        <Routes>
          <Route path="/" element={<Navigate to="/chat" replace />} />
          <Route path="/chat" element={<ChatPage />} />
          <Route path="/chat/:chatId" element={<ChatPage />} />
          <Route path="/projects/:projectId" element={<ProjectPage />} />
          <Route path="/models" element={<ModelsPage />} />
          <Route path="/settings" element={<SettingsPage />} />
          <Route path="*" element={<Navigate to="/chat" replace />} />
        </Routes>
      </PhoneShell>
    );
  }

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
          <Route path="*" element={<Navigate to="/chat" replace />} />
        </Routes>
      </main>
    </div>
  );
}
