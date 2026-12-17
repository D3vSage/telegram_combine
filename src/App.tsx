import { useEffect, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import { WifiOff, X } from "lucide-react";
import { toast } from "sonner";
import { Dashboard } from "@/components/Dashboard";
import { ToolsRecommendation } from "@/components/ToolsRecommendation";
import { Toaster } from "@/components/ui/sonner";
import { I18nProvider } from "@/i18n";
import { en } from "@/i18n/en";
import { ru } from "@/i18n/ru";

const IS_DEV = !("__TAURI_INTERNALS__" in window);

function App() {
  const [size, setSize] = useState<number | null | undefined>(IS_DEV ? null : undefined);
  const [error, setError] = useState("");
  const [busy, setBusy] = useState(false);
  const ru = (localStorage.getItem("app_locale") || navigator.language).startsWith("ru");
  useEffect(() => {
    if (IS_DEV) return;
    let active = true;
    invoke<number | null>("profile_choice")
      .then(value => { if (active) setSize(value); })
      .catch(e => { if (active) setError(String(e)); });
    return () => { active = false; };
  }, []);
  const start = async (copy: boolean) => {
    setBusy(true);
    try {
      await invoke("initialize_profile", { import: copy });
      setSize(null);
    } catch (e) { setError(String(e)); }
    finally { setBusy(false); }
  };
  if (size === null) return <Workspace />;
  return <main className="mx-auto mt-32 max-w-lg space-y-5 rounded-xl border bg-card p-6">
    <h1 className="text-xl font-semibold">Telegram Combine · D3vSage</h1>
    {size !== undefined ? <>
      <p>{ru ? "Найден локальный профиль Kastor. Закройте Kastor перед копированием. Будет скопирована вся папка, включая сессии, историю и настройки. Оригинал сохранится." : "Local Kastor profile found. Close Kastor before copying. The whole folder, including sessions, history and settings, will be copied. The original will be kept."}</p>
      <button className="rounded bg-primary px-4 py-2 text-primary-foreground" disabled={busy} onClick={() => start(true)}>
        {ru ? "Копировать" : "Copy"} · {(size / 1048576).toFixed(1)} MiB
      </button>
    </> : !error && <p>{ru ? "Проверка профиля…" : "Checking profile…"}</p>}
    {(size !== undefined || error) && <button className="ml-3 rounded border px-4 py-2" disabled={busy} onClick={() => start(false)}>
      {ru ? "Начать с нуля" : "Start fresh"}
    </button>}
    {busy && <p>{ru ? "Подготовка профиля…" : "Preparing profile…"}</p>}
    {error && <p role="alert" className="text-destructive">{error}</p>}
  </main>;
}

function Workspace() {
  const [showToolsRec, setShowToolsRec] = useState(false);

  useEffect(() => {
    if (!localStorage.getItem("tools_rec_skipped")) setShowToolsRec(true);
  }, []);

  useEffect(() => {
    if (IS_DEV) return;

    invoke<boolean>("check_telegram_connectivity").then((ok) => {
      if (ok) return;
      const locale = localStorage.getItem("app_locale") || "en";
      const dict = locale === "en" ? en : ru;
      toast.custom(
        (id) => (
          <div className="update-toast">
            <div className="update-toast__icon"><WifiOff className="h-4 w-4" /></div>
            <div className="min-w-0 flex-1">
              <div className="update-toast__title">{dict.telegramUnavailable.title}</div>
              <div className="update-toast__text">{dict.telegramUnavailable.description}</div>
            </div>
            <button className="update-toast__close" type="button" onClick={() => toast.dismiss(id)}>
              <X className="h-4 w-4" />
            </button>
          </div>
        ),
        { duration: 20000, position: "bottom-right" }
      );
    }).catch(() => {});
  }, []);

  return (
    <I18nProvider>
      <Toaster />
      {showToolsRec ? <ToolsRecommendation onDismiss={() => setShowToolsRec(false)} /> : <Dashboard />}
    </I18nProvider>
  );
}

export default App;
