import { useEffect, useRef } from "react";
import { Navigate, Route, Routes, useLocation, useNavigate } from "react-router";
import { isMobile } from "./lib/api";
import { PhoneShell } from "./components/PhoneNav";
import { Sidebar } from "./components/Sidebar";
import { DownloadToasts } from "./components/Downloads";
import { ChatPage } from "./app/chat";
import { useChatEvents } from "./app/chat/useChatEvents";
import { startSandboxService } from "./lib/sandbox/service";
import { ProjectPage } from "./app/projects";
import { ModelsPage } from "./app/models";
import { DashboardPage } from "./app/dashboard";
import { SettingsPage } from "./app/settings";
import { ConnectRoute } from "./app/connect";
import { SetupRoute } from "./app/setup";
import { EngineBanner } from "./app/launch/EngineBanner";
import { useFirstLaunch } from "./app/launch/firstLaunch";
import "./styles/phone.css";

/**
 * App shell: navigation beside (or above, on narrow screens) the current screen, the engine-install banner,
 * and the download toast. The first launch checks this PC silently, then a host gets the short skippable setup
 * (once) and a client opens on Connect.
 * Needs a `QueryClientProvider` and a router around it (see `main.tsx`).
 */
export default function App() {
  useChatEvents();
  // P42: Python cards this screen allowed run here (isolated, no internet), whichever screen is open meanwhile.
  useEffect(() => startSandboxService(), []);
  const { pathname } = useLocation();
  const navigate = useNavigate();
  const launch = useFirstLaunch();
  const landed = useRef(false);
  // A phone is always a client: its first launch is Connect (never the engine banner), and it has no Dashboard.
  const phone = isMobile();
  useEffect(() => {
    document.documentElement.classList.toggle("onyx-phone", phone);
  }, [phone]);

  useEffect(() => {
    if (launch.data && !landed.current) {
      landed.current = true;
      void navigate(launch.data, { replace: true });
    }
  }, [launch.data, navigate]);

  if (launch.isLoading) return <div className="h-dvh bg-stone-950" aria-busy="true" />;

  if (pathname.startsWith("/setup") && !phone) {
    return (
      <Routes>
        <Route path="/setup" element={<SetupRoute />} />
      </Routes>
    );
  }

  if (pathname.startsWith("/connect")) {
    return (
      <Routes>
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
        <DownloadToasts />
      </PhoneShell>
    );
  }

  return (
    <div className="flex h-dvh flex-col md:flex-row">
      <Sidebar />
      <div className="flex min-h-0 min-w-0 flex-1 flex-col">
        <EngineBanner />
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
      <DownloadToasts />
    </div>
  );
}
