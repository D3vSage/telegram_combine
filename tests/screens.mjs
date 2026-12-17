// Run from the repository root. No Tauri process, network or real user profile.
import { build } from "vite";
import { execFileSync } from "node:child_process";
import { mkdtempSync, writeFileSync, readFileSync, rmSync, existsSync } from "node:fs";
import { tmpdir } from "node:os";
import { join, resolve } from "node:path";
import { pathToFileURL } from "node:url";
import assert from "node:assert/strict";

const browser = [
  process.env.CHROME_BIN,
  join(process.env.ProgramFiles || "", "Google/Chrome/Application/chrome.exe"),
  join(process.env["ProgramFiles(x86)"] || "", "Microsoft/Edge/Application/msedge.exe"),
  "/usr/bin/google-chrome", "/usr/bin/chromium",
].find(path => path && existsSync(path));
assert.ok(browser, "Set CHROME_BIN to a Chrome or Edge executable");
const dir = mkdtempSync(join(tmpdir(), "combine-ui-"));
const dashboard = readFileSync("src/components/Dashboard.tsx", "utf8");
const pages = Array.from(dashboard.matchAll(/import\("@\/components\/(\w+)"\)/g), match => match[1]);
assert.equal(new Set(pages).size, 27);
try {
  await build({
    configFile: false, logLevel: "error",
    esbuild: { jsx: "automatic" },
    resolve: { alias: { "@": resolve("src") } },
    define: { __PAGES__: JSON.stringify(pages), "process.env.NODE_ENV": JSON.stringify("production") },
    build: {
      outDir: dir, emptyOutDir: false,
      lib: { entry: resolve("tests/screens.tsx"), formats: ["iife"], name: "Screens", fileName: () => "screens.js" },
      rollupOptions: { output: { inlineDynamicImports: true } }
    },
  });
  const html = join(dir, "index.html");
  writeFileSync(html, `<!doctype html><meta charset="utf-8">
    <meta http-equiv="Content-Security-Policy" content="default-src 'none'; script-src 'nonce-isolated' 'self' file:; style-src 'unsafe-inline'; img-src data:">
    <div id="app"></div><pre id="result">pending</pre><script nonce="isolated">
      window.addEventListener("error", event => {
        document.querySelector("#result").textContent = "FAIL " + (event.message || "bundle load") + " " + event.lineno;
      }, true);
    </script><script src="screens.js"></script>`);
  const dom = execFileSync(browser, [
    "--headless", "--no-first-run", "--disable-background-networking", "--disable-extensions",
    "--user-data-dir=" + join(dir, "browser"), "--virtual-time-budget=30000", "--dump-dom", pathToFileURL(html).href,
  ], { encoding: "utf8", timeout: 90000, maxBuffer: 8 * 1024 * 1024 });
  const report = dom.match(/<pre id="result">([^<]*)<\/pre>/)?.[1];
  console.log(report);
  assert.match(report ?? "", /^PASS 28 /);
} finally {
  rmSync(dir, { recursive: true, force: true, maxRetries: 5, retryDelay: 200 });
}
