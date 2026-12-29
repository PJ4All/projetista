// SPDX-License-Identifier: GPL-3.0-or-later
//! What the Poles tool hands over: a KMZ with the cables and the poles, or a table of the poles.

use crate::geo::{self, Datum};
use crate::kmz::{self, Doc, Geom, ICONS, Placemark, Style};
use serde::Deserialize;
use std::collections::BTreeMap;

/// KML colours are `aabbggrr`.
const USED_COLOR: &str = "ff4ac216";
const UNUSED_COLOR: &str = "ff9e9e9e";
const CABLE_COLOR: &str = "ff1f6af2";
const DRAWN_COLOR: &str = "ffb0a89c";

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default)]
pub struct OutCable {
    pub name: String,
    pub coords: Vec<(f64, f64)>,
    /// The line of the file it came from, when it is asked for.
    pub drawn: Option<Vec<(f64, f64)>>,
    pub note: String,
    pub poles: usize,
    pub longest_m: f64,
    pub color: Option<String>,
    /// The folder it goes in, when several projects share a file.
    pub folder: Option<String>,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default)]
pub struct OutPole {
    pub id: String,
    pub name: String,
    pub lon: f64,
    pub lat: f64,
    pub used: bool,
    pub city: String,
    pub note: String,
    /// The names of the cables that hang from it.
    pub cables: Vec<String>,
    /// Where the distributor's register puts it, when that is not where it is drawn.
    pub registered: Option<(f64, f64)>,
    /// Someone looked at it and it is there.
    pub checked: bool,
    /// Its place in Street View.
    pub view: String,
}

/// Any other place that goes in the file, such as a splice box or a new pole.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default)]
pub struct OutPoint {
    pub name: String,
    pub at: (f64, f64),
    pub folder: String,
    /// As in `#facc15`.
    pub color: String,
    pub fields: Vec<(String, String)>,
}

impl OutPole {
    fn label(&self) -> &str {
        if self.name.is_empty() {
            &self.id
        } else {
            &self.name
        }
    }
    fn moved_m(&self) -> Option<f64> {
        self.registered
            .map(|(lon, lat)| geo::distance(self.lat, self.lon, lat, lon))
    }
}

fn pick(pt: bool, portuguese: &str, english: &str) -> String {
    if pt { portuguese } else { english }.to_string()
}

