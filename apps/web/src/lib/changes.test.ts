import { describe, expect, it } from "vitest";
import { ChangeQueue } from "./changes";

describe("own changes", () => {
  it("go out one after the other, each with the revision the one before confirmed", async () => {
    const queue = new ChangeQueue();
    const sent: { id: string; revision: number }[][] = [];
    let release!: () => void;
    const first = queue.run([{ id: "a", revision: 3 }], async (items) => {
      sent.push(items);
      await new Promise<void>((r) => (release = r));
      queue.learn([{ id: "a", revision: 4 }]);
    });
    // Made while the first is still on its way, from the same old revision.
    const second = queue.run([{ id: "a", revision: 3 }], async (items) => {
      sent.push(items);
    });
    await Promise.resolve();
    expect(sent).toEqual([[{ id: "a", revision: 3 }]]);
    release();
    await Promise.all([first, second]);
    expect(sent).toEqual([[{ id: "a", revision: 3 }], [{ id: "a", revision: 4 }]]);
  });

  it("keep a newer revision seen elsewhere and survive a failed change", async () => {
    const queue = new ChangeQueue();
    queue.learn([{ id: "a", revision: 4 }]);
    await expect(
      queue.run([{ id: "a", revision: 4 }], async () => {
        throw new Error("offline");
      }),
    ).rejects.toThrow("offline");
    const items = await queue.run([{ id: "a", revision: 9 }, { id: "b", revision: 1 }], async (i) => i);
    expect(items).toEqual([
      { id: "a", revision: 9 },
      { id: "b", revision: 1 },
    ]);
  });
});
