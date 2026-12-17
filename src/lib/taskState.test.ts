import "./workspace.test.ts";
import { subscriptions } from "./subscriptions.ts";
import test from "node:test";
import assert from "node:assert/strict";
import { findTask, isActive, recentTasks, statusLabel } from "./taskState.ts";
import { storageMessage } from "./storageErrors.ts";

const row = (id: string, status = "Done") => ({ id, status, kind: "local", description: "" });

test("active tasks stay visible alongside the last four results", () => {
  const tasks = [row("1"), row("2"), row("3"), row("4"), row("5"), row("6", "Stopping"), row("7", "Queued")];
  assert.deepEqual(recentTasks(tasks).map(t => t.id), ["6", "7", "5", "4", "3", "2"]);
  assert.ok(isActive(row("8", "Running")));
  assert.ok(!isActive(row("9", "Partial")));
});

test("task identity survives unrelated work and id reuse", () => {
  const tasks = [row("x", "Failed"), row("x", "Partial"), row("y", "Running")];
  assert.equal(findTask(tasks, "x")?.status, "Partial");
  assert.equal(findTask(tasks, "missing"), undefined);
  assert.equal(statusLabel("Partial", true, key => key), "Частично");
  assert.equal(statusLabel("Stopping", false, key => key), "Stopping");
});

test("storage diagnostics are bilingual and hide untrusted error data", () => {
  for (const kind of ["roles", "proxies", "settings", "history", "write", "cleanup", "invalid_proxy_file", "private-input"]) {
    assert.notEqual(storageMessage(kind, true), storageMessage(kind, false));
    assert.ok(!storageMessage(kind, true).includes("private-input"));
    assert.ok(!storageMessage(kind, false).includes("private-input"));
  }
});

test("a failed subscription disposes earlier listeners and late completions once", async () => {
  const events = subscriptions();
  const calls: string[] = [];
  await events.add(Promise.resolve(() => { throw new Error("already closed"); }));
  await events.add(Promise.resolve(() => { calls.push("first"); }));
  await assert.rejects(events.add(Promise.reject(new Error("offline"))));
  await events.add(Promise.resolve(() => { calls.push("late"); }));
  events.close();
  assert.deepEqual(calls, ["first", "late"]);
});
