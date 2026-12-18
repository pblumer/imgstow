import { describe, expect, it } from "vitest";
import type { Album } from "./api-types";
import {
  albumConflict,
  albumPath,
  albumTree,
  moveTargets,
  subtree,
} from "./albums";

const album = (
  id: string,
  name: string,
  kind: "album" | "folder",
  parent: string | null = null,
): Album => ({
  id,
  library_id: "l",
  parent_id: parent,
  kind,
  name,
  revision: 1,
  count: 0,
  created_at: "2026-01-01T00:00:00Z",
  updated_at: "2026-01-01T00:00:00Z",
});

const albums = [
  album("best", "Beste", "album"),
  album("travel", "Reisen", "folder"),
  album("rome", "Rom", "album", "travel"),
  album("italy", "Italien", "folder", "travel"),
  album("florence", "Florenz", "album", "italy"),
  album("orphan", "Waise", "album", "gone"),
];

describe("albums", () => {
  it("orders folders first, depth-first", () => {
    expect(albumTree(albums).map((n) => `${n.depth}:${n.album.name}`)).toEqual([
      "0:Reisen",
      "1:Italien",
      "2:Florenz",
      "1:Rom",
      "0:Beste",
      "0:Waise",
    ]);
  });

  it("excludes a folder and its subtree from move targets", () => {
    expect([...subtree(albums, "travel")].sort()).toEqual([
      "florence",
      "italy",
      "rome",
      "travel",
    ]);
    expect(moveTargets(albums, "italy").map((n) => n.album.id)).toEqual([
      "travel",
    ]);
    expect(moveTargets(albums, "travel")).toEqual([]);
    expect(moveTargets(albums, null).map((n) => n.album.id)).toEqual([
      "travel",
      "italy",
    ]);
  });

  it("builds the path of an album", () => {
    expect(albumPath(albums, "florence").map((a) => a.name)).toEqual([
      "Reisen",
      "Italien",
      "Florenz",
    ]);
    expect(albumPath(albums, "unknown")).toEqual([]);
  });

  it("classifies conflicts", () => {
    expect(
      albumConflict(
        "conflict: an album or folder with this name already exists here",
      ),
    ).toBe("name");
    expect(
      albumConflict(
        "conflict: the folder is not empty; move or delete its albums first",
      ),
    ).toBe("notEmpty");
    expect(albumConflict("conflict: the album was changed elsewhere")).toBe(
      "changed",
    );
  });
});
