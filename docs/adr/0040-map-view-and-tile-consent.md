# 0040 Map view with an offline outline and tiles only after consent

- Status: Accepted
- Date: 2026-12-19
- Requirements: LIB-02.6 (map view from GPS with offline fallback; online maps
  only after consent), privacy rules of the specification

## Context

Photos with a GPS position should be shown on a map. The specification asks
for an offline fallback and for online maps only after consent. imgstow runs
locally, so the positions of the photos are private data that must not leave
the machine. Map tiles come from third parties with their own terms:

- OpenStreetMap's tile servers allow light use with a credit and no bulk
  downloads.
- swisstopo's tiles are free, also commercially, with the credit «© swisstopo».
  They cover Switzerland and its surroundings.

The owner chose OpenStreetMap and swisstopo.

## Decision

- **Offline by default.** The map draws the land areas of Natural Earth (1:110m,
  public domain, rounded to 0.1°, 19 kB compressed) as a separate script loaded
  with the map only. Nothing is requested from the internet.
- **Consent is a server setting.** «Settings → Map» offers:
  - outline only (the default);
  - OpenStreetMap (worldwide);
  - swisstopo (national map, Web Mercator tiles);
  - another provider (an `https://` URL with `{z}`, `{x}`, `{y}` and a credit).

  The choice is stored in `server_settings` (migration 0024) and recorded in
  the audit log. The setting explains that the provider can see roughly which
  areas are viewed.
- **What leaves the machine.**
  - Only the browser loads tiles, those of the visible area, directly from the
    chosen provider.
  - The positions of the photos and the markers are never sent anywhere.
  - Tiles are requested with `referrerpolicy="origin"`: the provider learns the
    page's origin, as OpenStreetMap asks, but never a path.
- **Security policy.**
  - The page's `img-src` allows the chosen provider's origin and no other.
  - API responses never allow it.
  - A newly chosen provider takes effect after a reload (a policy is fixed when
    the page loads); the map says so and offers the reload.
  - Choosing «outline only» takes effect at once.
  - Custom URLs are restricted to a plain `https://` host and the three
    placeholders, so the policy cannot be widened by text in the URL.
- **Markers.**
  - `GET /libraries/{id}/map?view=…&zoom=…` groups the media of the visible
    area into cells of 64 screen pixels. Each marker carries:
    - the mean position;
    - the number of media;
    - the newest medium as its thumbnail;
    - the cell as an `area`.
  - It takes the timeline's filters (kind, rating, marks, search).
  - A covering partial index on positions keeps the whole world at 250'000
    positions at 0.4 s and a city at 8 ms.
- **Places.** A marker opens its cell as a timeline: the timeline filter `area`
  (`south,west,north,east`, also across the 180° meridian) works everywhere the
  timeline works.
- **No map library.** A small Web Mercator implementation (`geo.ts`, unit
  tested) draws tiles, the outline and markers. It pans by dragging and with the
  arrow keys, zooms with the wheel, `+`/`-` and buttons, and shows the provider's
  credit. Leaflet or MapLibre would add a dependency for features not needed
  here.

## Consequences

- Offline, the outline is coarse. Markers still split up to zoom 12, but there
  are no streets.
- swisstopo shows little outside Switzerland. OpenStreetMap is the worldwide
  choice.
- If many users of one installation use OpenStreetMap heavily, its policy asks
  for another provider; the custom provider covers that.
- Open: tiles are not cached by imgstow (the browser cache applies). There is no
  heat map, and no map in the details panel.
