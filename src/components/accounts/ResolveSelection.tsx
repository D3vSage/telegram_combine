import { useEffect, useMemo, useRef, useState } from "react";
import { useI18n, useT } from "@/i18n";
import { retainSelection, hasSelectionConflict } from "@/lib/accountSearch";

export type ConflictReview = { ids: string[]; groups: string[][] };

type Props = {
  review: ConflictReview;
  accounts: { id: string; name: string; status: string; role: string }[];
  onCancel: () => void;
  onApply: (next: Set<string>) => void;
};

// This draft is separate from the table selection used for moving files to the bin.
export function ResolveSelection({ review, accounts, onCancel, onApply }: Props) {
  const ru = useI18n().locale === "ru";
  const t = useT();
  const dialog = useRef<HTMLDialogElement>(null);
  const [draft, setDraft] = useState(() => new Set(review.ids));
  const rows = useMemo(() => new Map(accounts.map(a => [a.id, a])), [accounts]);
  const next = useMemo(() => retainSelection(draft, accounts), [draft, accounts]);
  const unresolved = hasSelectionConflict(review.groups, next);

  useEffect(() => {
    const element = dialog.current!;
    element.showModal();
    return () => element.close();
  }, []);

  return (
    <dialog ref={dialog} onCancel={onCancel} aria-labelledby="resolve-title"
      className="m-auto w-[34rem] rounded-xl border border-border bg-card p-5 text-foreground backdrop:bg-black/50">
      <h3 id="resolve-title" className="font-semibold">{ru ? "Совпадения в выборе" : "Selection conflicts"}</h3>
      <p className="my-3 text-sm text-muted-foreground">
        {ru ? "Оставьте не более одной записи в каждой группе. После применения проверьте выбор и запустите действие ещё раз. Все файлы сохранятся."
          : "Keep at most one entry per group. Review the selection and run the action again. All files will be kept."}
      </p>
      <div className="max-h-[45vh] overflow-auto">
        {review.groups.map((group, i) => <fieldset key={i} className="border-t py-2 text-sm">
          <legend className="pr-2">#{i + 1}</legend>
          {group.map(id => {
            const row = rows.get(id);
            if (!row) return null;
            return <label key={id} className="flex items-center gap-2 py-1">
              <input type="checkbox" checked={next.has(id)} onChange={() => setDraft(prev => {
                const copy = new Set(prev);
                if (copy.has(id)) copy.delete(id);
                else copy.add(id);
                return copy;
              })} />
              <span className="break-all">{[row.name, row.role, row.status, id].filter(Boolean).join(" · ")}</span>
            </label>;
          })}
        </fieldset>)}
      </div>
      <div className="mt-4 flex justify-end gap-3 text-sm">
        <button onClick={onCancel}>{t("common.cancel")}</button>
        <button className="rounded border px-3 py-2 text-primary disabled:opacity-40"
          disabled={unresolved || !next.size} onClick={() => onApply(next)}>
          {ru ? "Применить выбор" : "Apply selection"} · {next.size}
        </button>
      </div>
    </dialog>
  );
}
