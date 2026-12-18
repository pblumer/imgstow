// Human-readable summary of a change for the confirmation dialog.
import type { Change } from "./organize";
import type { AppState } from "./state.svelte";

export function describeChange(
  app: Pick<AppState, "t">,
  change: Change,
): string[] {
  const lines: string[] = [];
  if (change.rating != null) {
    lines.push(
      change.rating === 0
        ? app.t("change.ratingClear")
        : app.t("change.rating", { value: change.rating }),
    );
  }
  if (change.favorite != null)
    lines.push(
      app.t(change.favorite ? "change.favorite" : "change.unfavorite"),
    );
  if (change.flag != null) lines.push(app.t(`change.flag.${change.flag}`));
  if (change.add_tags?.length)
    lines.push(app.t("change.addTags", { tags: change.add_tags.join(", ") }));
  if (change.remove_tags?.length)
    lines.push(
      app.t("change.removeTags", { tags: change.remove_tags.join(", ") }),
    );
  return lines;
}
