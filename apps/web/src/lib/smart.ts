// Smart albums in the UI: the editable form of a rule, the compact rule sent to
// the server, a readable summary and conflict reasons. Pure functions.
import type {
  Flag,
  KindFilter,
  LocationRule,
  MediaFormat,
  OnlineRule,
  SmartRule,
} from "./api-types";
import type { AppState } from "./state.svelte";

/** A rule as the dialog edits it: every criterion present, '' or [] = any. */
export interface RuleDraft {
  kind: KindFilter | "";
  formats: MediaFormat[];
  from: string;
  to: string;
  cameras: string[];
  lenses: string[];
  location: LocationRule | "";
  /** 0 = any rating. */
  minRating: number;
  favorite: boolean;
  flag: Flag | "";
  tags: string[];
  availability: OnlineRule | "";
  /** "yes": edited, "no": never edited. */
  edited: "yes" | "no" | "";
  roots: string[];
  /** Import source folders, as recorded by the imports. */
  importSources: string[];
}

export function emptyDraft(): RuleDraft {
  return {
    kind: "",
    formats: [],
    from: "",
    to: "",
    cameras: [],
    lenses: [],
    location: "",
    minRating: 0,
    favorite: false,
    flag: "",
    tags: [],
    availability: "",
    edited: "",
    roots: [],
    importSources: [],
  };
}

export function toDraft(rule: SmartRule): RuleDraft {
  return {
    kind: rule.kind ?? "",
    formats: [...(rule.formats ?? [])],
    from: rule.captured_from ?? "",
    to: rule.captured_to ?? "",
    cameras: [...(rule.cameras ?? [])],
    lenses: [...(rule.lenses ?? [])],
    location: rule.location ?? "",
    minRating: rule.min_rating ?? 0,
    favorite: rule.favorite ?? false,
    flag: rule.flag ?? "",
    tags: [...(rule.tags ?? [])],
    availability: rule.availability ?? "",
    edited: rule.edited === true ? "yes" : rule.edited === false ? "no" : "",
    roots: [...(rule.storage_roots ?? [])],
    importSources: [...(rule.import_sources ?? [])],
  };
}

/** The rule to send: only criteria that restrict (the server rejects `null` lists). */
export function toRule(draft: RuleDraft): SmartRule {
  const rule: SmartRule = {};
  if (draft.kind) rule.kind = draft.kind;
  if (draft.formats.length) rule.formats = [...draft.formats];
  if (draft.from) rule.captured_from = draft.from;
  if (draft.to) rule.captured_to = draft.to;
  if (draft.cameras.length) rule.cameras = [...draft.cameras];
  if (draft.lenses.length) rule.lenses = [...draft.lenses];
  if (draft.location) rule.location = draft.location;
  if (draft.minRating > 0) rule.min_rating = draft.minRating;
  if (draft.favorite) rule.favorite = true;
  if (draft.flag) rule.flag = draft.flag;
  if (draft.tags.length) rule.tags = [...draft.tags];
  if (draft.availability) rule.availability = draft.availability;
  if (draft.edited) rule.edited = draft.edited === "yes";
  if (draft.roots.length) rule.storage_roots = [...draft.roots];
  if (draft.importSources.length) rule.import_sources = [...draft.importSources];
  return rule;
}

export function isEmptyRule(rule: SmartRule): boolean {
  return Object.keys(rule).length === 0;
}

/** A period whose start lies after its end. */
export function invalidPeriod(draft: RuleDraft): boolean {
  return draft.from !== "" && draft.to !== "" && draft.from > draft.to;
}

/** Display name of a file format, e.g. `heif` → `HEIF`. */
export function formatLabel(format: MediaFormat): string {
  return format.toUpperCase();
}

/** Short name of an import source: its last folder name (any separator). */
export function sourceLabel(path: string): string {
  const parts = path.split(/[\\/]+/).filter((p) => p !== "");
  return parts[parts.length - 1] ?? path;
}

/** Why a smart album change was refused with 409. */
export function smartConflict(message: string): "name" | "changed" {
  return /already exists/i.test(message) ? "name" : "changed";
}

/**
 * Short readable criteria, e.g. ["Photos", "From 1 Jan 2024", "Camera: X100V"],
 * for the view header. `formatDay` renders a `YYYY-MM-DD` day, `rootName` a
 * storage root id.
 */
export function describeRule(
  app: Pick<AppState, "t" | "tp">,
  rule: SmartRule,
  formatDay: (day: string) => string,
  rootName: (id: string) => string,
): string[] {
  const t = app.t;
  const parts: string[] = [];
  if (rule.kind)
    parts.push(
      t(rule.kind === "photos" ? "view.kindPhotos" : "view.kindVideos"),
    );
  if (rule.formats?.length)
    parts.push(rule.formats.map(formatLabel).join(", "));
  if (rule.captured_from && rule.captured_to)
    parts.push(
      t("smart.summary.between", {
        from: formatDay(rule.captured_from),
        to: formatDay(rule.captured_to),
      }),
    );
  else if (rule.captured_from)
    parts.push(t("smart.summary.from", { day: formatDay(rule.captured_from) }));
  else if (rule.captured_to)
    parts.push(t("smart.summary.to", { day: formatDay(rule.captured_to) }));
  if (rule.cameras?.length)
    parts.push(t("smart.summary.cameras", { values: rule.cameras.join(", ") }));
  if (rule.lenses?.length)
    parts.push(t("smart.summary.lenses", { values: rule.lenses.join(", ") }));
  if (rule.location) parts.push(t(`smart.location.${rule.location}`));
  if (rule.min_rating) parts.push(app.tp("view.ratingMin", rule.min_rating));
  if (rule.favorite) parts.push(t("mark.favorite"));
  if (rule.flag) parts.push(t(`smart.flag.${rule.flag}`));
  if (rule.tags?.length)
    parts.push(t("smart.summary.tags", { values: rule.tags.join(", ") }));
  if (rule.availability)
    parts.push(t(`smart.availability.${rule.availability}`));
  if (rule.storage_roots?.length)
    parts.push(
      t("smart.summary.roots", {
        values: rule.storage_roots.map(rootName).join(", "),
      }),
    );
  if (rule.import_sources?.length)
    parts.push(
      t("smart.summary.importSources", {
        values: rule.import_sources.map(sourceLabel).join(", "),
      }),
    );
  return parts;
}
