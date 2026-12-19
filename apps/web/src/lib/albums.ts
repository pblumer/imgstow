// Albums in the UI: the sidebar tree, move targets and conflict reasons.
// Pure functions.
import type { Album } from "./api-types";

export interface AlbumNode {
  album: Album;
  depth: number;
}

/**
 * Depth-first tree: in each folder, folders first, then albums, each by name.
 * Albums whose parent is unknown (e.g. deleted meanwhile) appear at the top.
 */
export function albumTree(albums: readonly Album[]): AlbumNode[] {
  const ids = new Set(albums.map((a) => a.id));
  const children = new Map<string | null, Album[]>();
  for (const album of albums) {
    const parent =
      album.parent_id && ids.has(album.parent_id) ? album.parent_id : null;
    const list = children.get(parent) ?? [];
    list.push(album);
    children.set(parent, list);
  }
  const order = (a: Album, b: Album) =>
    a.kind === b.kind
      ? a.name.localeCompare(b.name)
      : a.kind === "folder"
        ? -1
        : 1;
  const out: AlbumNode[] = [];
  const visit = (parent: string | null, depth: number, seen: Set<string>) => {
    for (const album of (children.get(parent) ?? []).sort(order)) {
      if (seen.has(album.id)) continue;
      seen.add(album.id);
      out.push({ album, depth });
      visit(album.id, depth + 1, seen);
    }
  };
  visit(null, 0, new Set());
  return out;
}

/** The album and everything below it. */
export function subtree(albums: readonly Album[], id: string): Set<string> {
  const result = new Set([id]);
  let grew = true;
  while (grew) {
    grew = false;
    for (const a of albums) {
      if (a.parent_id && result.has(a.parent_id) && !result.has(a.id)) {
        result.add(a.id);
        grew = true;
      }
    }
  }
  return result;
}

/** Folders an album or folder can move to (not itself or below itself). */
export function moveTargets(
  albums: readonly Album[],
  id: string | null,
): AlbumNode[] {
  const excluded = id ? subtree(albums, id) : new Set<string>();
  return albumTree(albums).filter(
    (n) => n.album.kind === "folder" && !excluded.has(n.album.id),
  );
}

/** Folder names from the top down to the album, e.g. ["Travel", "Italy"]. */
export function albumPath(albums: readonly Album[], id: string): Album[] {
  const byId = new Map(albums.map((a) => [a.id, a]));
  const path: Album[] = [];
  let current = byId.get(id);
  while (current && path.length < 64) {
    path.unshift(current);
    current = current.parent_id ? byId.get(current.parent_id) : undefined;
  }
  return path;
}

export type AlbumConflict = "name" | "notEmpty" | "changed";

/** Reason of a 409 from the album endpoints (see crates/catalog/src/albums.rs). */
export function albumConflict(message: string): AlbumConflict {
  if (message.includes("name already exists")) return "name";
  if (message.includes("not empty")) return "notEmpty";
  return "changed";
}

/** A medium of the view with its position. */
export interface Placed {
  index: number;
  id: string;
}

export interface MovePlan {
  /** Media to move, in their current order. */
  items: string[];
  /** Medium to put them before; null for the end. */
  before: string | null;
}

/**
 * What moving `moving` before the item at `target` (null: to the end) asks of
 * the server, or null when nothing would change. A target that is itself moved
 * stands for the next item that is not.
 */
export function planMove(
  moving: readonly Placed[],
  target: number | null,
  count: number,
  idAt: (index: number) => string | undefined,
): MovePlan | null {
  if (moving.length === 0) return null;
  const sorted = [...moving].sort((a, b) => a.index - b.index);
  const moved = new Set(sorted.map((m) => m.index));
  let anchor = target === null ? count : Math.max(0, Math.min(count, target));
  while (anchor < count && moved.has(anchor)) anchor++;
  // Already a block right before the anchor: no change.
  const first = sorted[0]!.index;
  const contiguous = sorted.every((m, i) => m.index === first + i);
  if (contiguous && first + sorted.length === anchor) return null;
  if (anchor >= count) return { items: sorted.map((m) => m.id), before: null };
  const before = idAt(anchor);
  if (before === undefined) return null;
  return { items: sorted.map((m) => m.id), before };
}
