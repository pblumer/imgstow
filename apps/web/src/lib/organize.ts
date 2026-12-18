// Ratings, flags and tags in the UI: filters, change descriptions and the tag
// tree. Pure functions.
import type { AssetChangeRequest, Flag, TagCount } from "./api-types";

/** One selector for favourites and pick/reject. */
export type MarkFilter = "all" | "favorite" | "pick" | "reject" | "unflagged";
export const MARK_FILTERS: readonly MarkFilter[] = [
  "all",
  "favorite",
  "pick",
  "reject",
  "unflagged",
];

export function markQuery(mark: MarkFilter): {
  favorite: boolean;
  flag: Flag | null;
} {
  switch (mark) {
    case "all":
      return { favorite: false, flag: null };
    case "favorite":
      return { favorite: true, flag: null };
    case "pick":
      return { favorite: false, flag: "pick" };
    case "reject":
      return { favorite: false, flag: "reject" };
    case "unflagged":
      return { favorite: false, flag: "none" };
  }
}

/** A change without the items it applies to. */
export type Change = Omit<AssetChangeRequest, "items">;

/** Keyboard shortcut → change, or null. Favourite toggles based on the targets. */
export function shortcutChange(
  key: string,
  allFavorite: boolean,
): Change | null {
  if (/^[0-5]$/.test(key)) return { rating: Number(key) };
  switch (key.toLowerCase()) {
    case "f":
      return { favorite: !allFavorite };
    case "p":
      return { flag: "pick" };
    case "x":
      return { flag: "reject" };
    case "u":
      return { flag: "none" };
    default:
      return null;
  }
}

export interface TagNode {
  /** Full path, also for implied parents. */
  path: string;
  name: string;
  depth: number;
  /** Media carrying exactly this tag; null for parents that exist only through children. */
  count: number | null;
}

/**
 * Tag tree in display order: implied parents are inserted, siblings sorted
 * case-insensitively (the server sorts by the lowercase key already).
 */
export function tagTree(tags: readonly TagCount[]): TagNode[] {
  const byKey = new Map<string, TagNode>();
  for (const tag of tags) {
    const parts = tag.path.split("/");
    for (let depth = 0; depth < parts.length; depth++) {
      const path = parts.slice(0, depth + 1).join("/");
      const key = path.toLowerCase();
      const own = depth === parts.length - 1 ? tag.count : null;
      const existing = byKey.get(key);
      if (existing) {
        if (own !== null) existing.count = own;
      } else {
        byKey.set(key, { path, name: parts[depth]!, depth, count: own });
      }
    }
  }
  // Sorting by the lowercase path segments yields a depth-first order.
  return [...byKey.entries()]
    .sort(([a], [b]) => {
      const pa = a.split("/");
      const pb = b.split("/");
      for (let i = 0; i < Math.min(pa.length, pb.length); i++) {
        const c = pa[i]!.localeCompare(pb[i]!);
        if (c !== 0) return c;
      }
      return pa.length - pb.length;
    })
    .map(([, node]) => node);
}
