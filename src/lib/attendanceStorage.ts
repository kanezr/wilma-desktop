const seenStoragePrefix = "wilma-desktop-attendance-seen-v1:";

export function attendanceSeenStorageKey(accountId: string): string {
  return `${seenStoragePrefix}${accountId}`;
}

export function clearRemovedAttendanceStorage(
  storage: Pick<Storage, "length" | "key" | "removeItem">,
  accountIds: readonly string[],
): void {
  const retainedAccountIds = new Set(accountIds);

  for (let index = storage.length - 1; index >= 0; index -= 1) {
    const key = storage.key(index);
    if (!key?.startsWith(seenStoragePrefix)) continue;

    const accountId = key.slice(seenStoragePrefix.length);
    if (!retainedAccountIds.has(accountId)) {
      storage.removeItem(key);
    }
  }
}
