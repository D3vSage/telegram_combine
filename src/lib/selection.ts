import { invoke } from "@tauri-apps/api/core";
import { toast } from "sonner";

// Re-check at confirmation time. A local session may have changed since the table loaded.
export async function selectionConflicts(ids: string[], ru: boolean) {
  if (ids.length < 2) return [];
  try {
    const groups = await invoke<string[][]>("selection_conflicts", { ids });
    if (groups.length) {
      toast.warning(ru ? "Выберите по одной записи на аккаунт" : "Choose one entry per account", {
        description: ru ? "Совпадает сессия или Telegram ID. Файлы не изменены." : "Matching session or Telegram ID. Files were kept."
      });
    }
    return groups;
  } catch {
    toast.error(ru ? "Не удалось проверить совпадения. Повторите выбор." : "Duplicate check failed. Try again.");
    return null;
  }
}
