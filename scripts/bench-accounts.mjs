// Run with Node 22+ and --experimental-strip-types. No real profile access.
import { mkdtempSync, writeFileSync, readFileSync, rmSync } from "node:fs";
import { execFileSync } from "node:child_process";
import { join } from "node:path";
import { tmpdir } from "node:os";
import { indexAccounts, searchTerm } from "../src/lib/accountSearch.ts";
import assert from "node:assert/strict";

const [file, folder, count, mode] = process.argv.slice(1);
if (folder) {
  const start = performance.now();
  const rows = Array.from({ length: Number(count) }, (_, i) =>
    JSON.parse(readFileSync(join(folder, i + ".json"), "utf8")));
  const ready = performance.now();
  // Build once on first query, as in AccountsPage. Include that cost in the average.
  const indexed = mode === "indexed" ? indexAccounts(rows) : [];
  let hits = 0;
  for (let n = 0; n < 100; n++) {
    const term = ["User", "+791", "99", "тест", "absent"][n % 5];
    const query = searchTerm(term);
    hits += mode === "indexed" ? indexed.filter(value => value.includes(query)).length :
      rows.filter(row => {
        const q = searchTerm(term);
        const phone = row.phone.toLowerCase().includes(q);
        const name = row.name.toLowerCase().includes(q);
        const tag = row.username.toLowerCase().includes(q);
        return phone || name || tag;
      }).length;
  }
  console.log(JSON.stringify({ ready: ready-start, filter: (performance.now()-ready)/100,
    peak: process.resourceUsage().maxRSS/1024, reads: rows.length, hits }));
} else {
  const dir = mkdtempSync(join(tmpdir(), "combine-bench-"));
  try {
    for (const n of [100, 1000, 5000]) {
      for (let i=0; i<n; i++) writeFileSync(join(dir, i + ".json"), JSON.stringify({
        id: String(i), phone: "791" + i, name: "Тест " + i, username: "User" + i
      }));
      let expected;
      for (const version of ["baseline", "indexed"]) {
        const runs = Array.from({length:5}, () => JSON.parse(execFileSync(process.execPath,
          ["--experimental-strip-types", file, dir, String(n), version], {encoding:"utf8"})));
        expected ??= runs[0].hits;
        for (const run of runs) assert.equal(run.hits, expected);
        const median = key => runs.map(x=>x[key]).sort((a,b)=>a-b)[2].toFixed(3);
        console.log(n, version, median("ready"), median("filter"), median("peak"), median("reads"));
      }
    }
  } finally { rmSync(dir, {recursive:true, force:true}); }
}
