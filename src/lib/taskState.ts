// Wire names are fixed by queue/task.rs. Unknown states are never treated as success.
export type TaskInfo = { id: string; kind: string; description: string; status: string };

export function isActive(task: Pick<TaskInfo, "status">) {
  return ["Queued", "Running", "Stopping"].includes(task.status);
}

export function recentTasks(tasks: TaskInfo[]) {
  return [...tasks.filter(isActive), ...tasks.filter(task => !isActive(task)).slice(-4).reverse()];
}

export function findTask(tasks: TaskInfo[], id: string) {
  // History can include multiple completed runs with the same id.
  for (let i = tasks.length - 1; i >= 0; i--) {
    if (tasks[i].id === id) return tasks[i];
  }
}

export function statusColor(s: string) {
  switch (s) {
    case "Done": return "oklch(0.65 0.1 150)";
    case "Running": return "oklch(0.65 0.1 280)";
    case "Queued": return "oklch(0.6 0.1 60)";
    case "Failed": return "oklch(0.55 0.1 25)";
    default: return "oklch(0.6 0.05 300)";
  }
}

export function statusLabel(s: string, ru: boolean, t: (key: string) => string) {
  switch (s) {
    case "Done": return t("dashboard.statusDone");
    case "Running": return t("dashboard.statusRunning");
    case "Queued": return t("dashboard.statusQueued");
    case "Failed": return t("dashboard.statusFailed");
    case "Stopping": return ru ? "Останавливается" : "Stopping";
    case "Stopped": return ru ? "Остановлено" : "Stopped";
    case "Finished": return ru ? "Завершено · см. журнал" : "Finished · see log";
    case "Partial": return ru ? "Частично" : "Partial";
    default: return s;
  }
}
