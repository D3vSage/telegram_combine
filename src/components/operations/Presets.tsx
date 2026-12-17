import { useEffect, useRef, useState } from "react";
import { toast } from "sonner";
import { pickOptions, type Preset } from "@/lib/workspace";
import { report, save, useText, useWorkspace } from "./store";

export function Presets<T extends object>({ module, value, apply, defaults, disabled }: {
  module: string; value: T; apply: (next: T) => void; defaults: T; disabled: boolean;
}) {
  const { presets, filter: { project } } = useWorkspace();
  const t = useText();
  const [name, setName] = useState("");
  const [selected, select] = useState("");
  const own = (p: Preset) => p.module === module && p.project === project;
  const list = presets.filter(own);
  const preset = list.find(p => p.name === selected);
  const last = useRef<string | null>(null);
  function load(source: object) {
    apply({ ...value, ...pickOptions(defaults, source) });
  }
  useEffect(() => {
    if (disabled || last.current === project) return;
    const pinned = list.find(p => p.pinned);
    if (pinned) load(pinned.data);
    else if (last.current !== null) load(defaults);
    select(pinned?.name ?? "");
    setName("");
    last.current = project;
  }, [project, disabled]);

  function add(data: object, rename = false) {
    const title = name.trim();
    const options = pickOptions(defaults, data);
    if (!title || list.some(p => p.name === title) || !Object.keys(options).length) {
      toast.error(t("Проверьте имя и параметры", "Check name and options"));
      return;
    }
    const next = { project, module, name: title, data: options, pinned: rename && !!preset?.pinned };
    if (save({ presets: [...presets.filter(p => !rename || p !== preset), next] })) {
      select(title);
      setName("");
    }
  }
  async function importPreset(file: File) {
    try {
      if (file.size > 65536) throw Error();
      const p = JSON.parse(await file.text());
      if (p.version !== 1 || p.module !== module || !p.data || typeof p.data !== "object") throw Error();
      add(p.data);
    } catch { toast.error(t("Несовместимый пресет", "Incompatible preset")); }
  }
  return <details className="ops text-sm">
    <summary>{t("Пресеты", "Presets")} · {project || t("Общие", "Shared")} · {list.length}</summary>
    <fieldset disabled={disabled} className="mt-3 space-y-2">
      <p className="text-muted-foreground">{t("Числа, переключатели и режимы. Без текстов, путей и секретов.", "Numeric options, switches and modes. Excludes free text, paths and secrets.")}</p>
      <div className="flex flex-wrap gap-2">
        <select value={selected} onChange={e => select(e.target.value)}>
          <option value="">{t("Выбрать", "Choose")}</option>
          {list.map(p => <option key={p.name} value={p.name}>{p.pinned && "★ "}{p.name}</option>)}
        </select>
        <button disabled={!preset} onClick={() => preset && load(preset.data)}>{t("Применить", "Apply")}</button>
        <button onClick={() => load(defaults)}>{t("Сбросить", "Reset")}</button>
        <button disabled={!preset} onClick={() => save({ presets: presets.map(p => own(p) ? { ...p, pinned: p === preset && !p.pinned } : p) })}>
          {preset?.pinned ? t("Снять по умолчанию", "Unpin") : t("По умолчанию", "Set default")}
        </button>
        <button disabled={!preset} onClick={() => preset && report("json", [], { version: 1, module, data: pickOptions(defaults, preset.data) })}>{t("Экспорт", "Export")}</button>
        <button disabled={!preset} onClick={() => { if (save({ presets: presets.filter(p => p !== preset) })) select(""); }}>{t("Удалить", "Delete")}</button>
      </div>
      <div className="flex flex-wrap gap-2 items-center">
        <input placeholder={t("Новое имя", "New name")} maxLength={70} value={name} onChange={e => setName(e.target.value)} />
        <button disabled={!name.trim()} onClick={() => add(value)}>{t("Сохранить текущие", "Save current")}</button>
        <button disabled={!preset || !name.trim()} onClick={() => preset && add(preset.data, true)}>{t("Переименовать", "Rename")}</button>
        <button disabled={!preset || !name.trim()} onClick={() => preset && add(preset.data)}>{t("Копия", "Duplicate")}</button>
        <label className="cursor-pointer">{t("Импорт JSON", "Import JSON")}
          <input type="file" className="hidden" accept=".json" disabled={!name.trim()} onChange={e => {
            const file = e.target.files?.[0];
            if (file) void importPreset(file);
            e.target.value = "";
          }} />
        </label>
      </div>
    </fieldset>
  </details>;
}
