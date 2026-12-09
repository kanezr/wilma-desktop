export interface LocalMessageAnnotation {
  starred: boolean;
  labels: string[];
}

const storagePrefix = "wilma-desktop-message-annotations-v1:";

export function messageAnnotationsStorageKey(accountId: string): string {
  return `${storagePrefix}${accountId}`;
}

function isRecord(value: unknown): value is Record<string, unknown> {
  return typeof value === "object" && value !== null && !Array.isArray(value);
}

function isAnnotation(value: unknown): value is LocalMessageAnnotation {
  return (
    isRecord(value) &&
    typeof value.starred === "boolean" &&
    Array.isArray(value.labels) &&
    value.labels.every((label) => typeof label === "string")
  );
}

export function loadMessageAnnotations(
  storage: Pick<Storage, "getItem">,
  accountId: string,
): Record<string, LocalMessageAnnotation> {
  const saved = storage.getItem(messageAnnotationsStorageKey(accountId));
  if (saved === null) return {};

  const parsed: unknown = JSON.parse(saved);
  if (!isRecord(parsed)) {
    throw new Error("Saved message annotations have an invalid format.");
  }
  const annotations: Record<string, LocalMessageAnnotation> = {};
  for (const [messageId, annotation] of Object.entries(parsed)) {
    if (!/^\d+$/.test(messageId) || !isAnnotation(annotation)) {
      throw new Error("Saved message annotations have an invalid format.");
    }
    annotations[messageId] = annotation;
  }
  return annotations;
}

export function saveMessageAnnotations(
  storage: Pick<Storage, "setItem">,
  accountId: string,
  annotations: Record<string, LocalMessageAnnotation>,
): void {
  storage.setItem(messageAnnotationsStorageKey(accountId), JSON.stringify(annotations));
}

export function clearRemovedMessageAnnotations(
  storage: Pick<Storage, "length" | "key" | "removeItem">,
  accountIds: readonly string[],
): void {
  const retainedAccountIds = new Set(accountIds);

  for (let index = storage.length - 1; index >= 0; index -= 1) {
    const key = storage.key(index);
    if (!key?.startsWith(storagePrefix)) continue;

    const accountId = key.slice(storagePrefix.length);
    if (!retainedAccountIds.has(accountId)) {
      storage.removeItem(key);
    }
  }
}
