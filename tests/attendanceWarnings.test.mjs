import assert from "node:assert/strict";
import test from "node:test";
import { countAbsencesByCourse } from "../src/lib/attendanceWarnings.ts";

function mark(course, typeId) {
  return {
    course,
    mark_type: { id: typeId },
  };
}

test("counts selected absence marks by course from the supplied attendance range", () => {
  const counts = countAbsencesByCourse(
    [
      mark("ma05", 146),
      mark("ma05", 146),
      mark("ma05", 135),
      mark("fy02", 146),
      mark(null, 146),
    ],
    [146],
    "No course",
  );

  assert.deepEqual([...counts], [
    ["ma05", 2],
    ["fy02", 1],
    ["No course", 1],
  ]);
});

test("trims course names and returns zero for courses without selected marks", () => {
  const counts = countAbsencesByCourse(
    [mark("  ma05  ", 146), mark("ma05", 135)],
    [146],
    "No course",
  );

  assert.equal(counts.get("ma05"), 1);
  assert.equal(counts.get("fy02") ?? 0, 0);
});
