const seenStoragePrefix = "wilma-desktop-attendance-seen-v1:";
const warningSettingsStoragePrefix = "wilma-desktop-attendance-warnings-v1:";

export interface AttendanceWarningSettings {
  absenceTypeIds: number[];
  courseLimits: Record<string, number>;
  warningBuffer: number;
}

export const defaultAttendanceWarningSettings: AttendanceWarningSettings = {
  absenceTypeIds: [],
  courseLimits: {},
  warningBuffer: 1,
};

export function attendanceSeenStorageKey(accountId: string): string {
  return `${seenStoragePrefix}${accountId}`;
}

export function attendanceWarningSettingsStorageKey(accountId: string): string {
  return `${warningSettingsStoragePrefix}${accountId}`;
}

function isRecord(value: unknown): value is Record<string, unknown> {
  return typeof value === "object" && value !== null && !Array.isArray(value);
}

export function loadAttendanceWarningSettings(
  storage: Pick<Storage, "getItem">,
  accountId: string,
): AttendanceWarningSettings {
  const saved = storage.getItem(attendanceWarningSettingsStorageKey(accountId));
  if (saved === null) return { ...defaultAttendanceWarningSettings };

  const parsed: unknown = JSON.parse(saved);
  if (
    !isRecord(parsed) ||
    !Array.isArray(parsed.absenceTypeIds) ||
    !isRecord(parsed.courseLimits) ||
    typeof parsed.warningBuffer !== "number" ||
    !Number.isSafeInteger(parsed.warningBuffer) ||
    parsed.warningBuffer < 0
  ) {
    throw new Error("Saved attendance warning settings have an invalid format.");
  }

  const absenceTypeIds: number[] = [];
  for (const id of parsed.absenceTypeIds) {
    if (typeof id !== "number" || !Number.isSafeInteger(id) || id < 0) {
      throw new Error("Saved attendance warning settings have an invalid format.");
    }
    absenceTypeIds.push(id);
  }

  const courseLimitEntries: [string, number][] = [];
  for (const [course, limit] of Object.entries(parsed.courseLimits)) {
    if (
      !course.trim() ||
      typeof limit !== "number" ||
      !Number.isSafeInteger(limit) ||
      limit <= 0
    ) {
      throw new Error("Saved attendance warning settings have an invalid format.");
    }
    courseLimitEntries.push([course, limit]);
  }

  return {
    absenceTypeIds: [...new Set(absenceTypeIds)],
    courseLimits: Object.fromEntries(courseLimitEntries),
    warningBuffer: parsed.warningBuffer,
  };
}

export function saveAttendanceWarningSettings(
  storage: Pick<Storage, "setItem">,
  accountId: string,
  settings: AttendanceWarningSettings,
): void {
  storage.setItem(
    attendanceWarningSettingsStorageKey(accountId),
    JSON.stringify(settings),
  );
}

export function clearRemovedAttendanceStorage(
  storage: Pick<Storage, "length" | "key" | "removeItem">,
  accountIds: readonly string[],
): void {
  const retainedAccountIds = new Set(accountIds);
  const prefixes = [seenStoragePrefix, warningSettingsStoragePrefix];

  for (let index = storage.length - 1; index >= 0; index -= 1) {
    const key = storage.key(index);
    const prefix = prefixes.find((candidate) => key?.startsWith(candidate));
    if (!key || !prefix) continue;

    const accountId = key.slice(prefix.length);
    if (!retainedAccountIds.has(accountId)) {
      storage.removeItem(key);
    }
  }
}
