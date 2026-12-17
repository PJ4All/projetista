// SPDX-License-Identifier: GPL-3.0-or-later
//! KMZ export of the pole verdicts: one placemark per pole, in two folders.

use crate::kmz::{self, Doc, Geom, ICONS, Placemark, Style};
use crate::poles::{Pole, Verdict};
use std::collections::{BTreeMap, HashMap};

const USED_GROUP: &str = "Postes usados";
const WIRELESS_GROUP: &str = "Postes sem fio";
/// KML colours are `aabbggrr`.
const USED_COLOR: &str = "ff00c800";
const WIRELESS_COLOR: &str = "ff0000ff";

/// Builds the document. A verdict whose pole is not in `poles` is skipped.
pub fn build_pole_doc(verdicts: &[Verdict], poles: &[Pole]) -> Doc {
    let poles_by_id: HashMap<&str, &Pole> =
        poles.iter().map(|pole| (pole.id.as_str(), pole)).collect();
    let mut doc = Doc {
        name: "Postes".to_string(),
        groups: vec![USED_GROUP.to_string(), WIRELESS_GROUP.to_string()],
        ..Default::default()
    };
    for verdict in verdicts {
        let Some(pole) = poles_by_id.get(verdict.id.as_str()) else {
            eprintln!("pole {} has a verdict but no position, skipped", verdict.id);
            continue;
        };
        let (group, color) = if verdict.used {
            (USED_GROUP, USED_COLOR)
        } else {
            (WIRELESS_GROUP, WIRELESS_COLOR)
        };
        doc.placemarks.push(Placemark {
            name: pole.id.clone(),
            description: String::new(),
            group: group.to_string(),
            fields: BTreeMap::new(),
            style: Style {
                icon_color: Some(color.to_string()),
                icon_href: Some(ICONS[0].1.to_string()),
                icon_scale: Some(0.8),
                label_scale: Some(0.7),
                ..Default::default()
            },
            geom: Geom::Point((pole.lon, pole.lat)),
        });
    }
    doc
}

/// The KMZ file bytes for the pole verdicts.
pub fn pole_kmz_bytes(verdicts: &[Verdict], poles: &[Pole]) -> anyhow::Result<Vec<u8>> {
    kmz::to_kmz(&build_pole_doc(verdicts, poles), 7, None)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fixture() -> (Vec<Verdict>, Vec<Pole>) {
        let poles = vec![
            Pole {
                id: "P1".into(),
                lon: -46.6,
                lat: -23.5,
                municipality: 0,
            },
            Pole {
                id: "P2".into(),
                lon: -46.59,
                lat: -23.51,
                municipality: 0,
            },
        ];
        let verdicts = vec![
            Verdict {
                id: "P1".into(),
                used: true,
                cable_distance_m: Some(3.0),
            },
            Verdict {
                id: "P2".into(),
                used: false,
                cable_distance_m: None,
            },
        ];
        (verdicts, poles)
    }

    #[test]
    fn splits_poles_into_two_groups() {
        let (verdicts, poles) = fixture();
        let doc = build_pole_doc(&verdicts, &poles);
        assert_eq!(doc.groups, vec!["Postes usados", "Postes sem fio"]);
        let count = |group: &str| doc.placemarks.iter().filter(|pm| pm.group == group).count();
        assert_eq!(count("Postes usados"), 1);
        assert_eq!(count("Postes sem fio"), 1);
        assert_eq!(doc.placemarks[0].name, "P1");
        assert_eq!(doc.placemarks[1].name, "P2");
        assert_eq!(doc.placemarks[1].geom, Geom::Point((-46.59, -23.51)));
    }

    #[test]
    fn kmz_bytes_are_a_zip() {
        let (verdicts, poles) = fixture();
        let bytes = pole_kmz_bytes(&verdicts, &poles).unwrap();
        assert!(bytes.starts_with(b"PK"));
    }

    #[test]
    fn verdict_with_unknown_id_gets_no_placemark() {
        let (mut verdicts, poles) = fixture();
        verdicts.push(Verdict {
            id: "P9".into(),
            used: true,
            cable_distance_m: Some(1.0),
        });
        let doc = build_pole_doc(&verdicts, &poles);
        assert_eq!(doc.placemarks.len(), 2);
        assert!(doc.placemarks.iter().all(|pm| pm.name != "P9"));
    }

    #[test]
    fn empty_input_gives_no_placemarks_and_no_folders() {
        let doc = build_pole_doc(&[], &[]);
        assert!(doc.placemarks.is_empty());
        assert_eq!(doc.groups, vec!["Postes usados", "Postes sem fio"]);
        let bytes = pole_kmz_bytes(&[], &[]).unwrap();
        let mut archive = zip::ZipArchive::new(std::io::Cursor::new(bytes)).unwrap();
        let mut kml_text = String::new();
        std::io::Read::read_to_string(&mut archive.by_name("doc.kml").unwrap(), &mut kml_text)
            .unwrap();
        assert_eq!(kml_text.matches("<Placemark>").count(), 0);
        assert_eq!(kml_text.matches("<Folder>").count(), 0);
    }

    #[test]
    fn the_two_groups_have_different_colour_styles() {
        let (verdicts, poles) = fixture();
        let doc = build_pole_doc(&verdicts, &poles);
        let used_style = &doc.placemarks[0].style;
        let wireless_style = &doc.placemarks[1].style;
        assert_eq!(used_style.icon_color.as_deref(), Some(USED_COLOR));
        assert_eq!(wireless_style.icon_color.as_deref(), Some(WIRELESS_COLOR));
        assert_ne!(used_style, wireless_style);
    }

    #[test]
    fn three_poles_give_three_placemarks_in_kml() {
        let poles = vec![
            Pole {
                id: "P1".into(),
                lon: -46.6,
                lat: -23.5,
                municipality: 0,
            },
            Pole {
                id: "P2".into(),
                lon: -46.59,
                lat: -23.51,
                municipality: 0,
            },
            Pole {
                id: "P3".into(),
                lon: -46.58,
                lat: -23.52,
                municipality: 0,
            },
        ];
        let verdicts = vec![
            Verdict {
                id: "P1".into(),
                used: true,
                cable_distance_m: Some(2.0),
            },
            Verdict {
                id: "P2".into(),
                used: false,
                cable_distance_m: None,
            },
            Verdict {
                id: "P3".into(),
                used: true,
                cable_distance_m: Some(4.0),
            },
        ];
        let doc = build_pole_doc(&verdicts, &poles);
        assert_eq!(doc.placemarks.len(), 3);

        let bytes = pole_kmz_bytes(&verdicts, &poles).unwrap();
        let mut archive = zip::ZipArchive::new(std::io::Cursor::new(bytes)).unwrap();
        let mut kml_text = String::new();
        std::io::Read::read_to_string(&mut archive.by_name("doc.kml").unwrap(), &mut kml_text)
            .unwrap();
        assert_eq!(kml_text.matches("<Placemark>").count(), 3);
    }
}
