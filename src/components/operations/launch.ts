import { invoke } from "@tauri-apps/api/core";
import { workspace } from "./store";

type Review = { missing: number; busy: number; duplicates: number; lines: number; issues: string[] };

// A native HTML modal keeps the confirmation inside the WebView, even when
// JavaScript prompt/confirm have been disabled by the host.
export function confirmRun(message: string, ru: boolean, blocked: boolean, network = false) {
  return new Promise<boolean>(resolve => {
    const dialog = document.createElement("dialog");
    dialog.className = "ops rounded-xl border border-border p-6 bg-card text-foreground max-w-md backdrop:bg-black/50";
    const text = document.createElement("p");
    text.className = "whitespace-pre-line mb-4";
    text.textContent = message;
    dialog.append(text);
    function button(label: string, value: string) {
      const btn = document.createElement("button");
      btn.textContent = label;
      btn.className = "mr-2";
      btn.dataset.action = value;
      btn.onclick = () => {
        dialog.close();
        dialog.remove();
        resolve(value === "ok");
      };
      dialog.append(btn);
    }
    if (network) {
      const probe = document.createElement("button");
      probe.className = "mr-2";
      probe.textContent = ru ? "Проверить Telegram" : "Check Telegram";
      probe.onclick = async () => {
        probe.disabled = true;
        probe.textContent = "…";
        const ok = await invoke<boolean>("check_telegram_connectivity").catch(() => false);
        probe.textContent = ok ? "Telegram ✓" : (ru ? "Нет прямого соединения" : "Direct connection failed");
        probe.disabled = false;
      };
      dialog.append(probe);
    }
    button(ru ? "Отмена" : "Cancel", "cancel");
    if (!blocked) button(ru ? "Подтвердить" : "Confirm", "ok");
    document.body.append(dialog);
    dialog.oncancel = () => {
      dialog.remove();
      resolve(false);
    };
    dialog.showModal();
  });
}

export async function launch<T = string>(command: string, args: Record<string, unknown>, project = workspace().filter.project) {
  const ru = localStorage.getItem("app_locale") === "ru";
  const proxy = command === "enqueue_validate_proxies";
  const ids = (args.ids ?? (args.accountId ? [args.accountId] : [])) as string[];
  const config = (args.config ?? {}) as Record<string, unknown>;
  const input = config.input_path as string | undefined;
  const output = (config.output_path || args.outputDir) as string | undefined;
  const links = config.public_links as string[] | undefined;
  const review = await invoke<Review>("preflight", {
    ids: proxy ? [] : ids, input: links?.length ? null : input || null, output: output || null,
    command, paths: args.folders ?? args.paths ?? [],
  });
  const errors = [...review.issues];
  if (config.delay_min != null && Number(config.delay_min) > Number(config.delay_max)) errors.push("delay");
  if (ids.length !== new Set(ids).size) errors.push("duplicates");
  if (review.missing) errors.push("missing");
  if (review.busy) errors.push("busy");
  const labels: Record<string, string> = ru ? {
    delay: "Минимальная задержка больше максимальной", input: "Не удалось прочитать входные данные",
    empty: "Пустой файл", same: "Пути входа и результата совпадают", output: "Каталог результата недоступен",
    duplicates: "Повторяются ID", busy: "Уже занято аккаунтов — " + review.busy,
    missing: "Недоступно аккаунтов — " + review.missing,
  } : {
    delay: "Invalid delay range", input: "Cannot read input", empty: "Empty file",
    same: "Input matches output", output: "Output folder unavailable", duplicates: "Duplicate IDs",
    busy: "Busy accounts — " + review.busy, missing: "Missing accounts — " + review.missing,
  };
  const lines = [
    ru ? "Проверка запуска" : "Start review", command + (project ? " · " + project : ""),
    ids.length ? (proxy ? (ru ? "Прокси" : "Proxies") : (ru ? "Аккаунты" : "Accounts")) + " · " + ids.length : "",
    review.lines || links?.length ? (ru ? "Строки / повторы" : "Rows / duplicates") + " · " +
      (links?.length || review.lines) + " / " + review.duplicates : "",
    output, ...errors.map(code => labels[code] ?? code),
  ];
  if (!await confirmRun(lines.filter(Boolean).join("\n"), ru, errors.length > 0, !proxy && command !== "converter_start")) throw "Task cancelled";
  return invoke<T>(command, { ...args, project });
}
