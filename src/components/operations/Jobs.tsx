import { useState } from "react";
import { toast } from "sonner";
import { invoke } from "@tauri-apps/api/core";
import { useI18n, useT } from "@/i18n";
import { isActive, statusLabel } from "@/lib/taskState";
import { retryIds } from "@/lib/workspace";
import { report, useText, useWorkspace } from "./store";
import { date, elapsed, useTasks, type Task } from "./tasks";
import { sendLinks } from "./Channels";
import { launch } from "./launch";

function reasons({ run, reasons }: Task) {
  if (reasons) return reasons;
  const counts: Record<string, number> = {};
  for (const reason of Object.values(run.checks?.failures ?? {})) counts[reason] = (counts[reason] ?? 0) + 1;
  return counts;
}
function table(rows: Task[]) {
  return [["run", "project", "module", "status", "created", "seconds", "total", "processed", "errors", "reasons"],
    ...rows.map(task => [task.run.key, task.run.project, task.kind, task.status, date(task.run.created),
      String(Math.round(elapsed(task))), String(task.run.total), String(task.run.processed),
      String(task.run.errors), JSON.stringify(reasons(task))])];
}
function Job({ task, inspect }: { task: Task; inspect: () => void }) {
  const { run, status, kind } = task;
  const t = useText();
  const ru = useI18n().locale === "ru";
  const translate = useT();
  const active = isActive(task);
  const retry = !active && run.checks ? retryIds(run.checks) : [];
  const speed = elapsed(task) ? run.processed / elapsed(task) : 0;
  const canPause = status === "Queued" || (status === "Running" &&
    ["validate", "proxy_validate", "link_checker", "global_search"].includes(kind));
  const [pending, setPending] = useState(false);
  async function act(work: () => Promise<unknown>) {
    if (pending) return;
    setPending(true);
    try {
      if (await work() === false) toast.error(t("Задача уже закрыта", "Task closed"));
    } catch (error) {
      if (error !== "Task cancelled") toast.error(String(error));
    } finally { setPending(false); }
  }
  const completed = new Set(run.checks?.completed);
  async function replay() {
    if (kind === "link_checker") {
      if (sendLinks(retry, run.project)) inspect();
      return;
    }
    if (kind !== "validate" && kind !== "proxy_validate") return;
    const c = run.checks!;
    return launch(kind === "validate" ? "enqueue_validate" : "enqueue_validate_proxies", {
      ids: retry, threads: c.threads, checkRestrictions: c.restrictions, check2fa: c.two_fa, checkAging: c.aging,
    }, run.project);
  }
  return <article className="panel">
    <div className="row justify-between">
      <strong>{task.description || kind}</strong>
      <span className="text-primary">{run.interrupted ? t("Прервано при закрытии", "Interrupted") :
        run.paused ? t("Пауза", "Paused") : statusLabel(status, ru, translate)}</span>
    </div>
    <small>{date(run.created)} · {run.key.slice(0, 8)} · {kind} · {run.project || "—"} · {Math.round(elapsed(task))} s</small>
    {run.total > 0 && <>
      <progress className="w-full accent-primary" max={run.total} value={run.processed} />
      <div className="row">
        <b>{run.processed} / {run.total}</b>
        <span>{t("С ошибкой", "Errors")} · {run.errors}</span>
        {speed > 0 && <small>{Math.round(speed * 60)} / min {active && !run.paused && " · ETA " + Math.ceil(Math.max(0, run.total - run.processed) / speed) + " s"}</small>}
      </div>
    </>}
    <fieldset className="row" disabled={pending}>
      {status === "Queued" && <select aria-label={t("Приоритет", "Priority")} value={run.priority}
        onChange={e => void act(() => invoke("adjust_task", { key: run.key, priority: Number(e.target.value) }))}>
        <option value={1}>{t("Высокий", "High")}</option><option value={0}>{t("Обычный", "Normal")}</option><option value={-1}>{t("Низкий", "Low")}</option>
      </select>}
      {canPause && status === "Running" && <label>{t("Доп. задержка", "Extra delay")} <select value={run.extra_delay}
        onChange={e => void act(() => invoke("adjust_task", { key: run.key, extraDelay: Number(e.target.value) }))}>
        {[0, 1, 5, 10, 30, 60].map(n => <option key={n} value={n}>{n} s</option>)}
      </select></label>}
      {canPause && <button onClick={() => void act(() => invoke("adjust_task", { key: run.key, pause: !run.paused }))}>
        {run.paused ? t("Продолжить", "Resume") : t("Пауза", "Pause")}
      </button>}
      {active && status !== "Stopping" && <button onClick={() => void act(() => invoke("stop_task", { taskId: task.id, key: run.key }))}>{t("Остановить", "Stop")}</button>}
      {retry.length > 0 && <button onClick={() => void act(replay)}>{t("Повторить ошибки и незавершённые", "Retry failed and unfinished")} · {retry.length}</button>}
      <button onClick={() => report("csv", run.checks ? [
        ["id", "status"], ...run.checks.ids.map(id => [id, run.checks!.failures[id] || (completed.has(id) ? "done" : "unfinished")]),
      ] : table([task]))}>CSV</button>
    </fieldset>
    {run.checks && run.errors > 0 && <details><summary>{t("Ошибки", "Errors")}</summary>
      {Object.entries(run.checks.failures).slice(0, 100).map(([id, msg]) => <p key={id}>{id} · {msg}</p>)}
    </details>}
  </article>;
}

