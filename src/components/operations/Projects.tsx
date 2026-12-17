import { useState } from "react";
import { emptyFilter, type Meta } from "@/lib/workspace";
import { save, useText, useWorkspace } from "./store";
import { date, useTasks } from "./tasks";
import { statusLabel } from "@/lib/taskState";
import { useI18n, useT } from "@/i18n";

export function ProjectSelect() {
  const { projects, filter } = useWorkspace();
  const t = useText();
  return <select aria-label={t("Проект", "Project")} value={filter.project}
    onChange={e => save({ filter: { ...emptyFilter, project: e.target.value } })}>
    <option value="">{t("Все проекты", "All projects")}</option>
    {projects.map(p => <option key={p}>{p}</option>)}
  </select>;
}

export function Scope() {
  const t = useText();
  const { saved, filter } = useWorkspace();
  return <div className="ops flex flex-wrap items-center gap-2">
    <ProjectSelect />
    <input className="w-36" value={filter.folder} placeholder={t("Папка", "Folder")} onChange={e => save({ filter: { ...filter, folder: e.target.value } })} />
    <input className="w-28" value={filter.tag} placeholder={t("Тег", "Tag")} onChange={e => save({ filter: { ...filter, tag: e.target.value } })} />
    <select value="" onChange={e => e.target.value && save({ filter: saved[e.target.value] })}>
      <option value="">{t("Выборки", "Filters")}</option>
      {Object.keys(saved).map(name => <option key={name}>{name}</option>)}
    </select>
    <button onClick={() => save({ filter: emptyFilter })}>{t("Сбросить", "Reset")}</button>
  </div>;
}

const blank: Meta = { project: "", folder: "", tags: "", note: "", color: "#8b5cf6", history: [] };
type Account = { id: string; name: string; username: string; role: string; two_fa: string; status: string; proxy?: string };

export function Projects({ selected, card, close }: { selected: Set<string>; card?: Account; close: () => void }) {
  const t = useText();
  const { projects, accounts, saved, filter } = useWorkspace();
  const [name, setName] = useState("");
  const [target, setTarget] = useState("");
  const [folder, setFolder] = useState("");
  const [tags, setTags] = useState("");
  const [color, setColor] = useState(blank.color);
  const title = name.trim();
  function assign() {
    const next = { ...accounts };
    const path = folder.split("/").map(s => s.trim()).filter(Boolean).join("/");
    for (const id of selected) {
      const old = accounts[id] ?? blank;
      const event = [date(Date.now()), target || "—", path, tags].join(" · ");
      next[id] = { ...old, project: target, folder: path, tags, color, history: [event, ...old.history].slice(0, 100) };
    }
    save({ accounts: next });
  }
  return <div className="ops panel">
    <Scope />
    <details>
      <summary>{t("Проекты и разметка", "Projects and labels")} · {selected.size}</summary>
      <div className="row mt-3">
        <input placeholder={t("Имя проекта / выборки", "Project / filter name")} maxLength={70} value={name} onChange={e => setName(e.target.value)} />
        <button disabled={!title || projects.includes(title)} onClick={() => {
          if (save({ projects: [...projects, title] })) { setName(""); setTarget(title); }
        }}>{t("Создать проект", "New project")}</button>
        <button disabled={!title} onClick={() => save({ saved: { ...saved, [title]: filter } })}>{t("Сохранить выборку", "Save filter")}</button>
        <button disabled={!Object.prototype.hasOwnProperty.call(saved, title)} onClick={() => {
          const next = { ...saved }; delete next[title]; save({ saved: next });
        }}>{t("Удалить выборку", "Delete filter")}</button>
      </div>
      <div className="row mt-3">
        <select value={target} onChange={e => setTarget(e.target.value)}>
          <option value="">{t("Без проекта", "Unassigned")}</option>
          {projects.map(p => <option key={p}>{p}</option>)}
        </select>
        <input placeholder={t("Папка/подпапка", "Folder/subfolder")} value={folder} onChange={e => setFolder(e.target.value)} />
        <input placeholder={t("Теги через запятую", "Comma-separated tags")} value={tags} onChange={e => setTags(e.target.value)} />
        <input type="color" value={color} onChange={e => setColor(e.target.value)} />
        <button disabled={!selected.size} onClick={assign}>{t("Заменить разметку", "Replace labels")} · {selected.size}</button>
      </div>
    </details>
    {card && <Card key={card.id} account={card} close={close} />}
  </div>;
}

function Card({ account: a, close }: { account: Account; close: () => void }) {
  const { accounts } = useWorkspace();
  const meta = accounts[a.id] ?? blank;
  const [note, setNote] = useState(meta.note);
  const t = useText();
  const ru = useI18n().locale === "ru";
  const translate = useT();
  const tasks = useTasks(true, a.id);
  return <div className="fixed inset-0 z-50 bg-black/50 flex justify-end" onClick={e => e.target === e.currentTarget && close()}>
    <section className="w-[500px] max-w-full p-6 bg-background overflow-y-auto space-y-4" role="dialog">
      <div className="row justify-between"><strong>{a.name} · {a.username || a.id}</strong><button onClick={close}>×</button></div>
      <div className="panel">
        <p>{[a.status, a.role, meta.project, meta.folder, meta.tags].filter(Boolean).join(" · ")}</p>
        <p>2FA · {a.two_fa ? t("Есть", "Set") : "—"} · {a.proxy ? t("Прокси назначен", "Proxy assigned") : t("Без привязки", "No proxy")}</p>
        <textarea className="w-full" placeholder={t("Заметка", "Note")} value={note} onChange={e => setNote(e.target.value)} />
        <button onClick={() => save({ accounts: { ...accounts, [a.id]: { ...meta, note, history: [date(Date.now()) + t(" · заметка", " · note"), ...meta.history].slice(0, 100) } } })}>{t("Сохранить", "Save")}</button>
        {meta.history.map((line, i) => <small className="block" key={i}>{line}</small>)}
      </div>
      <strong>{t("Задачи и ошибки", "Tasks and errors")} · {tasks.length}</strong>
      {tasks.map(task => <div className="panel" key={task.run.key}>
        <small>{date(task.run.created)} · {task.run.project}</small>
        <p>{task.kind} · {statusLabel(task.status, ru, translate)} {task.run.checks?.failures[a.id]}</p>
      </div>)}
    </section>
  </div>;
}
