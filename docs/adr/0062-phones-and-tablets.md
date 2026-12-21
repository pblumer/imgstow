# 0062 Phones and tablets

- Status: Accepted
- Date: 2026-12-21
- Requirements: UX-08 (responsive browser view, mobile core flows), DEP-04 (the same web app in the browser)
- Builds on: ADR 0030 (browser upload), the layout of the design concept

## Context

The web app was built for a mouse on a wide screen.
- Below 640 px the sidebar was hidden, so a phone had no way to another view. Below 900 px the details were hidden.
- The filters took a third of a phone's screen.
- A medium opened with a double click, which touch screens do not have.
- Buttons were 26 to 32 px, too small for a finger.

The specification asks for viewing, uploading and basic organizing on mobile. A native app is not part of the beta.

## Decision

**The same app, other arrangements.** There are no separate mobile pages; the components rearrange.
- **Below 640 px (phones):**
  - The sidebar is a drawer behind a menu button. It closes when a view is chosen, on Escape and with a tap beside it.
  - The top bar shows only what is needed.
  - The filters fold away behind «Filters», which shows how many are set.
  - The viewer's tools get a row of their own.
- **Below 900 px (tablets upright):** the details panel is an overlay. It is closed at first, not kept between visits, and closes on Escape or a tap beside it. Wide screens keep their stored choice.
- **Touch screens (`pointer: coarse`):** buttons, fields and the status bar are at least 40 px, and so are the tree toggles.

**Touch gestures, in addition to the mouse and the keyboard:**
- **Tap a medium** to open it.
- **Swipe sideways in the viewer** (at least 60 px, mostly horizontal, unzoomed) to move to the next or previous medium.
- **Long press (500 ms)** starts selecting. Then taps add and remove media, and a bar shows the count with «Organize» (opens the details for the selection) and «Done».
- The mouse keeps click to select and double click to open; Shift and Ctrl/Cmd keep their meaning.

**Upload from the phone** is the browser upload of ADR 0030, through the system's file picker.

## Alternatives considered

- **A separate mobile app or pages.** Two interfaces to keep in step. A native app is excluded for the beta by the specification.
- **Tap selects, as with the mouse.** Then opening needs a second gesture that phones do not offer well. Photo apps on phones open on tap and select on long press, and people expect that.
- **Pinch to zoom in the viewer.** Left for later. The zoom buttons work on touch screens.

## Consequences

- Phones and tablets get the core flows: browse, filter, open and swipe, select, rate, flag, tag, albums, upload.
- The browser E2E `24-responsive` runs them in a phone (390×844) and a tablet (820×1180) viewport with touch. It also checks that every visible button is at least 40 px.
- An automated accessibility audit (for example axe) would need a new package and is not added. The checks are roles, names and target sizes.
- The editor and the map are usable on tablets. On phones they work, but they are not yet arranged for them.
