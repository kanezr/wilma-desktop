import assert from "node:assert/strict";
import test from "node:test";
import { matchesFullText, searchExcerpt } from "../src/lib/fullTextSearch.ts";

test("matches all query terms across searchable fields without case sensitivity", () => {
  assert.equal(matchesFullText("BIOLOGY CELL", ["Biology project", "Cell membrane assignment"]), true);
  assert.equal(matchesFullText("biology missing", ["Biology project", "Cell membrane assignment"]), false);
  assert.equal(matchesFullText("  ", ["Biology project"]), false);
});

test("matches accented text and creates an excerpt around the match", () => {
  assert.equal(matchesFullText("aiti", ["Äiti soitti koululle"]), true);
  const excerpt = searchExcerpt(
    `Start text. ${"unrelated ".repeat(35)}Important homework instructions for tomorrow. ${"end ".repeat(20)}`,
    "homework instructions",
    70,
  );
  assert.match(excerpt, /homework instructions/);
  assert.ok(excerpt.length <= 72);
});
