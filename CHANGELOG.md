# Changelog

## 0.5.3

### Added
- **Poles: choose the cities.** When the cables pass through more than one city, the *Cables* step lists them with their number of poles. Untick a city and its poles are left out, and the cables are cut at its limits; for example, keep the poles of Nova Serrana and leave out those of Divinópolis along a backbone that crosses both. *All* brings everything back. The city names and limits come from IBGE and are kept in the cache.
- **Poles: aligning is optional, cable by cable.** In the *Align* step, a click on a cable keeps it as drawn (blue), for stretches through hills or woods where there is no street to follow; another click aligns it again. *All as drawn* and *Align all* switch every cable, and *Center* keeps the choices. *Keep as drawn (do not align)* skips the alignment altogether.

## 0.5.2

### Added
- **Each cable is followed pole by pole.** The used poles are the chain that goes with the cable from end to end, on one side of the street, even when the cable is drawn metres away from them. Link a wire to a pole to choose the side.
- **Poles from the BDGD, with no extra file.** Load the cables KMZ and Projetista finds the municipalities the cables cross and the distributor that serves them, from the ANEEL map of distributors. It reads only the pole table of that distributor's BDGD (about 170 MB, once; then kept in the cache folder), and keeps the poles in the cables' area. Tested with Cemig (Itaúna, MG) and EDP SP (São José dos Campos, SP).
- **Native DWG reader**, written in Rust: AutoCAD R13 to 2018 and later open with nothing else to install. It reads geometry, layers, blocks and attributes (dynamic blocks by their original name), texts, units and the geographic location.
- **Search on the map** (Ctrl+F): objects of the drawing by name or attribute, coordinates and addresses.
- **Measure** distances and areas on the map (M).
- **Right click** on the map copies the coordinates of the spot as lat/lon or UTM.
- **Layers panel:** show one layer alone, show or hide all, and filter by name.
- **Stray objects:** when a few objects are far from the drawing, the map ignores them when zooming, and one click leaves them out of the KMZ.
- *Where is this project?* also takes coordinates (lat, long, DMS or UTM), not only an address.
- **Undo** (Ctrl+Z) while adjusting the position.
- Keyboard shortcuts to open, save, zoom and switch tools, listed in Settings. The desktop app lists the recent files.

### Fixed
- **DWG files no longer ask for the ODA File Converter.** They are read by Projetista itself.
- **Zooming in to the streets** no longer shows grey "Map data not yet available" squares: the photo of a farther zoom is enlarged until a sharper one arrives, or for good where there is none.
- **Zooming in fast** no longer leaves the street names of the old zoom across the screen as giant blurred letters, and the new ones arrive sooner. The light map stays sharp at street level.
- **Transparency no longer slows the app down.** The panels keep the glass look without blurring the map again for every frame.
- **Adjusting the position** of large drawings is fluid, follows the pointer exactly, and no longer stops when the pointer crosses an object.
- Showing, hiding or restyling a layer no longer rebuilds the whole drawing. Folders hidden in the KMZ editor disappear from the map at once.
- **DXF:** old-style polylines no longer start at 0,0; arcs inside polylines, splines, ellipses and mirrored objects are drawn right; paper space and invisible objects are left out.
- **Quantity takeoff:** drawings in UTM metres that declare millimetres are measured in metres.

### Changed
- **Poles:** the UTM zone used to measure the cables is worked out from where they are; the field is gone.
- The base-map switch moved to the bottom-right corner, above the coordinates.

## 0.5.1

### Changed
- **Fewer questions.** When a drawing has UTM coordinates but no zone, and your computer's time zone spans several UTM zones, Projetista now places it in the most likely zone (the one with the big cities) instead of asking. The result is marked low confidence, and *Wrong place?* lists the other zones.
- **Points spreadsheet → KMZ:** the UTM zone and hemisphere are worked out automatically, the same way; you can still type them.
- **Coordinate converter:** an easting and northing typed without a zone (`333400 7394600`) are converted, with the zone worked out automatically.
- Releases are made automatically when the version number changes on `main`.

## 0.5.0

### Added
- **Desktop app** for Windows, macOS and Linux, built with Tauri.
  - Its own window: no browser tab, no console window, no local server.
  - Native *Open* and *Save* dialogs, which remember the last folder. After saving, *Show in folder* opens it in Explorer, Finder or the file manager.
  - Files dropped on the window open in the right tool.
  - Files are read straight from disk instead of being copied through the page, so large drawings open faster.
  - Installers: NSIS and MSI for Windows, DMG for macOS (Apple silicon and Intel), DEB and AppImage for Linux.
- Settings: **Transparency** (frosted-glass panels on or off).
- A button to hide the tool panel and see the whole map.

