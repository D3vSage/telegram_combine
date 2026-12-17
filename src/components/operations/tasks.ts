import { invoke } from "@tauri-apps/api/core";
import { toast } from "sonner";
import { useState, useEffect } from "react";
import type { TaskInfo } from "@/lib/taskState";
import type { Checks } from "@/lib/workspace";

export type Task = TaskInfo & {
  run: {
    key: string; created: number; started: number; ended: number; paused: boolean;
    extra_delay: number; paused_at: number; paused_ms: number; priority: number; interrupted: boolean;
    processed: number; errors: number; total: number; checks: Checks | null;
    accounts: string[]; project: string;
  };
  reasons?: Record<string, number>;
};
export function useTasks(history: boolean, account?: string) {
  const [rows, setRows] = useState<Task[]>([]);
  useEffect(() => {
    if (!("__TAURI_INTERNALS__" in window)) return;
    let disposed = false;
    let timer: ReturnType<typeof setTimeout>;
    async function read() {
      try {
        const queue = await invoke<Task[]>("task_details", { account });
        const stats = history ? await invoke<Task[]>("statistics", { account }) : [];
        const seen = new Set(queue.map(t => t.run.key));
        const data = [...queue.reverse(), ...stats.filter(t => !seen.has(t.run.key))];
        if (!disposed) setRows(data);
      } catch (error) {
        if (!disposed) toast.error(String(error), { id: "task-read" });
      } finally {
        if (!disposed && !history) timer = setTimeout(read, 1500);
      }
    }
    void read();
    return () => { disposed = true; clearTimeout(timer); };
  }, [history, account]);
  return rows;
}
export function elapsed({ run }: Task) {
  if (!run.started || run.interrupted) return 0;
  return Math.max(0, ((run.ended || (run.paused ? run.paused_at : Date.now())) - run.started - run.paused_ms) / 1000);
}
export function date(time: number) {
  return time ? new Date(time).toLocaleString() : "—";
}
