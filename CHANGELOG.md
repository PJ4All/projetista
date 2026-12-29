# Changelog

## 0.12.0

### Added
- **Poles without a file** (Poles → *Draw on the map*): type a street, a neighbourhood or a city, and its poles appear on the map. Click along the way and the cable follows the streets, or goes straight. It stays exactly where it was drawn, holds the poles that were clicked, and is undone, saved and exported like the others. *Draw cable* also adds cables to a project opened from a KMZ.
- **Check the count of poles** (Poles → *Check*), so that nobody has to take the program's word for it:
  - **Pole by pole**: goes along the cables and opens **Street View on the street, turned to the pole**. Say if it is there, if there is none, if it is not of that cable, move it or add one that is missing, all from the keyboard.
  - **By lot**: check 30 poles and see how right the whole count is, with its margin.
  - **Against a count made by hand**: open the KMZ in which the poles were marked in Google Maps or Earth. It shows how many are the same, what is only in one of them, and puts what was missing into the project.
- The KMZ and the table say which poles were checked and carry the Street View link of each one.

### Changed
- In Poles, the list of long spans and stretches without poles is now called *Warnings*.

## 0.11.0

### Added
- **Homes**, a new section in the menu: how many homes there are, and how close together, for any city in Brazil.
  - By **neighbourhood, street or block**, adding up as many as you like; in any **area drawn on the map**, counted while you draw; and **along a network**: open its KMZ and see the homes within reach of the cable, and the homes per km. A KMZ with areas counts the homes inside them.
  - The map follows the list: neighbourhoods with their name and one outline, streets, or the blocks as IBGE drew them, with the homes of each written on it. What is chosen stands out and the rest fades. Apartment buildings are drawn where they stand, bigger the more flats they have; the other addresses, as a house or a shop, appear only when asked for.
  - **The newest count there is**: the homes with the power on, from the register the electricity distributors hand to ANEEL every year (now December 2025), with the ones that are off and the active businesses. It is a big file, fetched once for each distributor when you ask for it.
  - From the 2022 Census: houses, flats, shops, buildings under construction, and an estimate of the people and of the income.
  - To **Excel** (summary, neighbourhoods, streets and blocks) and to **KMZ** (blocks by concentration and, if you want, one point for each address).

### Changed
- The poles of a new distributor download several times faster.

## 0.10.0

