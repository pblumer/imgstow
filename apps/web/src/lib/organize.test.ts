import { describe, expect, it } from "vitest";
import { markQuery, shortcutChange, tagTree } from "./organize";

describe("marks and shortcuts", () => {
  it("maps the mark selector to query fields", () => {
    expect(markQuery("all")).toEqual({ favorite: false, flag: null });
    expect(markQuery("favorite")).toEqual({ favorite: true, flag: null });
    expect(markQuery("unflagged")).toEqual({ favorite: false, flag: "none" });
  });

  it("turns keys into changes", () => {
    expect(shortcutChange("0", false)).toEqual({ rating: 0 });
    expect(shortcutChange("5", false)).toEqual({ rating: 5 });
    expect(shortcutChange("6", false)).toBeNull();
    expect(shortcutChange("f", false)).toEqual({ favorite: true });
    expect(shortcutChange("F", true)).toEqual({ favorite: false });
    expect(shortcutChange("p", false)).toEqual({ flag: "pick" });
    expect(shortcutChange("x", false)).toEqual({ flag: "reject" });
    expect(shortcutChange("u", false)).toEqual({ flag: "none" });
    expect(shortcutChange("a", false)).toBeNull();
  });
});

describe("tagTree", () => {
  it("inserts implied parents and orders depth-first", () => {
    const tree = tagTree([
      { path: "Reisen/Italien/Rom", count: 3 },
      { path: "familie", count: 5 },
      { path: "Reisen", count: 1 },
      { path: "Reisen/Italien/Florenz", count: 2 },
      { path: "Reisen/Bern", count: 4 },
    ]);
    expect(tree.map((n) => [n.path, n.depth, n.count])).toEqual([
      ["familie", 0, 5],
      ["Reisen", 0, 1],
      ["Reisen/Bern", 1, 4],
      ["Reisen/Italien", 1, null],
      ["Reisen/Italien/Florenz", 2, 2],
      ["Reisen/Italien/Rom", 2, 3],
    ]);
    expect(tagTree([])).toEqual([]);
  });
});
