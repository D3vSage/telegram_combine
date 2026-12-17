import { useState, useEffect, useSyncExternalStore } from "react";
import { invoke } from "@tauri-apps/api/core";
import { toast } from "sonner";
import { report, save, useText, useWorkspace, workspace } from "./store";
import { date } from "./tasks";

type Channel = {
  id: string; username: string; title: string; members: number; broadcast: boolean;
  seen: number; runs: string[]; sources: string[]; language: string; topic: string; tags: string; notes: string;
};

// In-memory selection. Never overwrite the file saved on the link checker form.
let transfer: { links: string[]; project: string } | undefined;
const listeners = new Set<() => void>();
function subscribe(fn: () => void) {
  listeners.add(fn);
  return () => { listeners.delete(fn); };
}
export function sendLinks(links: string[], project: string) {
  if (project !== workspace().filter.project && !save({ filter: { project, tag: "", folder: "" } })) return false;
  transfer = { links, project };
  listeners.forEach(fn => fn());
  return true;
}
export function clearLinks() {
  transfer = undefined;
  listeners.forEach(fn => fn());
}
export function useLinks() {
  const { project } = useWorkspace().filter;
  const data = useSyncExternalStore(subscribe, () => transfer);
  return { links: data?.links, wrongProject: !!data && data.project !== project };
}

export function Channels({ inspect }: { inspect: () => void }) {
  const t = useText();
  const { project } = useWorkspace().filter;
  const [data, setData] = useState<Channel[]>([]);
  const [edit, setEdit] = useState<Channel>();
  const [query, setQuery] = useState("");
  const [run, setRun] = useState("");
  const [exclude, setExclude] = useState("");
  const [limit, setLimit] = useState(50);
  const [checked, setChecked] = useState(new Set<string>());
  const [refresh, reload] = useState(0);
  useEffect(() => {
    let alive = true;
    if ("__TAURI_INTERNALS__" in window) {
      invoke<Channel[]>("channels", { project }).then(result => {
        if (alive) setData(result);
      }).catch(e => toast.error(String(e)));
    }
    return () => { alive = false; };
  }, [project, refresh]);
  const runs = [...new Set(data.flatMap(row => row.runs))];
  const visible = data.filter(row => (!run || row.runs.includes(run)) && !row.runs.includes(exclude) &&
    [row.username, row.title, row.notes, row.tags, row.topic, row.language, row.id, ...row.sources]
      .join(" ").toLowerCase().includes(query.toLowerCase()));
  const selected = visible.filter(row => checked.has(row.id));
  const links = selected.map(row => "https://t.me/" + row.username);
  const exportRows = () => [["link", "id", "title", "members", "type", "seen", "source", "language", "topic", "tags", "notes"],
    ...selected.map((row, i) => [links[i], row.id, row.title, String(row.members), row.broadcast ? "channel" : "group",
      date(row.seen), row.sources.join(", "), row.language, row.topic, row.tags, row.notes])];
  async function commit() {
    try {
      await invoke("annotate_channel", { project, channel: edit });
      setEdit(undefined);
      reload(n => n + 1);
    } catch (error) { toast.error(String(error)); }
  }
  return <>
    <p>{t("Публичные каналы и группы из глобального поиска и проверки ссылок.", "Public channels and groups from search and link checks.")}</p>
    <div className="row">
      <input placeholder={t("Поиск по базе", "Search catalog")} value={query} onChange={e => setQuery(e.target.value)} />
      <select value={run} onChange={e => setRun(e.target.value)}><option value="">{t("Все запуски", "All runs")}</option>
        {runs.map(key => <option key={key} value={key}>{key.slice(0, 8)}</option>)}
      </select>
      <select value={exclude} onChange={e => setExclude(e.target.value)}><option value="">{t("Исключить из запуска…", "Exclude results of…")}</option>
        {runs.map(key => <option key={key} value={key}>{key.slice(0, 8)}</option>)}
      </select>
      <button onClick={() => reload(n => n + 1)}>{t("Обновить", "Reload")}</button>
    </div>
    <div className="row">
      <button onClick={() => setChecked(new Set(selected.length === visible.length ? [] : visible.map(row => row.id)))}>
        {t("Выбрать все", "Select all")} · {selected.length} / {visible.length}
      </button>
      <button disabled={!links.length} className="primary" onClick={() => {
        if (sendLinks(links, project)) inspect();
      }}>{t("В проверку ссылок →", "Send to link checker →")}</button>
      {(["txt", "json", "csv", "xlsx"] as const).map(ext => <button key={ext} disabled={!links.length}
        onClick={() => report(ext, exportRows(), selected)}>{ext.toUpperCase()}</button>)}
    </div>
    {edit && <div className="panel">
      <strong>{edit.title}</strong>
      <div className="row">
        {(["language", "topic", "tags", "notes"] as const).map((field, i) => <input key={field}
          placeholder={t(["Язык", "Тематика", "Теги", "Заметки"][i], field)} value={edit[field]}
          onChange={e => setEdit({ ...edit, [field]: e.target.value })} />)}
        <button onClick={commit}>{t("Сохранить", "Save")}</button>
        <button onClick={() => setEdit(undefined)}>×</button>
      </div>
    </div>}
    {visible.slice(0, limit).map(row => <div className="panel" key={row.id}>
      <div className="row">
        <input type="checkbox" checked={checked.has(row.id)} onChange={() => {
          const next = new Set(checked);
          if (!next.delete(row.id)) next.add(row.id);
          setChecked(next);
        }} />
        <strong>{row.title}</strong> @{row.username} · {row.members} · {row.broadcast ? t("Канал", "Channel") : t("Группа", "Group")}
        <button className="ml-auto" onClick={() => setEdit(row)}>{t("Изменить", "Edit")}</button>
      </div>
      <small>{[row.id, date(row.seen), ...row.sources, row.language, row.topic, row.tags, row.notes].filter(Boolean).join(" · ")}</small>
    </div>)}
    {visible.length > limit && <button onClick={() => setLimit(limit + 50)}>{t("Ещё", "More")}</button>}
  </>;
}