/// Folders: cables, used poles, the other points, unused poles and the cables as drawn; empty ones
/// are left out.
pub fn document(
    title: &str,
    cables: &[OutCable],
    poles: &[OutPole],
    points: &[OutPoint],
    pt: bool,
) -> Doc {
    let say = |portuguese: &str, english: &str| pick(pt, portuguese, english);
    let (lines, used, unused, drawn) = (
        say("Cabos", "Cables"),
        say("Postes usados", "Used poles"),
        say("Postes sem fio", "Unused poles"),
        say("Cabos como desenhados", "Cables as drawn"),
    );
    let mut doc = Doc {
        name: title.to_string(),
        ..Default::default()
    };
    let line =
        |name: &str, group: &str, coords: &[(f64, f64)], color: &str, width: f64| Placemark {
            name: name.to_string(),
            description: String::new(),
            group: group.to_string(),
            fields: BTreeMap::new(),
            style: Style {
                line_color: Some(color.to_string()),
                width: Some(width),
                ..Default::default()
            },
            geom: Geom::Line(coords.to_vec()),
        };
    for cable in cables.iter().filter(|cable| cable.coords.len() > 1) {
        let color = cable.color.as_deref().map(crate::kml::to_kml_color);
        let mut placemark = line(
            &cable.name,
            cable.folder.as_deref().unwrap_or(&lines),
            &cable.coords,
            color.as_deref().unwrap_or(CABLE_COLOR),
            3.0,
        );
        let fields = &mut placemark.fields;
        fields.insert(
            say("Comprimento (m)", "Length (m)"),
            format!("{:.1}", geo::ground_length(&cable.coords)),
        );
        if cable.poles > 0 {
            fields.insert(say("Postes", "Poles"), cable.poles.to_string());
            fields.insert(
                say("Maior vão (m)", "Longest span (m)"),
                format!("{:.1}", cable.longest_m),
            );
        }
        if !cable.note.is_empty() {
            fields.insert(say("Observação", "Note"), cable.note.clone());
        }
        doc.placemarks.push(placemark);
    }
    for wanted in [true, false] {
        for pole in poles.iter().filter(|pole| pole.used == wanted) {
            let mut fields = BTreeMap::new();
            fields.insert(say("Código", "Code"), pole.id.clone());
            if !pole.city.is_empty() {
                fields.insert(say("Cidade", "City"), pole.city.clone());
            }
            if !pole.cables.is_empty() {
                fields.insert(say("Cabos", "Cables"), pole.cables.join(", "));
            }
            if pole.checked {
                fields.insert(say("Conferido", "Checked"), say("Sim", "Yes"));
            }
            if !pole.view.is_empty() {
                fields.insert("Street View".into(), pole.view.clone());
            }
            if !pole.note.is_empty() {
                fields.insert(say("Observação", "Note"), pole.note.clone());
            }
            if let (Some((lon, lat)), Some(moved)) = (pole.registered, pole.moved_m()) {
                fields.insert(
                    say("Posição no cadastro", "Registered position"),
                    format!("{lat:.7}, {lon:.7} ({moved:.1} m)"),
                );
            }
            doc.placemarks.push(Placemark {
                name: pole.label().to_string(),
                description: String::new(),
                group: if wanted { &used } else { &unused }.clone(),
                fields,
                style: Style {
                    icon_color: Some(if wanted { USED_COLOR } else { UNUSED_COLOR }.to_string()),
                    icon_href: Some(ICONS[0].1.to_string()),
                    icon_scale: Some(if wanted { 0.8 } else { 0.5 }),
                    label_scale: Some(if wanted { 0.7 } else { 0.0 }),
                    ..Default::default()
                },
                geom: Geom::Point((pole.lon, pole.lat)),
            });
        }
    }
    for point in points {
        doc.placemarks.push(Placemark {
            name: point.name.clone(),
            description: String::new(),
            group: point.folder.clone(),
            fields: point.fields.iter().cloned().collect(),
            style: Style {
                icon_color: Some(crate::kml::to_kml_color(&point.color)),
                icon_href: Some(ICONS[1].1.to_string()),
                icon_scale: Some(0.9),
                label_scale: Some(0.7),
                ..Default::default()
            },
            geom: Geom::Point(point.at),
        });
    }
    for cable in cables {
        if let Some(coords) = &cable.drawn {
            doc.placemarks
                .push(line(&cable.name, &drawn, coords, DRAWN_COLOR, 1.5));
        }
    }
    let mut folders: Vec<String> = Vec::new();
    for folder in cables.iter().filter_map(|cable| cable.folder.clone()) {
        if !folders.contains(&folder) {
            folders.push(folder);
        }
    }
    folders.extend([lines, used]);
    for point in points {
        if !folders.contains(&point.folder) {
            folders.push(point.folder.clone());
        }
    }
    folders.extend([unused, drawn]);
    doc.groups = folders
        .into_iter()
        .filter(|group| doc.placemarks.iter().any(|pm| pm.group == *group))
        .collect();
    doc
}

pub fn kmz(
    title: &str,
    cables: &[OutCable],
    poles: &[OutPole],
    points: &[OutPoint],
    pt: bool,
) -> anyhow::Result<Vec<u8>> {
    kmz::to_kmz(&document(title, cables, poles, points, pt), 7, None)
}

