import assert from "node:assert/strict";
import test from "node:test";
import { clearRemovedAttendanceStorage } from "../src/lib/attendanceStorage.ts";

class MemoryStorage {
  #values = new Map();

  get length() {
    return this.#values.size;
  }

  key(index) {
    return [...this.#values.keys()][index] ?? null;
  }

  removeItem(key) {
    this.#values.delete(key);
  }

  setItem(key, value) {
    this.#values.set(key, value);
  }

  getItem(key) {
    return this.#values.get(key) ?? null;
  }
}

test("clears attendance tracking only for accounts no longer present", () => {
  const storage = new MemoryStorage();
  storage.setItem("wilma-desktop-attendance-seen-v1:kept", "[]");
  storage.setItem("wilma-desktop-attendance-seen-v1:removed", "[]");
  storage.setItem("unrelated-key", "keep");

  clearRemovedAttendanceStorage(storage, ["kept"]);

  assert.equal(storage.getItem("wilma-desktop-attendance-seen-v1:kept"), "[]");
  assert.equal(storage.getItem("wilma-desktop-attendance-seen-v1:removed"), null);
  assert.equal(storage.getItem("unrelated-key"), "keep");
});

test("clears all attendance tracking when no accounts remain", () => {
  const storage = new MemoryStorage();
  storage.setItem("wilma-desktop-attendance-seen-v1:removed", "[]");

  clearRemovedAttendanceStorage(storage, []);

  assert.equal(storage.length, 0);
});
