import { useState } from "react";
import { useTaskStop } from "@/lib/useTaskStop";
import { createRoot } from "react-dom/client";
import { flushSync } from "react-dom";
import { I18nProvider } from "@/i18n";
import { Dashboard } from "@/components/Dashboard";

const modules = import.meta.glob(["../src/components/*Page.tsx", "../src/components/ProxySettings.tsx"], { eager: true });
const container = document.getElementById("app")!;
const report = document.getElementById("result")!;
const root = createRoot(container);
const tick = (ms = 20) => new Promise(resolve => setTimeout(resolve, ms));
const errors: string[] = [];
let current = "loading";
window.addEventListener("error", event => errors.push(current + " " + event.message));
window.addEventListener("unhandledrejection", () => errors.push(current + " rejected promise"));

function check(ok: unknown, message: string) {
  if (!ok) throw new Error(current + " " + message);
}

function show(Page) {
  flushSync(() => root.render(<I18nProvider><Page /></I18nProvider>));
}
function close() {
  flushSync(() => root.render(null));
}

const button = (label: string) => [...container.querySelectorAll("button")].find(b => b.textContent.trim() === label);

async function waitFor(test, label) {
  for (let n = 0; n < 100; n++) {
    if (test()) return;
    await tick();
  }
  throw new Error(current + " timeout " + label);
}

async function checkProxyScope(Page) {
  current = "proxy result scope";
  const { en } = await import("@/i18n/en");
  const rows = ["selected", "unrelated"].map(id => ({
    id, host: "localhost", port: 8080, proxy_type: "Https", status: "Invalid", last_check: null,
  }));
  let removed = [];
  let started = [];
  let status = "Running";
  window.__TAURI_INTERNALS__ = { invoke: async (name, args) => {
    switch (name) {
      case "get_settings": return {};
      case "get_proxies": return rows;
      case "preflight": return { issues: [], busy: 0, missing: 0, lines: 0, duplicates: 0 };
      case "set_locale": return;
      case "enqueue_validate_proxies": started = args.ids; return "test";
      case "get_task_queue": return [{ id: "other", status: "Running" }, { id: "test", status }];
      case "remove_proxies": removed = args.ids; return removed.length;
      default: throw new Error("unexpected command " + name);
    }
  }};
  show(Page);
  await waitFor(() => container.querySelector("tbody input"), "initial rows");
  container.querySelector("tbody input").click();
  await waitFor(() => button(en.proxy.validateSelected), "select");
  button(en.proxy.validateSelected).click();
  await waitFor(() => document.querySelector("dialog[open]"), "preflight");
  check(started.length === 0, "started before review");
  document.querySelector('[data-action="cancel"]').click();
  await waitFor(() => button(en.proxy.validateSelected), "cancel");
  check(!started.length, "cancel started a job");
  button(en.proxy.validateSelected).click();
  await waitFor(() => document.querySelector('dialog[open] [data-action="ok"]'), "confirm");
  document.querySelector('dialog[open] [data-action="ok"]').click();
  await waitFor(() => started.length, "IPC start");
  await waitFor(() => button(en.proxy.checking), "running label");
  check(started.join() === "selected", "wrong task scope");
  status = "Done";
  await waitFor(() => button(en.proxy.deleteInvalid), "completed while another task is running");
  button(en.proxy.deleteInvalid).click();
  await waitFor(() => removed.length, "remove");
  check(removed.join() === "selected", "unrelated row removed");
  close();
  delete window.__TAURI_INTERNALS__;
}

function StopProbe() {
  const [running, setRunning] = useState(true);
  const { handleStop, setTaskId } = useTaskStop(running, setRunning);
  return <><button onClick={handleStop}>stop</button><button onClick={() => setTaskId("sample")}>id</button>
    <output>{running ? "busy" : "closed"}</output></>;
}

