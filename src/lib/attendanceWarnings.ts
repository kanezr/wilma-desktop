import type { WilmaAttendanceMark } from "./tauri";

export function countAbsencesByCourse(
  marks: readonly WilmaAttendanceMark[],
  absenceTypeIds: readonly number[],
  noCourseLabel: string,
): Map<string, number> {
  const selectedTypes = new Set(absenceTypeIds);
  const counts = new Map<string, number>();

  for (const mark of marks) {
    if (!selectedTypes.has(mark.mark_type.id)) continue;
    const course = mark.course?.trim() || noCourseLabel;
    counts.set(course, (counts.get(course) ?? 0) + 1);
  }

  return counts;
}
