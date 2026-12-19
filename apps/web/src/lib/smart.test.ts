import { describe, expect, it } from "vitest";
import type { SmartRule } from "./api-types";
import {
  describeRule,
  emptyDraft,
  invalidPeriod,
  isEmptyRule,
  smartConflict,
  sourceLabel,
  toDraft,
  toRule,
} from "./smart";

describe("smart album rules", () => {
  it("send only criteria that restrict", () => {
    expect(toRule(emptyDraft())).toEqual({});
    expect(isEmptyRule(toRule(emptyDraft()))).toBe(true);
    const draft = {
      ...emptyDraft(),
      kind: "photos" as const,
      cameras: ["X100V"],
      minRating: 4,
      from: "2024-01-01",
    };
    expect(toRule(draft)).toEqual({
      kind: "photos",
      cameras: ["X100V"],
      min_rating: 4,
      captured_from: "2024-01-01",
    });
  });

  it("round-trip through the draft", () => {
    const rule: SmartRule = {
      formats: ["heif", "jpeg"],
      captured_to: "2024-12-31",
      lenses: ["23mm F2"],
      location: "known",
      favorite: true,
      flag: "pick",
      tags: ["Reisen/Italien"],
      availability: "offline",
      edited: false,
      storage_roots: ["r1"],
      import_sources: ["/run/media/pat/EOS_DIGITAL"],
    };
    expect(toRule(toDraft(rule))).toEqual(rule);
    // Server responses carry every field, with nulls and empty lists.
    const full = {
      ...rule,
      kind: null,
      cameras: [],
      captured_from: null,
      min_rating: null,
    } as SmartRule;
    expect(toDraft({ edited: true }).edited).toBe("yes");
    expect(toDraft({ edited: null } as SmartRule).edited).toBe("");
    expect(toRule(toDraft(full))).toEqual(rule);
  });

  it("detect a period that ends before it starts", () => {
    expect(
      invalidPeriod({ ...emptyDraft(), from: "2024-02-01", to: "2024-01-31" }),
    ).toBe(true);
    expect(
      invalidPeriod({ ...emptyDraft(), from: "2024-02-01", to: "2024-02-01" }),
    ).toBe(false);
    expect(invalidPeriod({ ...emptyDraft(), from: "2024-02-01" })).toBe(false);
  });

  it("are summarised in order", () => {
    const app = {
      t: (key: string, params?: Record<string, unknown>) =>
        params ? `${key}${JSON.stringify(params)}` : key,
      tp: (key: string, count: number) => `${key}:${count}`,
    } as unknown as Parameters<typeof describeRule>[0];
    const parts = describeRule(
      app,
      {
        kind: "videos",
        formats: ["mp4"],
        captured_from: "2024-01-01",
        captured_to: "2024-02-01",
        min_rating: 3,
        storage_roots: ["r1"],
        import_sources: ["/media/EOS_DIGITAL/", "C:\\Users\\pat\\Phone"],
      },
      (day) => `<${day}>`,
      (id) => `root ${id}`,
    );
    expect(parts).toEqual([
      "view.kindVideos",
      "MP4",
      'smart.summary.between{"from":"<2024-01-01>","to":"<2024-02-01>"}',
      "view.ratingMin:3",
      'smart.summary.roots{"values":"root r1"}',
      'smart.summary.importSources{"values":"EOS_DIGITAL, Phone"}',
    ]);
  });

  it("name import sources by their last folder", () => {
    expect(sourceLabel("/media/card/DCIM")).toBe("DCIM");
    expect(sourceLabel("D:\\")).toBe("D:");
    expect(sourceLabel("/")).toBe("/");
  });

  it("tell name conflicts from stale revisions", () => {
    expect(smartConflict("a smart album with this name already exists")).toBe(
      "name",
    );
    expect(
      smartConflict("the smart album was changed elsewhere in the meantime"),
    ).toBe("changed");
  });
});