async function checkStop() {
  current = "stop before admission";
  let attempts = 0;
  let status = "Stopping";
  window.__TAURI_INTERNALS__ = { invoke: async (name, args) => {
    if (name === "set_locale") return;
    if (name === "stop_task" && args.taskId === "sample") {
      attempts++;
      if (attempts === 1) throw new Error("offline");
      return true;
    }
    if (name === "get_task_queue") return [{ id: "sample", status }];
    throw new Error("unexpected command " + name);
  }};
  show(StopProbe);
  button("stop").click();
  await tick();
  check(!attempts && container.textContent.includes("busy"), "premature stop");
  button("id").click();
  await waitFor(() => attempts === 1, "deferred stop");
  await tick();
  check(container.textContent.includes("busy"), "IPC failure reported as stopped");
  button("stop").click();
  await waitFor(() => attempts === 2, "retry");
  check(container.textContent.includes("busy"), "stopping is still active");
  status = "Stopped";
  await waitFor(() => container.textContent.includes("closed"), "stop confirmation");
  close();
  delete window.__TAURI_INTERNALS__;
}

async function settingsRetry(Page) {
  current = "settings failure and retry";
  let attempts = 0;
  window.__TAURI_INTERNALS__ = { invoke: async (name, args) => {
    if (name === "set_locale") return;
    if (name === "get_version") return "test";
    if (name === "get_settings") return { allow_no_proxy: true, llm_api_url: "", llm_token: "", llm_model: "", llm_api_type: "openai" };
    if (name === "patch_settings") {
      check(JSON.stringify(args.patch) === '{"allow_no_proxy":false}', "unexpected patch");
      if (++attempts === 1) throw new Error("private-input");
      return;
    }
    throw new Error("unexpected command " + name);
  }};
  show(Page);
  await waitFor(() => container.querySelector("input[type=checkbox]"), "load");
  container.querySelector("input[type=checkbox]").click();
  await waitFor(() => button("Retry save"), "write error");
  check(!container.textContent.includes("private-input"), "error disclosed data");
  button("Retry save").click();
  await waitFor(() => attempts === 2 && !button("Retry save"), "retry");
  close();
  delete window.__TAURI_INTERNALS__;
}

async function navigateWorkspace() {
  current = "dashboard navigation";
  show(Dashboard);
  button("Task center").click();
  await waitFor(() => container.querySelector("dialog[open]") && button("All time"), "task center");
  for (const label of ["Statistics", "Channels", "Backups", "Telegram", "Tasks"]) {
    const tab = [...container.querySelectorAll("dialog button[aria-pressed]")].find(b => b.textContent === label);
    tab.click();
    await waitFor(() => tab.getAttribute("aria-pressed") === "true", label);
  }
  container.querySelector("dialog[open]").close();
  for (const group of container.querySelectorAll("nav button[aria-expanded=false]")) group.click();
  await waitFor(() => container.querySelectorAll("[data-nav]").length === 27, "expanded navigation");
  const routes = [...container.querySelectorAll("[data-nav]")].map(b => b.dataset.nav).filter(k => k !== "dashboard");
  for (const route of routes) {
    current = "navigation " + route;
    container.querySelector('[data-nav="' + route + '"]').click();
    await waitFor(() => container.querySelector('[data-screen="' + route + '"]:not([hidden])')?.textContent?.trim(), "open");
  }
  for (const route of routes) {
    const selector = '[data-screen="' + route + '"]';
    const original = container.querySelector(selector);
    container.querySelector('[data-nav="' + route + '"]').click();
    await waitFor(() => container.querySelector(selector + ":not([hidden])"), "reopen");
    check(container.querySelector(selector) === original, "remounted " + route);
  }
  close();
}

async function run() {
  const pages = { Dashboard };
  for (const name of __PAGES__) pages[name] = modules["../src/components/" + name + ".tsx"][name];
  for (const [name, Page] of Object.entries(pages)) {
    current = name;
    report.textContent = "opening " + name;
    for (let pass = 0; pass < 2; pass++) {
      show(Page);
      await tick();
      check(container.textContent?.trim(), "empty screen");
      close();
    }
  }
  await navigateWorkspace();
  await checkProxyScope(pages.ProxySettings);
  await checkStop();
  await settingsRetry(pages.SettingsPage);
  check(!errors.length, errors.join(", "));
  report.textContent = "PASS " + Object.keys(pages).length + " screens opened twice with empty data, 26 tabs revisited, proxy scope, stop confirmation, settings retry";
}
run().catch(error => { report.textContent = "FAIL " + String(error); });
