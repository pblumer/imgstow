# Design concept

Status: M0 (2026-12-17). The concept, the clickable wireframes and the running UI share
one set of tokens. Everything here is original work for imgstow; no layouts, icons or
brand assets of other products are reused.

- Clickable wireframes: [wireframes/index.html](wireframes/index.html) (open locally in
  a browser; no external resources).
- Screenshot of the running UI (synthetic test images):
  [screens/library-folder-view.png](screens/library-folder-view.png)
- App icon source: [app-icon.svg](app-icon.svg) (also `apps/desktop/icons/app-icon.svg`)

## Principles

1. **Photos carry the colour.** Surfaces are calm and neutral; one petrol accent marks
   selection, focus and the current place. No decorative badges or loud areas.
2. **Honest states.** Offline, missing, unsupported and failed items are labelled with
   text and an icon, never by colour alone. Progress is real (job counts), never faked.
3. **Nothing destructive by default.** Originals are read-only; critical operations
   (later: delete, move, purge) show target, scope and consequences first.
4. **Fast to understand.** Plain words instead of technical jargon in basic functions;
   expert details (hashes, codecs, sources of capture times) live in the details panel.
5. **Keyboard and screen reader first-class.** Visible focus, logical tab order,
   listbox semantics in the grid, labelled dialogs.

## Brand

- Name always lowercase: **imgstow**. Motto: *Your photos. Your storage. Your freedom.*
- Mark: an abstract picture card (frame, mountain line, sun) resting on a storage shelf
  (two lines). Petrol tile with white lines for the app icon; outline + accent in the UI.
- Typography: the platform's system font stack (no web fonts, no network); monospace
  only for paths and hashes. Sizes 12–15 px in the chrome, 13.5 px body.

## Tokens (`apps/web/src/app.css`)

| Token | Light | Dark | Use |
| --- | --- | --- | --- |
| `--bg` | `#f6f4f0` warm white | `#12161b` anthracite/navy | window background |
| `--surface` | `#fbfaf7` | `#181d23` | panels, bars |
| `--surface-2/3` | `#eeebe5` / `#e4e0d8` | `#20262e` / `#29313b` | hover, pressed |
| `--border` | `#dcd7ce` | `#2d3540` | separators |
| `--text` | `#1d2126` | `#e6e8eb` | text |
| `--muted` | `#565d66` | `#a3abb5` | secondary text (≥ 4.5:1 on surfaces) |
| `--accent` | `#1d6a82` petrol | `#62b4cf` | focus, selection, current item |
| `--accent-soft` | `#d9e9ee` | `#1d3540` | current row background |
| `--danger` / `--warning` | `#a3332b` / `#8a5a00` | `#f08a80` / `#e0b45c` | errors, warnings (always with text) |

Spacing scale 4/8/12/16/24/32 px; radius 8 px (5 px small); grid gap 6 px. Theme:
system, light or dark; stored per device, reset in the settings.

## Layout (desktop and wide browser)

```text
┌──────────────────────────────────────────────────────────────────────────┐
│ ▣ imgstow   Family ▾                                     ◫  ⚙  ⇥          │ top bar
├────────────────┬────────────────────────────────────────┬────────────────┤
│ LIBRARY        │ Pictures › Noel › 2024   36 items  ☐ incl. subfolders   │ view header
│ ▣ All media    │ ┌────┐┌────┐┌────┐┌────┐┌────┐┌────┐   │ DETAILS        │
│ FOLDERS        │ │    ││    ││    ││    ││    ││    │   │ name, preview  │
│ ▾ Pictures  62 │ └────┘└────┘└────┘└────┘└────┘└────┘   │ capture time   │
│   /home/…/Pic… │ ┌────┐┌────┐┌────┐┌────┐┌────┐┌────┐   │  + offset +    │
│   ▸ Noel    36 │ │    ││    ││    ││    ││    ││    │   │  source        │
│     screens 19 │ └────┘└────┘└────┘└────┘└────┘└────┘   │ camera, GPS    │
│ + Add folder   │      (virtualized, keyset paging)      │ copies, hash   │
├────────────────┴────────────────────────────────────────┴────────────────┤
│ 36 items                 Scan of Pictures: 120 of 400 … [Cancel]  Issues │ status bar
└──────────────────────────────────────────────────────────────────────────┘
```

The specification's target layout adds work areas (Viewer, Edit, Organize,
Administration), albums, smart albums, search and import. They appear in the
wireframes as *planned* screens and are not shown in the product until they work (no
dead controls).

## Components (implemented)

| Component | Behaviour | Accessibility |
| --- | --- | --- |
| Sign-in | key from the link fragment or typed; error states | labelled field, errors announced |
| Onboarding | create library, choose folder (native dialog or path), start scan; skippable | step headings, labelled fields |
| Sidebar + folder tree | all media, folders with real subfolders, counts, full path, rescan | `nav`, disclosure buttons with `aria-expanded`, `aria-current` |
| View header | title or breadcrumb, count, "include subfolders" | breadcrumb `nav` with `aria-current="page"` |
| Grid | virtualized, thumbnail size 96–320 px, placeholders, video duration, offline marker | `listbox` + `aria-activedescendant`, arrows/Page/Home/End |
| Details panel | capture time with source, dimensions, camera, GPS, codecs, copies | definition list, collapsible |
| Status bar | count, job progress, cancel, issues dialog | `role=status` for progress |
| Dialogs | add folder, settings, issues | native modal `dialog` (`showModal`), labelled by its title; Escape closes |

## Language and tone

English and German (Switzerland) from day one: no "ß", Swiss number grouping
(`12'450`), dates `17.12.2026`. Short sentences, active voice, no marketing copy.
User-facing errors say what happened and what to do; technical details stay in logs.

## Next design work

M1: albums, ratings/tags, search and filter bar, trash, list view, multi-select.
M2: viewer (zoom/pan, filmstrip, compare) and editor (grouped controls, histogram,
before/after). Each starts as a wireframe screen in `wireframes/index.html`.