/// The poles as a table that opens in Excel: `;` between cells, and commas in Portuguese numbers.
pub fn table(poles: &[OutPole], pt: bool) -> Vec<u8> {
    let number = |value: f64, digits: usize| {
        let text = format!("{value:.digits$}");
        if pt { text.replace('.', ",") } else { text }
    };
    let cell = |text: &str| {
        // A leading = + - @ would run as a formula.
        let text = if text.starts_with(['=', '+', '-', '@', '\t', '\r']) {
            format!("'{text}")
        } else {
            text.to_string()
        };
        if text.contains(['"', ';', '\n', '\r']) {
            format!("\"{}\"", text.replace('"', "\"\""))
        } else {
            text
        }
    };
    let mut out = String::from("\u{feff}");
    out += &pick(
        pt,
        "Código;Nome;Usado;Cabos;Cidade;Latitude;Longitude;Este;Norte;Fuso;Ajuste (m);Conferido;Street View;Observação",
        "Code;Name;Used;Cables;City;Latitude;Longitude;Easting;Northing;Zone;Moved (m);Checked;Street View;Note",
    );
    out += "\r\n";
    for pole in poles {
        let (zone, south) = (geo::zone_of(pole.lon), pole.lat < 0.0);
        let (east, north) = geo::sirgas_to_utm(pole.lat, pole.lon, zone, south, Datum::default());
        let row = [
            cell(&pole.id),
            cell(&pole.name),
            pick(
                pt,
                if pole.used { "Sim" } else { "Não" },
                if pole.used { "Yes" } else { "No" },
            ),
            cell(&pole.cables.join(", ")),
            cell(&pole.city),
            number(pole.lat, 7),
            number(pole.lon, 7),
            number(east, 2),
            number(north, 2),
            format!("{zone}{}", if south { "S" } else { "N" }),
            pole.moved_m().map(|m| number(m, 1)).unwrap_or_default(),
            match pole.checked {
                true => pick(pt, "Sim", "Yes"),
                false => String::new(),
            },
            cell(&pole.view),
            cell(&pole.note),
        ];
        out += &row.join(";");
        out += "\r\n";
    }
    out.into_bytes()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fixture() -> (Vec<OutCable>, Vec<OutPole>) {
        let cable = OutCable {
            name: "Backbone".into(),
            coords: vec![(-44.98, -19.87), (-44.97, -19.87)],
            drawn: Some(vec![(-44.98, -19.8701), (-44.97, -19.8701)]),
            poles: 2,
            longest_m: 38.0,
            ..Default::default()
        };
        let pole = |id: &str, used| OutPole {
            id: id.into(),
            lon: -44.975,
            lat: -19.87,
            used,
            cables: if used {
                vec!["Backbone".into()]
            } else {
                vec![]
            },
            ..Default::default()
        };
        let mut first = pole("P1", true);
        first.registered = Some((-44.975, -19.8701));
        first.checked = true;
        first.view = "https://maps/1".into();
        (vec![cable], vec![first, pole("P2", false)])
    }

    #[test]
    fn the_kmz_has_the_cables_and_the_poles() {
        let (cables, poles) = fixture();
        let bytes = kmz("Projeto", &cables, &poles, &[], true).unwrap();
        let doc = kmz::parse(&crate::kml::read_bytes(&bytes).unwrap(), "x").unwrap();
        assert_eq!(
            doc.groups,
            [
                "Cabos",
                "Postes usados",
                "Postes sem fio",
                "Cabos como desenhados"
            ]
        );
        let cable = &doc.placemarks[0];
        assert_eq!(cable.name, "Backbone");
        assert_eq!(cable.geom, Geom::Line(cables[0].coords.clone()));
        assert!(cable.fields["Comprimento (m)"].starts_with("104"));
        let pole = &doc.placemarks[1];
        assert_eq!(pole.fields["Cabos"], "Backbone");
        assert!(pole.fields["Posição no cadastro"].contains("11.1 m"));
        assert_eq!(pole.fields["Conferido"], "Sim");
        assert!(!doc.placemarks[2].fields.contains_key("Conferido"));
    }

    #[test]
    fn empty_folders_are_left_out() {
        let (_, poles) = fixture();
        assert_eq!(
            document("x", &[], &poles[..1], &[], false).groups,
            ["Used poles"]
        );
    }

    #[test]
    fn boxes_and_new_poles_get_folders_of_their_own() {
        let (_, poles) = fixture();
        let point = |name: &str, folder: &str| OutPoint {
            name: name.into(),
            at: (-44.97, -19.87),
            folder: folder.into(),
            color: "#38bdf8".into(),
            fields: vec![("Fusões".into(), "12".into())],
        };
        let points = [
            point("CX-01", "Caixas"),
            point("PN-01", "Postes novos"),
            point("CX-02", "Caixas"),
        ];
        let doc = document("x", &[], &poles, &points, true);
        assert_eq!(
            doc.groups,
            ["Postes usados", "Caixas", "Postes novos", "Postes sem fio"]
        );
        let first = doc.placemarks.iter().find(|p| p.name == "CX-01").unwrap();
        assert_eq!(first.fields["Fusões"], "12");
    }

    #[test]
    fn the_table_opens_in_excel_and_runs_no_formula() {
        let (_, mut poles) = fixture();
        poles[0].note = "=1+1;\"x\"".into();
        let text = String::from_utf8(table(&poles, true)).unwrap();
        let rows: Vec<&str> = text.lines().collect();
        assert!(rows[0].starts_with("\u{feff}Código;"));
        assert_eq!(rows.len(), 3);
        assert!(rows[1].contains("-19,8700000"));
        assert!(
            rows[1].ends_with(";11,1;Sim;https://maps/1;\"'=1+1;\"\"x\"\"\""),
            "{}",
            rows[1]
        );
    }
}
