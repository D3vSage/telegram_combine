import test from "node:test";
import assert from "node:assert/strict";
import { indexAccounts, searchTerm, retainSelection, hasSelectionConflict } from "./accountSearch.ts";

test("search respects field boundaries, phone prefix and Cyrillic case", () => {
  const [index] = indexAccounts([{ name: "Пётр", username: "User", phone: "123" }]);
  assert.ok(index.includes(searchTerm("+123")));
  assert.ok(index.includes(searchTerm("ПЁТР")));
  assert.ok(!index.includes(searchTerm("рuser")));
});
test("refresh preserves selection across sorting and removes vanished IDs", () => {
  const selected = new Set(["a", "b"]);
  assert.equal(retainSelection(selected, [{ id: "b" }, { id: "a" }]), selected);
  assert.deepEqual([...retainSelection(selected, [{ id: "a" }, { id: "c" }])], ["a"]);
});

test("overlapping user and session matches stay blocked until both are resolved", () => {
  const groups = [["a", "b"], ["b", "c"]];
  assert.equal(hasSelectionConflict(groups, new Set(["b", "c"])), true);
  assert.equal(hasSelectionConflict(groups, new Set(["a", "b"])), true);
  assert.equal(hasSelectionConflict(groups, new Set(["a", "c", "d"])), false);
  assert.equal(hasSelectionConflict(groups, new Set(["b"])), false);
});