### Changed
- **A new, modern look.**
  - A side bar with icons, and the tool panel floating over a full-window map.
  - Rounded, frosted-glass panels with soft shadows, and a warm orange gradient for the main actions.
  - The Inter typeface, with JetBrains Mono for coordinates; Lucide icons throughout.
  - Pill-shaped base-map switch, segmented controls and switches; smooth transitions that respect *reduce motion*.
  - Light and dark themes; the default for new users follows the computer. A theme chosen in 0.4 is kept (*Paper* is now *Light*, *Blueprint* is *Dark*).
  - The drawing summary is shown as rounded tiles.
- *Zoom to data* keeps the drawing clear of the floating panel.
- The command-line program is now published as `projetista-cli-…`; `projetista ui` still opens the interface in a browser.
- The project is a Cargo workspace: the `projetista` library and command line, and the `app` crate.

### Fixed
- In the browser version, the page could stay blank while loading, now and then, because one of its files never arrived. The small built-in web server was replaced: each request gets its own connection and its files are sent in parallel.

### Security
- The browser version's local server now answers only its own page. Other web sites cannot call it, even by pointing a domain name at 127.0.0.1.

## 0.4.0

### Added
- **Settings**, behind a gear in the top bar. Changes apply at once and are remembered.
  - General: language, theme and density.
  - Map: default base map, label size, cursor coordinates and their format (decimal degrees or DMS).
  - Drawings: default datum, online address search, exporting texts and the adjustment step.
  - Privacy & data: turn recent locations off, clear them, or reset every setting.
  - About: version, license and privacy notes.
- **Title-block summary** of each converted drawing: file, datum, UTM zone, units, confidence and centre.

### Changed
- **A visual identity of its own, taken from technical drawings.**
  - Ink navy on drafting paper, with one signal-orange accent.
  - A light *Paper* theme and a dark *Blueprint* theme.
  - Condensed upper-case labels and monospace coordinates.
  - Sheet numbers, section markers, a faint drawing grid, and square controls.
  - Map controls, the layers panel and the coordinate readout follow the theme.
- The cursor readout is written the way drawings write coordinates: `E 333 354.9  N 7 394 554.3  23S`.
- The language switch and the info icon moved from the top bar into *Settings*.
- Language and base-map choices saved by 0.3 are carried over.

## 0.3.1

### Changed
- **Professional, map-first interface.** The map fills the window and the tools sit in a side panel, like a GIS application. The look is neutral and compact, with a top bar, no gradients and no emojis.
- **Base maps like the ones used every day:**
  - satellite imagery with road and place names (default, like Google Earth);
  - a street map, a light grey map and terrain.
  The choice is remembered. All are from Esri's public services and need no key.
- **Map viewer:**
  - cursor coordinates in latitude/longitude and UTM;
  - a *Zoom to data* button;
  - a collapsible *Layers* panel whose symbols show lines, areas and points;
  - attribute-table popups;
  - Google Earth-style labels;
  - labelled UTM-zone pins when the location must be chosen.

## 0.3.0

First public release, under GPL-3.0-or-later.

### Added
- **Automatic location** of drawings without coordinates. In order, it uses:
  - AutoCAD `GEODATA`;
  - datum, zone, central meridian and EPSG written in the drawing;
  - E/N and lat/lon labels or block attributes, as control points;
  - addresses and postal codes in the drawing or the file name;
  - recent projects and the computer's time zone.
  It asks the user only when all of these fail. A *"How it was located"* report shows every attempt.
- **Interactive adjustment** of the converted drawing on the map: drag, arrow-key nudges, rotation, scale and point matching.
- **KMZ editor and viewer**:
  - recolour, rename and hide folders;
  - icons, line widths, fill opacity and label fields;
  - a legend image packed into the KMZ;
  - Douglas–Peucker simplification, coordinate precision, field and description removal;
  - before/after statistics.
- **Built-in map viewer** after every tool, with streets/satellite backgrounds, a legend and folder toggles.
- **English and Brazilian Portuguese** interface, switchable at any time.
- Drop a file anywhere in the window and it opens in the right tool.
- Address autocomplete.
- A Quit button.
- A status badge for the DWG converter, and automatic detection of ODA File Converter install folders.
- `edit-kmz` command. `--offline` option for `cad-to-kmz`.
- Leaflet is bundled, so the viewer works without a CDN.

### Changed
- Code, commands, rules files and documentation are in English. Older Portuguese rules files are still accepted.
- The KMZ reader now resolves `Style`, `StyleMap` and inline styles, keeps nested folders and reads the geometry of lines and polygons with holes.
- The presentation placeholder `{{total_items}}` replaces `{{total_itens}}`; the old name still works.

## 0.2.0
- SAD69 and Córrego Alegre datums.
- Graphical interface in the browser.

## 0.1.0
- DWG/DXF → KMZ with georeferencing by address, the rules mapper, PowerPoint generation, and everyday tools.
