// One person's own changes to media, one after the other (ADR 0060). A
// change made while an earlier one is still on its way would carry the
// revision from before it and come back as a conflict with oneself; here
// it waits for the earlier one and goes out with the revision that change
// confirmed. Changes by other people still show as conflicts.
import type { AssetVersion } from './api-types';

export class ChangeQueue {
  private last: Promise<unknown> = Promise.resolve();
  /** Revisions confirmed by this person's own changes. */
  private readonly known = new Map<string, number>();

  /**
   * Runs `send` once every earlier change has finished, with the items at
   * the newest revision known by then.
   */
  run<T>(items: AssetVersion[], send: (items: AssetVersion[]) => Promise<T>): Promise<T> {
    const next = this.last.then(() => send(this.current(items)));
    this.last = next.catch(() => undefined);
    return next;
  }

  /** Notes the revisions a change confirmed. */
  learn(updated: AssetVersion[]): void {
    for (const v of updated) this.known.set(v.id, Math.max(v.revision, this.known.get(v.id) ?? 0));
  }

  current(items: AssetVersion[]): AssetVersion[] {
    return items.map((v) => ({ id: v.id, revision: Math.max(v.revision, this.known.get(v.id) ?? 0) }));
  }
}
