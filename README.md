# Projetista

**Everyday tools for network designers**: power, telecom, water and gas.
It turns CAD drawings into KMZ files that land in the right place, and lets you edit and colour KMZ files.
It also builds PowerPoint presentations from spreadsheets.
**[Site and downloads](https://pj4all.github.io/projetista/)** (português · [English](https://pj4all.github.io/projetista/en/))

Everything runs on your own computer, in a **native desktop app** for Windows, macOS and Linux.
The map fills the window (satellite imagery with street names by default, plus street, light and terrain maps), and the tools float over it in rounded, frosted-glass panels.
There is a light and a dark theme, and by default it follows your computer.
You do not need to know the command line.

![CAD to KMZ, located automatically](docs/screenshots/cad-located.jpg)

> *Projetista* is the Brazilian Portuguese word for "designer/draftsperson". The interface speaks **English and Brazilian Portuguese**; choose the language in *Settings*.

## Why

Anyone who has exported a CAD drawing to Google Earth knows the problem: the network **ends up in the ocean**.
It happens because the drawing has no coordinates, the wrong UTM zone, the wrong hemisphere, or an old datum.
Projetista works out where the drawing belongs on its own, and asks you only when nothing else works.

## Features

| Tool | What it does |
|---|---|
| **CAD → KMZ** | DWG/DXF to KMZ. Layers become folders. Blocks, attributes, texts, lengths and areas become fields. **Automatic georeferencing** (below). Preview on a map, then **move, rotate, scale or match points** before you download. |
| **KMZ Editor & Viewer** | Open any KMZ/KML. Recolour, rename, hide folders, change icons and line widths, pick the label field and **add a legend image**. You can also **simplify geometry** and trim coordinate precision, or drop fields to shrink the file. Changes preview live on the map. |
| **Rules Mapper** | Sort and colour KMZ items into folders with conditions such as *layer = POLES and STATE in (bad, critical)*. You can match on fields, folder, name or table. |
| **Poles** | Open the cables KMZ and everything is worked out at once: the poles come from the distributor's BDGD (ANEEL), the cables go to the centre of the streets they follow, and each one is hung on its poles. Then **pull a cable through a pole** (click or drag) and it goes round by the streets and on to its end. Move, add, name or rule out poles; keep cables as drawn; keep only some cities; see long spans and stretches without poles. Undo and redo everything, see what it costs as you change it, save the project, and export the cables and poles to KMZ, or the poles to a table. **Check the count** pole by pole beside Street View, by a sample of 30 drawn by lot, or against the KMZ where you marked the poles by hand. No KMZ? Type a street, neighbourhood or city and **draw the cables on the map**, over its poles. |
| **Project** | Open the cables KMZ and get **three more projects for the same cables, each by different streets**: the shortest, the one with the most poles already in place, and one that stays away from the original (a second way, for redundancy). They are compared by cable length, poles and stretches without poles. It also looks for **the cheapest way**, adding up cable with its slack, splice boxes, fusions, fittings, new poles and pole rent, from reference prices you can change, and writes the **budget to Excel**. Save it and continue later. Export one, export all in one KMZ, or go on with one in *Poles*. |
| **Homes** | **Count the homes** of any city in Brazil: by neighbourhood, street or block, inside an area drawn on the map, or along the cables of a KMZ (homes within reach, homes per km). Starts from the addresses of the 2022 Census (IBGE), on the official outline of each block, and can be brought to the newest year with the homes that have the power on (ANEEL, now December 2025). Shows how concentrated they are, houses and flats, businesses, and an estimate of people and income. Exports to Excel and KMZ. |
| **DXF** | KMZ back to CAD: a **DXF in UTM** with layers, blocks with attributes and texts. Takes a file, or what is open in the editor or in CAD. |
| **Sheet** | A **PDF sheet to scale**, A4 to A0, with UTM grid, legend, north arrow and title block. |
| **Batch** | Drop several files; drawings become KMZ and KMZ files become DXF, in one zip. What could not be converted says why. |
| **Company** | Name, logo, technical responsible, colour of the program and **layer standard** (folders named `POSTE*` always get the same name, colour, icon and width). Saved to one file, prices included, that colleagues open once. In slides, use `{{_company}}`, `{{_responsible}}` and `{{_contact}}`. |
| **Presentations** | Put `{{placeholders}}` in a PowerPoint template and fill it from CSV/JSON. You get one file per row, or one file with a repeated slide. |
| **Tools** | Coordinate converter (SIRGAS 2000 ⇄ SAD69 ⇄ Córrego Alegre, lat/lon ⇄ UTM, EPSG codes), address → coordinates, quantity takeoff (length per layer, areas, block counts → Excel CSV), and points spreadsheet → KMZ. |

**DXF**, **Sheet**, **Batch** and **Company** show a live preview beside the options: the drawing on the map with its UTM coordinates, or the sheet exactly as the PDF will be.

![Homes of a neighbourhood, with the density of each block](docs/screenshots/homes.jpg)

| Sheet, with its preview | Batch |
|---|---|
| ![PDF sheet](docs/screenshots/sheet.jpg) | ![Many files at once](docs/screenshots/batch.jpg) |

| DXF | Company |
|---|---|
| ![KMZ to DXF](docs/screenshots/dxf.jpg) | ![Company](docs/screenshots/company.jpg) |

### Automatic georeferencing

When you drop a drawing, Projetista tries these sources in order. It stops at the first one it can trust.

1. **Your input**, if you gave any: an address, a point clicked on the map, or a UTM zone.
2. **Coordinates already in degrees.**
3. **AutoCAD geolocation** stored in the file (the `GEODATA` object, with its EPSG or coordinate system).
4. **Text in the drawing:**
   - datum names (`SIRGAS 2000`, `SAD 69`, `Córrego Alegre`);
   - `Fuso 23S`, `Zone 22`, `MC -45°`, `EPSG:31983`;
   - coordinate labels such as `E=333.400,00 N=7.394.600,00`, and lat/lon in DMS. These are used as **control points**: one label fixes the position, two or more also fix rotation and scale;
   - E/N block attributes on survey marks;
   - street addresses and Brazilian postal codes (CEP), which are geocoded.
5. **The file name**, e.g. `Network_Rua_Augusta_SP.dxf`.
6. **Your recent projects** and your computer's **time zone**, used to choose between possible UTM zones.
7. Only then does it **ask**: type the address, or click the map. Purple markers show where the drawing would fall in each candidate UTM zone.

The panel *"How it was located"* shows every attempt. If the place is slightly off, click **Adjust position**:

- drag the drawing, or nudge it with the arrow keys;
- rotate or scale it;
- or use **Match points**: click a vertex of the drawing, then click where it really is. One pair moves the drawing; two or more pairs also fix rotation and scale.

![Adjusting the position](docs/screenshots/cad-adjust.jpg)

| KMZ editor | Rules mapper |
|---|---|
| ![KMZ editor](docs/screenshots/editor.jpg) | ![Rules mapper](docs/screenshots/mapper.jpg) |

### Settings

The gear at the bottom of the side bar opens *Settings*. Changes apply at once and are kept on your computer.

| Section | Options |
|---|---|
| **General** | language (system, English, Português), theme (light, dark or follow the system), density (comfortable or compact), larger text, transparency of the panels |
| **Map** | default base map, label size, cursor coordinates on/off, lat/lon in decimal degrees or degrees-minutes-seconds |
| **Drawings** | default datum, searching addresses online, exporting texts, adjustment step. The CAD options can still override them for one drawing. |
| **Privacy & data** | remember recent locations on/off, clear the saved locations, reset all settings |

| Settings | Dark theme |
|---|---|
| ![Settings](docs/screenshots/settings.jpg) | ![Dark theme](docs/screenshots/dark.jpg) |

## Install

### Download the desktop app (recommended)

Installers are attached to each [release](https://github.com/PJ4All/projetista/releases):

| System | File |
|---|---|
| Windows 10/11 | `Projetista_…_x64-setup.exe` (or the `.msi`) |
| macOS, Apple silicon | `Projetista_…_aarch64.dmg` |
| macOS, Intel | `Projetista_…_x64.dmg` |
| Linux | `Projetista_…_amd64.deb` or `Projetista_…_amd64.AppImage` |

Projetista opens in its own window, with native *Open* and *Save* dialogs; you can also drop files on the window.
There is no browser tab and no console window.

The installers are not yet code-signed, so the first launch shows a warning:

- **Windows:** in the *Windows protected your PC* box, click *More info*, then *Run anyway*.
- **macOS:** right-click the app in *Applications* and choose *Open*, or allow it in *System Settings → Privacy & Security*.

The Windows app uses Microsoft Edge WebView2, which is part of Windows 10 and 11; the installer adds it if it is missing.

### Command-line program

The same release has a single-file command-line program (`projetista-cli-…`) for scripts and batch work.
Run it without arguments to open the interface in your browser instead of a window.

### Build from source

You need [Rust](https://rustup.rs) 1.88 or newer (1.94 for the desktop app).

```sh
git clone https://github.com/PJ4All/projetista
cd projetista
cargo build --release -p projetista
./target/release/projetista        # command line; opens the interface in a browser
```

The desktop app is built with [Tauri](https://tauri.app). On Linux, install the WebKitGTK libraries first
(`sudo apt install libwebkit2gtk-4.1-dev libgtk-3-dev librsvg2-dev` on Debian/Ubuntu).

```sh
cargo run --release -p projetista-app                 # run the desktop app
cd app && npx @tauri-apps/cli@^2 build                # build installers for this system
```

### Opening DWG files

Projetista reads **DWG natively**, from R13 to 2018 and later (AC1012 to AC1032). There is nothing else to install. It reads the model space: lines, polylines, arcs, circles, ellipses, splines, points, texts, blocks with their attributes, layers, units and the geographic location.

3D solids, hatches, dimensions and tables are skipped, as they are in DXF files. Drawings with a password cannot be opened.

If a file cannot be read natively and you have **ODA File Converter** or **LibreDWG** `dwg2dxf` installed, Projetista tries it as a last resort. Set `ODA_CONVERTER` if it is not in its default folder.

## Using the command line

Every tool is also available from the command line, for scripts and batch work:

```sh
projetista                                   # graphical interface (same as `projetista ui`)
projetista cad-to-kmz drawing.dxf            # automatic location
projetista cad-to-kmz drawing.dwg --address "Av. Paulista 1000, São Paulo"
projetista cad-to-kmz drawing.dxf --zone 23 --south --datum sad69
projetista cad-to-kmz drawing.dxf --latlon "-23.55,-46.63" --local --layers POLES,LV_NETWORK
projetista edit-kmz network.kmz -e edits.json
projetista map network.kmz -r rules.json
projetista convert *.dwg network.kmz -o out/ --company company.json   # many files, both ways
projetista sheet network.kmz --paper A1 --scale 1000 --company company.json --pt
projetista slides -t template.pptx -d poles.csv --repeat-slide 2 -o poles.pptx
projetista slides -t proposal.pptx -d clients.csv --name "Proposal_{{client}}.pptx" -o proposals/
projetista coord 333400 7394600 23S --datum sad69
projetista coord -23.55,-46.63
projetista geocode "Rua Augusta 500, São Paulo"
projetista takeoff drawing.dxf -o takeoff.csv
projetista csv-to-kmz poles.csv --columns E,N --zone 23 --name ID --group-by STATE
```

Run `projetista <command> --help` for every option. The [`examples/`](examples) folder has files to try.

### Rules file (`map`)

```json
{
  "first_match": true,
  "keep_unmatched": true,
  "rules": [
    { "name": "Critical poles", "color": "#E53935", "label": "ID",
      "if": { "all": [ { "field": "layer", "equals": "POLES" },
                       { "any": [ { "field": "STATE", "in": ["bad", "critical"] },
                                  { "field": "HEIGHT", "lt": 10 } ] } ] } },
    { "name": "Network", "color": "#1E88E5", "if": { "field": "layer", "contains": "NETWORK" } }
  ]
}
```

- **Operators:** `equals`, `not_equals`, `in`, `not_in`, `contains`, `starts_with`, `gt`, `lt`, `gte`, `lte`, `empty`, `regex`.
- **Combining conditions:** `all`, `any` and `not`.
- **Special fields:** `_name`, `_folder` (the innermost folder), `_path` (the full folder path), `_table` (the KML schema) and `_description`.
- **Matching rules:** text comparison ignores case, and numbers are compared as numbers (`10,5` works too). Rule files written with the older Portuguese keys (`regras`, `se`, `igual`…) are still accepted.

### Edits file (`edit-kmz`)

```json
{
  "name": "Network extension",
  "groups": {
    "POLES":      { "rename": "Poles", "color": "#E53935", "icon": "circle", "label_field": "ID", "show_labels": true },
    "LV_NETWORK": { "color": "#1E88E5", "width": 3 },
    "LOTS":       { "fill_opacity": 0.25 },
    "GRID":       { "hidden": true }
  },
  "simplify_m": 0.5,
  "decimals": 7,
  "drop_fields": ["cad_type"],
  "drop_descriptions": false
}
```

Group keys are folder paths joined with ` / ` (e.g. `"Network / Poles"`).
Icons: `circle`, `square`, `dot`, `triangle`, `star`, `target`, `flag`, `pushpin`, `electric`, `cross`.
The legend image is made in the graphical editor.

### Presentation templates

- Write `{{column}}` anywhere in the slides; column names are case-insensitive.
- `{{_n}}` is the row number, and `{{total_items}}` is the number of rows.
- With `--repeat-slide N`, slide *N* is duplicated once per row, and the other slides are filled from the first row.

## Datums

| Datum | Ellipsoid | Shift to SIRGAS 2000 (m) | UTM EPSG (south) |
|---|---|---|---|
| SIRGAS 2000 (≈ WGS 84) | GRS80 | — | 31977–31985 (WGS 84: 327xx) |
| SAD69 | GRS67 | ΔX −67.35, ΔY +3.88, ΔZ −38.22 | 29177–29185 (older: 29187–29195) |
| Córrego Alegre | Hayford 1924 | ΔX −205.57, ΔY +168.77, ΔZ −4.12 | 22521–22525 |

The shifts are IBGE's official three-parameter translations. Accuracy is about 1–5 m, which is fine for network design but **not for cadastral surveying**.

## Privacy

Your files never leave your machine: the desktop app reads them directly, and the command-line program's browser interface talks only to a local server on `127.0.0.1`. The internet is used only for:

- **address searches**, through [OpenStreetMap Nominatim](https://nominatim.org). Projetista sends one request per second at most, following its [usage policy](https://operations.osmfoundation.org/policies/nominatim/). You can turn off searching for addresses found in drawings in *Settings*, in the CAD *Options*, or with `--offline`;
- **poles**: the map of distributors and the pole table of the distributor's BDGD, from ANEEL (kept in the cache after the first time); the city names and limits, from [IBGE](https://servicodados.ibge.gov.br/api/docs); and the streets the cables are aligned to, from OpenStreetMap (public Overpass servers, or your own in `PROJETISTA_OVERPASS`). The last Poles project is kept on your computer so you can go on with it;
- **homes**: the addresses and the blocks of the city and the totals by census sector, from IBGE, kept in the cache after the first time (about 25 MB for the first city, then only its own files). The newest count comes from the BDGD, like the poles, and only when you ask for it: the customers of the whole distributor (from 9 MB to more than 1.5 GB), of which only the count at each pole is kept. To know the cities and the distributor, a box around them is sent to ANEEL's map, as in *Poles*;
- **map backgrounds**, from Esri's public map services (satellite imagery with road and place labels, street map, light grey map, terrain). Without internet the drawing is still shown, without the background.

Recent project locations are remembered on your computer only, to help place the next drawing. You can turn this off, or clear them, in *Settings → Privacy & data*.

## Project layout

```
app/           desktop app (Tauri): native window, Open/Save dialogs, installers
src/
  lib.rs       library used by the command line and the desktop app
  main.rs      command line
  ui.rs        the interface's API (in-process for the app, local web server for the browser)
  ui/          interface (HTML/CSS/JS, EN + PT-BR texts, Leaflet, Inter and JetBrains Mono fonts, Lucide icons)
  cad.rs       opens drawings; DXF reader, AutoCAD GEODATA
  dwg/         native DWG reader (R13 to 2018+)
  curves.rs    arcs, bulges, splines and object coordinates, for both readers
  locate.rs    automatic location pipeline
  georef.rs    transforms, address search, fitting a drawing to a reference
  geo.rs       UTM, datums, EPSG, similarity fit, Douglas–Peucker
  kmz.rs       KMZ/KML model: styles, folders, geometry, edits, legend, GeoJSON
  kml.rs       colours and KMZ packing
  mapper.rs    rules engine
  pptx.rs      PowerPoint templating
  pole_project.rs, route_project.rs, streets/   poles, streets and alternative routes
  route_cost.rs  cost of a project: cable, boxes, fusions, poles and rent
  homes/       homes counted from the addresses of the Census
  xlsx.rs      Excel workbooks
  ops.rs       shared operations (CAD → KML, takeoff, points, coordinates)
tests/e2e/     browser test of the interface (Playwright)
```

## Contributing

Bug reports, ideas and pull requests are welcome. See [CONTRIBUTING.md](CONTRIBUTING.md).
Sample drawings that are placed in the wrong spot are especially useful; please remove anything confidential first.

## License

Projetista is free software. It is released under the **GNU General Public License v3.0 or later**; see [LICENSE](LICENSE).
You may use, study, share and modify it. If you distribute a modified version, you must share its source code under the same license.
Third-party components and their licenses are listed in [THIRD_PARTY_NOTICES.md](THIRD_PARTY_NOTICES.md).

Address data © OpenStreetMap contributors. Map tiles and imagery © Esri and its partners.
