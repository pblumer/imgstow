# 0039 Similar photos by perceptual hash

- Status: Accepted
- Date: 2026-12-19
- Requirements: LIB-03.5 (second part: similar photos by a classic perceptual
  hash, controlled grouping, never automatic deletion), CAT-06

## Context

ADR 0017 groups bit-identical media by SHA-256. LIB-03.5 also asks for similar
photos: resized, recompressed or lightly edited copies, and pictures of a
series. Similarity is no proof of identity, so the user compares and decides.
Libraries reach 500'000 photos. Comparing every pair (about 10^11 pairs) is not
possible.

## Decision

- **Hash.** dHash with 64 bits:
  - The picture is shrunk on load to 9×8, upright (EXIF orientation applied),
    in sRGB, by `vipsthumbnail` (ADR 0003).
  - Bit `8·row + column` is set when a grey value is brighter than its right
    neighbour.
  - The hash is computed from the original, not the cached thumbnail. The extra
    JPEG round of the thumbnail moved hashes of flat areas by 4 to 7 bits
    (measured on the fixtures), which is as much as the threshold itself.
  - Videos are not compared. Edits (ADR 0036) do not change the hash: the
    unedited picture is compared.
- **Storage.**
  - `perceptual_hashes (library_id, sha256)` holds one hash per content, so
    identical copies share one hash.
  - A content that cannot be read keeps the reason and is not tried again.
    Other failures, such as an offline folder or a missing tool, are retried in
    the next run.
  - The rows are disposable and can be recomputed at any time.
- **When.**
  - In the background after every scan and import, and at start.
  - One run at a time; requests during a run cause one more run (the same
    pattern as ADR 0038).
  - The run walks the content index in order, without sorting. It hashes four
    photos at a time, and each waits for a render slot, so the timeline's
    thumbnails are not starved.
- **Grouping** (`crates/application/src/similar_index.rs`).
  - Two levels:
    - *nearly the same*: at most 6 bits apart, the default;
    - *similar*: at most 11 bits apart.
  - Measured on the fixtures:
    - resized copy: 1 bit;
    - brightened by 8 %: 4 bits;
    - 2 % cropped: 5 bits;
    - series picture moved by about 1 %: 8 bits;
    - unrelated picture: 26 bits.
  - Groups are single-linkage: every pair within the threshold joins.
  - Multi-index hashing keeps this exact without comparing every pair:
    - the hash is split into four 16-bit blocks;
    - two hashes at most 11 bits apart differ in at most 2 bits of some block;
    - each hash is compared only with those that share a block value within
      that radius.
  - A unit test checks the result against a full pairwise comparison.
  - 500'000 random hashes take 0.4 s (nearly the same) and 2 s (similar), on
    all cores.
- **Groups are computed, not stored.**
  - A group lists the media outside the trash of every content in it.
  - A group of copies of one content is an identical duplicate (ADR 0017) and
    is not listed here.
  - Results are kept in memory per library and level. They are made again
    after media change (any change announced for media, which includes trash
    and restore), after each batch of new hashes, and after a group is marked
    as checked.
  - At 500'000 photos, reading the hashes takes about 1.5 s.
- **Decision.**
  - Nothing is chosen in advance. The user ticks the photos to move to the
    trash (ADR 0015, restorable, files untouched); at least one photo of the
    group stays.
  - "Checked, keep all" stores the group's contents in `similar_ignores`. The
    group moves to its own tab until a content that is not marked joins it.
- **Interface.**
  - «Similar photos» in the sidebar opens the dialog. It has the level, open
    and checked groups, larger thumbnails for comparing, and the dates,
    dimensions, sizes, locations and organisation of the photos.
  - While photos are still being compared, the dialog shows how many are left
    and follows the progress every 10 s. It never discards a choice already
    ticked.

## Alternatives considered

- *pHash (DCT) or aHash.* pHash is more robust against strong edits, but needs
  a DCT and float handling. aHash is weaker against brightness changes. dHash is
  the classic choice that libvips can feed directly.
- *BK-tree.* Simple, but at 11 bits it prunes almost nothing (measured: 33 s for
  500'000 hashes with hash maps, against 2 s for flat block tables).
- *Hashing the cached thumbnails.* Cheaper, but too noisy (see above).
- *Merging similar photos into stacks.* Changes the medium identity and the
  timeline. It may come later on top of these groups.

## Consequences

- dHash reacts to shifts at sharp edges. A series with clear movement can be
  more than 11 bits apart and is then not grouped. Mirrored, rotated or strongly
  cropped copies are not found.
- On the first run, a large library is compared over hours in the background.
  The dialog shows the progress.
- Open: an optional blur metric to suggest the sharpest picture of a series.
