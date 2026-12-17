import { useEffect, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import { toast } from "sonner";
import { useI18n, useT } from "@/i18n";
import { findTask, isActive, statusLabel, type TaskInfo } from "./taskState";

// A start command can wait in the queue before it returns an id. Never report a
// successful stop just because the user clicked the button or IPC returned.
export function useTaskStop(running: boolean, setRunning: (value: boolean) => void) {
  const [taskId, setTaskId] = useState<string | null>(null);
  const [requested, setRequested] = useState(false);
  const ru = useI18n().locale === "ru";
  const t = useT();

  useEffect(() => {
    if (!running) {
      setTaskId(null);
      setRequested(false);
      return;
    }
    if (!requested || !taskId) return;
    let disposed = false;
    let timer: ReturnType<typeof setTimeout>;
    const id = taskId;
    const failure = () => {
      if (disposed) return;
      setRequested(false);
      toast.error(ru ? "Остановка не подтверждена. Проверьте очередь." : "Stop not confirmed. Check the queue.");
    };
    const poll = async () => {
      if (disposed) return;
      try {
        const task = findTask(await invoke<TaskInfo[]>("get_task_queue"), id);
        if (disposed) return;
        if (!task) return failure();
        if (isActive(task)) {
          timer = setTimeout(poll, 1000);
        } else {
          setRunning(false);
          toast.info(statusLabel(task.status, ru, t));
        }
      } catch {
        failure();
      }
    };
    void invoke<boolean>("stop_task", { taskId: id }).then(accepted => {
      if (disposed) return;
      if (accepted) toast.info(statusLabel("Stopping", ru, t));
      return poll();
    }).catch(failure);
    return () => {
      disposed = true;
      clearTimeout(timer);
    };
  }, [running, requested, taskId, setRunning, ru, t]);

  const handleStop = () => {
    if (!running) return;
    setRequested(true);
    if (!taskId) toast.info(ru
      ? "Пока нет ID, отмените задачу на главной. При получении ID экран также запросит остановку."
      : "Cancel the queued task on the dashboard. This screen will also request a stop when the ID arrives.");
  };
  return { setTaskId, handleStop };
}
