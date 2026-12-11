function normalize(value: string): string {
  return value
    .normalize("NFKC")
    .toLocaleLowerCase()
    .normalize("NFD")
    .replace(/\p{Diacritic}/gu, "");
}

export function matchesFullText(query: string, fields: readonly (string | null | undefined)[]): boolean {
  const terms = normalize(query).split(/\s+/).filter(Boolean);
  if (!terms.length) return false;
  const content = normalize(fields.filter(Boolean).join(" "));
  return terms.every((term) => content.includes(term));
}

export function searchExcerpt(text: string, query: string, maxLength = 220): string {
  const plainText = text
    .replace(/!\[([^\]]*)\]\([^)]*\)/g, "$1")
    .replace(/\[([^\]]+)\]\([^)]*\)/g, "$1")
    .replace(/[`*_>#]/g, "")
    .replace(/\s+/g, " ")
    .trim();
  if (plainText.length <= maxLength) return plainText;

  const normalizedText = normalize(plainText);
  const terms = normalize(query).split(/\s+/).filter(Boolean);
  const matchIndex = terms
    .map((term) => normalizedText.indexOf(term))
    .filter((index) => index >= 0)
    .sort((a, b) => a - b)[0] ?? 0;
  const start = Math.max(0, Math.min(matchIndex - Math.floor(maxLength / 3), plainText.length - maxLength));
  const excerpt = plainText.slice(start, start + maxLength);
  return `${start > 0 ? "…" : ""}${excerpt}${start + maxLength < plainText.length ? "…" : ""}`;
}
