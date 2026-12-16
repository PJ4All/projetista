// SPDX-License-Identifier: GPL-3.0-or-later
//! The native DWG reader against a drawing of each version.

use projetista::cad::{Drawing, Kind};
use projetista::dwg;

const FILES: [(&str, &[u8]); 7] = [
    ("r14", include_bytes!("dwg/r14.dwg")),
    ("r2000", include_bytes!("dwg/r2000.dwg")),
    ("r2004", include_bytes!("dwg/r2004.dwg")),
    ("r2007", include_bytes!("dwg/r2007.dwg")),
    ("r2010", include_bytes!("dwg/r2010.dwg")),
    ("r2013", include_bytes!("dwg/r2013.dwg")),
    ("r2018", include_bytes!("dwg/r2018.dwg")),
];

fn bytes(name: &str) -> &'static [u8] {
    FILES.iter().find(|f| f.0 == name).unwrap().1
}

fn open(name: &str) -> Drawing {
    dwg::read(bytes(name)).unwrap()
}

fn count(d: &Drawing, cad_type: &str) -> usize {
    d.entities.iter().filter(|e| e.cad_type == cad_type).count()
}

#[test]
fn r14() {
    let d = open("r14");
    assert_eq!((count(&d, "LINE"), count(&d, "TEXT")), (16, 1));
    let text = d.entities.iter().find(|e| e.kind == Kind::Text).unwrap();
    assert_eq!(text.text.as_deref(), Some("V"));
    assert_eq!(text.layer, "R-DOOR-ANNO");
    assert_eq!(d.unit_metres, None);
}

#[test]
fn the_same_drawing_in_2000_and_2018() {
    for name in ["r2000", "r2018"] {
        let d = open(name);
        assert_eq!(d.entities.len(), 6, "{name}");
        assert_eq!(d.unit_metres, Some(0.001), "{name}");
        let text = d.entities.iter().find(|e| e.cad_type == "TEXT").unwrap();
        assert_eq!(text.text.as_deref(), Some("Jen teksto simpla, cxu ne?"));
        assert_eq!(text.layer, "Tavolo 1");
    }
}

#[test]
fn formatted_text_in_2004_and_2007() {
    for name in ["r2004", "r2007"] {
        let d = open(name);
        let e = &d.entities[0];
        assert_eq!((d.entities.len(), e.cad_type.as_str()), (1, "MTEXT"));
        assert!(
            e.text
                .as_ref()
                .unwrap()
                .starts_with("This a multiline text")
        );
        assert!((e.pts[0].0 - 7.332977713).abs() < 1e-6, "{name}");
        assert_eq!(d.unit_metres, Some(0.0254), "{name}");
    }
}

#[test]
fn blocks_attributes_and_location_in_2010() {
    let d = open("r2010");
    let work: Vec<_> = d
        .entities
        .iter()
        .filter(|e| e.block.as_deref() == Some("symbol_work"))
        .map(|e| e.attributes["TEST"].as_str())
        .collect();
    assert_eq!(work, ["888", "456"]);
    assert_eq!(d.geodata.unwrap().reference, (-122.394, 37.795));
}

#[test]
fn r2013() {
    let d = open("r2013");
    assert_eq!((count(&d, "CIRCLE"), count(&d, "LINE")), (1, 1));
}

/// Damaged files give an error or an incomplete drawing, never a crash.
#[test]
fn damaged_files_do_not_crash() {
    let mut seed = 0x9e37_79b9_7f4a_7c15_u64;
    let mut random = || {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        seed as usize
    };
    for (_, file) in FILES {
        for k in 0..12 {
            let mut f = file.to_vec();
            if k % 4 == 0 {
                f.truncate(random() % file.len());
            } else {
                for _ in 0..10 {
                    let i = random() % f.len();
                    f[i] = random() as u8;
                }
            }
            let _ = dwg::read(&f);
        }
    }
    assert!(dwg::read(b"AC1099").is_err());
    assert!(dwg::read(b"").is_err());
}