export function Jobs({ stats, inspect }: { stats: boolean; inspect: () => void }) {
  const t = useText();
  const tasks = useTasks(stats);
  const [kind, setKind] = useState("");
  const [from, setFrom] = useState("");
  const [to, setTo] = useState("");
  const [limit, setLimit] = useState(30);
  const { project } = useWorkspace().filter;
  const filtered = tasks.filter(task => (!project || project === task.run.project) &&
    (!kind || task.kind === kind) && (!from || task.run.created >= +new Date(from + "T00:00:00")) &&
    (!to || task.run.created <= +new Date(to + "T23:59:59.999")));
  const done = filtered.filter(task => !isActive(task));
  const modules = new Map<string, number>();
  const errors = new Map<string, number>();
  const days = new Map<string, number>();
  function count(map: Map<string, number>, key: string, value = 1) { map.set(key, (map.get(key) ?? 0) + value); }
  for (const task of done) {
    count(modules, task.kind);
    count(days, task.run.created ? new Date(task.run.created).toLocaleDateString() : "—");
    for (const [reason, n] of Object.entries(reasons(task))) count(errors, reason, n);
  }
  const timed = done.filter(task => task.run.started && task.run.ended);
  const avg = timed.reduce((sum, task) => sum + elapsed(task), 0) / (timed.length || 1);
  const measured = done.filter(task => ["Done", "Partial", "Failed"].includes(task.status) && !task.run.interrupted);
  const success = measured.filter(task => task.status === "Done").length;
  return <>
    <div className="row">
      <select value={kind} onChange={e => setKind(e.target.value)}>
        <option value="">{t("Все модули", "All modules")}</option>
        {[...new Set(tasks.map(task => task.kind))].sort().map(k => <option key={k}>{k}</option>)}
      </select>
      <input type="date" value={from} onChange={e => setFrom(e.target.value)} />
      <input type="date" value={to} onChange={e => setTo(e.target.value)} />
      {[1, 7, 30].map(n => <button key={n} onClick={() => {
        const d = new Date();
        d.setDate(d.getDate() - n + 1);
        setFrom(new Date(+d - d.getTimezoneOffset() * 60000).toISOString().slice(0, 10)); setTo("");
      }}>{n} {t("дн.", "d")}</button>)}
      <button onClick={() => { setFrom(""); setTo(""); }}>{t("Всё время", "All time")}</button>
      {(["csv", "xlsx"] as const).map(ext => <button key={ext} onClick={() => report(ext, table(filtered))}>{ext.toUpperCase()}</button>)}
    </div>
    {stats && <>
      <div className="grid gap-3 grid-cols-3">
        {[[t("Завершено", "Closed"), done.length], [t("Успех среди известных исходов", "Success among known outcomes"), measured.length ? Math.round(100 * success / measured.length) + "%" : "—"],
          [t("Среднее время", "Mean duration"), timed.length ? Math.round(avg) + " s" : "—"]].map(([label, value]) =>
          <div className="panel" key={label}><small>{label}</small><div className="text-2xl">{value}</div></div>)}
      </div>
      <div className="grid gap-3 md:grid-cols-3">
        {[modules, days, errors].map((map, i) => <div key={i} className="panel">
          <strong>{[t("Модули", "Modules"), t("Дни", "Days"), t("Причины ошибок", "Error reasons")][i]}</strong>
          {[...map].slice(0, 30).map(([key, n]) => <div key={key}>
            <div className="row justify-between">{key} <b>{n}</b></div>
            <div className="h-1 rounded bg-primary" style={{ width: n / Math.max(...map.values()) * 100 + "%" }} />
          </div>)}
          {!map.size && <p>—</p>}
        </div>)}
      </div>
    </>}
    {!filtered.length && <div className="panel">{t("Задач нет", "No tasks")}</div>}
    {filtered.slice(0, limit).map((task, i) => <Job key={task.run.key || i} task={task} inspect={inspect} />)}
    {filtered.length > limit && <button onClick={() => setLimit(limit + 30)}>{t("Ещё", "More")}</button>}
  </>;
}
