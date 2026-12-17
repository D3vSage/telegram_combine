import { useSyncExternalStore } from "react";
import { toast } from "sonner";
import { invoke } from "@tauri-apps/api/core";
import { useI18n } from "@/i18n";
import { csv, initial, parseWorkspace, type Workspace } from "@/lib/workspace";

const key = "combine.workspace.v1";
let current = initial;
let damaged = false;
try {
  const raw = localStorage.getItem(key);
  if (raw) current = parseWorkspace(raw);
} catch { damaged = true; }

const subscriptions = new Set<() => void>();
function subscribe(listener: () => void) {
  subscriptions.add(listener);
  return () => { subscriptions.delete(listener); };
}
export function workspace() { return current; }
export function useWorkspace() { return useSyncExternalStore(subscribe, workspace); }
export function save(patch: Partial<Workspace>, restoring = false) {
  try {
    if (damaged && !restoring) throw Error("Workspace damaged / Повреждены данные проектов");
    const next = { ...current, ...patch };
    localStorage.setItem(key, JSON.stringify(next));
    current = next;
    damaged = false;
    subscriptions.forEach(listener => listener());
    return true;
  } catch (error) {
    toast.error(String(error));
    return false;
  }
}
export function useText() {
  const ru = useI18n().locale === "ru";
  return (a: string, b: string) => ru ? a : b;
}

export type Format = "txt" | "csv" | "json" | "xlsx";
export function report(ext: Format, rows: string[][], raw?: unknown) {
  const text = ext === "csv" ? csv(rows) : ext === "json" ? JSON.stringify(raw, null, 2) :
    ext === "txt" ? rows.slice(1).map(row => row[0]).join("\n") : "";
  return invoke<boolean>("export_report", { ext, text, rows: ext === "xlsx" ? rows : [] })
    .catch(error => toast.error(String(error)));
}
