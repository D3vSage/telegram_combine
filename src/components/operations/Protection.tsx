import { useState, useEffect, useRef } from "react";
import { toast } from "sonner";
import { invoke } from "@tauri-apps/api/core";
import { parseWorkspace } from "@/lib/workspace";
import { save, useText, workspace } from "./store";
import { confirmRun } from "./launch";
import { date } from "./tasks";

// The timer outlives the dialog, but never persists the password across restarts.
let schedule: ReturnType<typeof setInterval> | undefined;
export function Backups() {
  const t = useText();
  const [files, setFiles] = useState<string[]>([]);
  const [name, setName] = useState("");
  const [part, setPart] = useState("verify");
  const [password, setPassword] = useState("");
  const [keep, setKeep] = useState(10);
  const [hours, setHours] = useState(24);
  const [auto, setAuto] = useState(!!schedule);
  const [busy, setBusy] = useState(false);
  async function list() {
    const data = await invoke<string[]>("backups");
    setFiles(data);
    setName(data[0] ?? "");
  }
  useEffect(() => {
    if ("__TAURI_INTERNALS__" in window) list().catch(error => toast.error(String(error)));
  }, []);
  async function backup() {
    await invoke("create_backup", { workspace: JSON.stringify(workspace()), password, keep });
  }
  async function submit(action: "create" | "schedule" | "read") {
    setBusy(true);
    try {
      if (action === "read") {
        if (part !== "verify" && !await confirmRun(t(
          "Заменить раздел данными копии? Текущее состояние будет сохранено. Завершите задачи и сохраните изменения.",
          "Replace this section from backup? Current data will be backed up first. Finish jobs and save changes."
        ), t("ru", "en") === "ru", false)) return;
        const raw = await invoke<string | null>("read_backup", { workspace: JSON.stringify(workspace()), password, name, part });
        if (raw && !save(parseWorkspace(raw), true)) return;
        if (part === "settings") toast.info(t("Перезапустите приложение, чтобы обновить открытые формы", "Restart to refresh open forms"));
      } else {
        await backup();
        if (action === "schedule") {
          clearInterval(schedule);
          schedule = setInterval(() => backup().catch(error => toast.error(String(error))), hours * 3600000);
          setAuto(true);
        }
      }
      setPassword("");
      toast.success(t("Готово", "Done"));
      await list();
    } catch (error) { toast.error(String(error)); }
    finally { setBusy(false); }
  }
  return <fieldset disabled={busy} className="panel">
    <strong>{t("Локальные копии · AES-256-GCM", "Local snapshots · AES-256-GCM")}</strong>
    <p>{t("Проекты, пресеты, настройки приложения, каталог и статистика. Без файлов сессий, переписки и токена бота. Пароль восстановить нельзя.",
      "Projects, presets, app settings, catalog and statistics. Excludes sessions, messages and bot token. Passwords cannot be recovered.")}</p>
    <small>%LOCALAPPDATA%\telegram_combine\backups</small>
    <div className="row">
      <input type="password" autoComplete="new-password" value={password} onChange={e => setPassword(e.target.value)} placeholder={t("Пароль от 12 символов", "Password, min 12 chars")} />
      <label>{t("Хранить", "Keep")} <input type="number" min={2} max={100} value={keep} onChange={e => setKeep(+e.target.value)} /></label>
      <button disabled={password.length < 12 || keep < 2 || keep > 100} onClick={() => submit("create")}>{t("Создать копию", "Back up")}</button>
    </div>
    <div className="row">
      <select value={hours} onChange={e => setHours(+e.target.value)}>
        {[1, 6, 12, 24].map(h => <option key={h} value={h}>{h} h</option>)}
      </select>
      {auto ? <button onClick={() => { clearInterval(schedule); schedule = undefined; setAuto(false); }}>{t("Выключить расписание", "Disable schedule")}</button> :
        <button disabled={password.length < 12 || keep < 2 || keep > 100} onClick={() => submit("schedule")}>{t("Создать и повторять до выхода", "Back up and repeat until exit")}</button>}
      <button onClick={() => list().catch(e => toast.error(String(e)))}>{t("Обновить список", "Refresh list")}</button>
    </div>
    <div className="row">
      <select value={name} onChange={e => setName(e.target.value)}>
        {!files.length && <option>{t("Копий нет", "No backups")}</option>}
        {files.map(file => <option key={file} value={file}>{date(Number(file.split(".")[0]))}</option>)}
      </select>
      <select value={part} onChange={e => setPart(e.target.value)}>
        <option value="verify">{t("Проверить целостность", "Verify integrity")}</option>
        <option value="workspace">{t("Восстановить проекты и пресеты", "Restore projects and presets")}</option>
        <option value="settings">{t("Восстановить настройки", "Restore settings")}</option>
        <option value="catalog">{t("Восстановить каталог и статистику", "Restore catalog and statistics")}</option>
      </select>
      <button disabled={!name || password.length < 12} onClick={() => submit("read")}>{t("Выполнить", "Run")}</button>
    </div>
  </fieldset>;
}

export function Notifications() {
  const t = useText();
  const [state, setState] = useState([false, false]);
  const [busy, setBusy] = useState(false);
  const [events, setEvents] = useState(["Partial", "Failed"]);
  const token = useRef<HTMLInputElement>(null);
  const chat = useRef<HTMLInputElement>(null);
  useEffect(() => {
    if (!("__TAURI_INTERNALS__" in window)) return;
    const poll = () => invoke<boolean[]>("bot_state").then(setState).catch(e => toast.error(String(e)));
    void poll();
    const timer = setInterval(poll, 5000);
    return () => clearInterval(timer);
  }, []);
  async function toggle(enable: boolean) {
    setBusy(true);
    try {
      const bot = enable ? { token: token.current!.value.trim(), chat: chat.current!.value.trim(), events } : null;
      await invoke("configure_bot", { bot });
      setState([enable, false]);
      token.current!.value = "";
    } catch (error) { toast.error(String(error)); }
    finally { setBusy(false); }
  }
  return <fieldset disabled={busy} className="panel">
    <strong>{t("Исходящие уведомления до закрытия приложения", "Outgoing notifications until exit")} · {state[0] ? "ON" : "OFF"}</strong>
    <p>{t("Тест отправляется сразу. В сообщении только модуль, статус, счётчики и время.", "Sends a test immediately. Messages include only module, status, counts and duration.")}</p>
    {state[1] && <p>{t("Ошибка доставки. Проверьте подключение.", "Delivery failure. Check connectivity.")}</p>}
    <div className="row">
      <input type="password" autoComplete="off" placeholder="Bot token" ref={token} />
      <input placeholder="Chat ID" ref={chat} />
    </div>
    <div className="row">
      {["Done", "Finished", "Partial", "Failed", "Stopped", "Daily"].map((key, index) =>
        <label key={key}><input type="checkbox" checked={events.includes(key)} onChange={e => setEvents(e.target.checked ? [...events, key] : events.filter(v => v !== key))} />
          {" "}{t(["Успех", "Завершение", "Частично", "Ошибка", "Остановка", "Каждые 24 ч"][index], key)}</label>)}
    </div>
    <div className="row">
      <button disabled={!events.length} onClick={() => toggle(true)}>{t("Отправить тест и включить", "Send test and enable")}</button>
      <button disabled={!state[0]} onClick={() => toggle(false)}>{t("Отключить", "Disconnect")}</button>
    </div>
  </fieldset>;
}
