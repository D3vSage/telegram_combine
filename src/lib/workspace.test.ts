import test from "node:test";
import assert from "node:assert/strict";
import { csv, matches, parseWorkspace, pickOptions, retryIds, initial } from "./workspace.ts";

test("retry keeps failures and interrupted checks without replaying successes", () => {
  const checks = { ids: ["a","b","c"], completed: ["a","b"], failures: { b: "timeout" },
    restrictions: true, aging: false, threads: 2, two_fa: false };
  assert.deepEqual(retryIds(checks), ["b","c"]);
  assert.deepEqual(retryIds({ ...checks, completed: checks.ids, failures: {} }), []);
});
test("presets only transfer known safe options, never file paths, secrets or invented fields", () => {
  const template = { threads: 1, mode: "all", check: false, password: "", outputPath: "", apiKey: 123, deleteAll: false };
  const raw = { ...template, password: "secret", outputPath: "/private", mode: "groups", threads: 5, check: true, unknown: true };
  assert.deepEqual(pickOptions(template, raw), { threads: 5, mode: "groups", check: true });
  assert.deepEqual(pickOptions(template, { mode: "arbitrary", threads: -1, check: "yes" }), {});
});
test("folders are hierarchical and tags are exact, with no cross-project matches", () => {
  const row = { project: "A", folder: "news/east", tags: "news, red", note: "", color: "", history: [] };
  const filter = { project: "A", folder: "news", tag: "RED" };
  assert.ok(matches(row, filter));
  assert.ok(!matches(row, { ...filter, folder: "new" }));
  assert.ok(!matches(row, { ...filter, project: "B" }));
  assert.ok(!matches(undefined, filter));
  assert.ok(matches(undefined, initial.filter));
});
test("do not accept a missing workspace section", () => {
  assert.deepEqual(parseWorkspace(JSON.stringify(initial)), initial);
  assert.throws(() => parseWorkspace("{}"));
});
test("CSV escapes formulas, quotes and line breaks", () => {
  assert.equal(csv([[" =1", 'a"b', "c\nd"]]), "\ufeff\"' =1\",\"a\"\"b\",\"c\nd\"");
});