### Added
- Four new sections in the menu: **DXF**, **Sheet**, **Batch** and **Company**. Each shows a preview that follows every change, before anything is saved.
- **Company**: name, logo, technical responsible, colour of the program and layer standard. It goes on KMZ files, PDF sheets, budgets (the name) and slides, and one file takes it, with the prices, to the whole team.
- **KMZ to DXF**: R12, in UTM, with layers, blocks with attributes and texts.
- **PDF sheet** to scale, A4 to A0, with UTM grid, legend, north arrow, scale bar and title block.
- **Batch**, many files at once: DWG/DXF to KMZ and KMZ to DXF, in one zip. On the command line, `projetista convert` and `projetista sheet`.
- **Larger text**, in *Settings*.
- A [site](https://pj4all.github.io/projetista/) with the downloads, in Portuguese and English.

### Changed
- **Faster with large files.** In the benchmark (`cargo bench`), a KMZ with 40,000 items and attribute tables opens in 0.2 s instead of 10 s, and a drawing with 60,000 objects is located in 0.4 s instead of 1.3 s.
- **Accessibility.** Menus, buttons and forms work from the keyboard and have names for screen readers, messages are announced, and texts have enough contrast in both themes. Every screen is checked with axe in the tests.
- The desktop app rebuilds in about 2 s after a change to the interface, instead of a minute and a half.
- Poles without cables no longer make the map open too far away.

### Fixed
- While developing, a new build no longer hides behind an old one: `cargo build` also builds the desktop app, `cargo run` takes the place of the one still open, and changes to `src/ui` show on reload.
- "-0 m" of cable without poles.

## 0.9.0

### Added
- **Splices, boxes and slack in the sum.** A box goes where a cable branches or joins another, where a reel ends, and where the file already has one (CEO, CTO, NAP, "caixa"...). Fusions are counted by the fibres of the cables that end there. The cable to buy has a percentage to spare and what is left at each box. Boxes go on the nearest pole of their cable.
- **Cables by number of fibres.** The app reads it from the name (*Backbone 72FO*) and it can be changed cable by cable, each with its price by metre.
- **Reference prices for everything**, each with its source, so there is a sum with one click. The percentage to spare is an assumption (5%): no rule was found that sets it.
- **Budget spreadsheet** (Excel) with formulas: budget, comparison of the projects, cables, poles, boxes and the assumptions with their sources.
- **Costs in Poles** too, in a tab of their own: the sum follows every change.
- Boxes and new poles on the map and in the KMZ, each in its folder.
- **Save a project** of the *Project* screen (Ctrl+S), open it again, or continue where you stopped. A saved project keeps its prices and opens on the screen it belongs to.

### Changed
- The prices have a tab of their own in *Project*.
- Ctrl+S in *Project* saves the project; before, it exported the KMZ.
- Kilometres are written the same way in *Poles* and *Project*.

## 0.8.0

### Added
- **Cheapest project.** An option in project mode: give the price of the cable by metre and the app looks for the way that costs the least, adding up the cable, putting it up, the fittings, the rent of the poles and new poles where there are none. Every project gets its cost, item by item, and the cheapest one is marked.
  - A pole with several of the cables is rented once: the distributors charge each company for one place by pole (Joint Resolution ANEEL/ANATEL 4/2014).
  - Reference prices come with the app, each with its source: average rent in Brazil (Anatel survey, 2026), Cemig, Neoenergia Elektro, the estimated cap of Law 15.570/2026, fittings and labour from a public tender, and new poles from SINAPI. All of them can be changed.

## 0.7.1

### Fixed
- In project mode, *Shortest* could have more cable than the original. It was made to be different from the original, and branches could only leave their cable where they were drawn. Now it is the least cable the app finds: a branch may leave its cable where that is closest, and it never has more cable than the original. Branches at a splice box of the file stay there when the points are kept.
- When nothing is shorter than the original, that project is called *Second shortest*.

## 0.7.0

### Added
- **Project mode.** Open a cables KMZ and the app draws three more projects for the same cables, each by different streets: *Shortest*, *More poles* (streets that already have poles) and *Other streets* (away from the original, for a second way). The ends of the cables and the places where they branch stay the same.
  - The four are compared side by side: cable, poles used and cable without poles, and cable by cable.
  - When the original is already the shortest, or the streets give no other way, the app says so.
  - The cables can be made to go through the points of the file, such as splice boxes.
  - Export one project with its poles, or all of them in one KMZ, each in its folder. *Edit in Poles* goes on with the one you choose.

### Fixed
- Opening *Poles* with the keyboard, or by dropping a file from another tool, left the map without its tools: clicks on poles and cables did nothing.
- On smaller windows the layers panel covered the *Poles* tools, and messages appeared over the side panel. Hints are now at the bottom of the map.
- Texts that were cut in the rules, *Tools* going over the edge of the side bar, repeated counts in the editor ("2 · 2 lines"), and sizes and numbers not written in Portuguese.
- The folder for items with no rule has a Portuguese name when the app is in Portuguese.

### Changed
- Plainer page backgrounds and headings.

## 0.6.0

### Poles, made anew
- **One step instead of five.** Open the cables KMZ and the whole project is worked out: poles, streets, cables and which poles each cable hangs from. What you change afterwards is worked out again at once.
- **Pull a cable through a pole.** With *Pull cable* (P), click a pole, or drag the cable onto it. The cable leaves its way where that is shortest, goes along the streets to the pole, and on to its end. Pull it through as many poles as you need.
- **Edit the poles:** move them, add the ones missing from the register, delete them, mark them as not to be used, and give them a name and a note. *Street View* opens in front of the pole.
- **Edit the cables:** name, colour, note, on the street or as drawn, or left out of the project, one by one or all those found by name.
- **Check** lists the long spans, the stretches without poles and those far from any street; a click shows each on the map.
- **Options:** longest span, farthest pole, how much cables share poles, and cables drawn on the street centre or from pole to pole.
- **Undo and redo** (Ctrl+Z, Ctrl+Y) for everything. **Save the project** (Ctrl+S) and open it again; the last one is kept, to continue where you stopped.
- **Export** the poles as a table for Excel too.

### Fixed
- **Cables are really centred on the street.** *Align* used to keep the distance each vertex had from the street, so nothing was centred, and moved only the vertices, so the cable cut corners and could jump to a crossing street. Now the whole route is matched to the streets and follows every curve. On drawings made over the real streets of Nova Serrana (MG), 97% of the cable is within 1 m of the centre of its street; it was 17% with *Align* and 37% with *Center*.
- **Poles no longer stand on houses or on the road.** The register places many poles a few metres off. Town poles within 25 m of a street go to its kerb, on their side; those in the country, or far from any street, stay where they are. The registered position is kept in the file, and this can be turned off.
- **The exported KMZ has the cables**, not only the poles, with length, number of poles and longest span.
- Cables inside a multi-geometry were ignored when loading.
- When the first street server does not answer, others are tried; if none does, the cables are hung as drawn and the app says so. Only the streets along the cables are asked for, so a backbone between two cities no longer asks for a whole region.
- When ANEEL cannot be reached, the poles come from the tables already fetched to the computer.
- Errors of the Poles tool are explained in the language of the interface.

### Changed
- A quieter look across the app: solid panels that can be read over the map, one flat accent colour, and no glow.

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
