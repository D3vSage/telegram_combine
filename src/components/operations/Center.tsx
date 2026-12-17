import { useState, useRef } from "react";
import { ProjectSelect } from "./Projects";
import { useText, useWorkspace } from "./store";
import { Jobs } from "./Jobs";
import { Channels } from "./Channels";
import { Notifications, Backups } from "./Protection";

export function Center({ inspect }: { inspect: () => void }) {
  const t = useText();
  const [tab, select] = useState(0);
  const [open, setOpen] = useState(false);
  const modal = useRef<HTMLDialogElement>(null);
  const { project } = useWorkspace().filter;
  const tabs = [t("Задачи", "Tasks"), t("Статистика", "Statistics"), t("Каналы", "Channels"), t("Резервные копии", "Backups"), "Telegram"];
  return <div className="ops flex flex-wrap items-center gap-2">
    <ProjectSelect />
    <button className="primary" onClick={() => { setOpen(true); modal.current?.showModal(); }}>{t("Центр задач", "Task center")}</button>
    <dialog ref={modal} onClose={() => setOpen(false)} className="w-[1100px] max-w-[94vw] h-[86vh] rounded-2xl bg-background text-foreground border border-border backdrop:bg-black/50">
      <header className="sticky top-0 z-10 bg-background p-5 border-b border-border space-y-4">
        <div className="row justify-between">
          <h2 className="text-xl font-semibold">{t("Рабочий центр", "Workspace")}</h2>
          {tab < 3 && <ProjectSelect />}
          <button aria-label={t("Закрыть", "Close")} onClick={() => modal.current?.close()}>×</button>
        </div>
        <div className="row">{tabs.map((name, i) => <button key={i} aria-pressed={tab === i} onClick={() => select(i)}>{name}</button>)}</div>
      </header>
      {open && <div className="p-5 space-y-4">
        {tab < 2 && <Jobs key={tab} stats={tab === 1} inspect={() => { modal.current?.close(); inspect(); }} />}
        {tab === 2 && <Channels key={project} inspect={() => { modal.current?.close(); inspect(); }} />}
        {tab === 3 && <Backups />}
        {tab === 4 && <Notifications />}
      </div>}
    </dialog>
  </div>;
}
