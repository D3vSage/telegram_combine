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
  check(!errors.length, errors.join(", "));
  report.textContent = "PASS " + Object.keys(pages).length + " screens opened twice with empty data";
}
run().catch(error => { report.textContent = "FAIL " + String(error); });
