// SPDX-License-Identifier: GPL-3.0-or-later
//! How long the interface's requests take with large files. Run it before and
//! after a change: `cargo bench`.
//!
//! The files are made here, always the same, so results can be compared.

use projetista::ui::Session;
use serde_json::{Value, json};
use std::fmt::Write;
use std::path::{Path, PathBuf};
use std::time::Instant;

/// A drawing in UTM metres with streets, poles with attributes and texts.
fn drawing(dir: &Path, streets: usize) -> PathBuf {
    let mut s = String::from("0\nSECTION\n2\nENTITIES\n");
    for i in 0..streets {
        let (e, n) = (333_000 + (i % 300) * 40, 7_394_000 + (i / 300) * 40);
        let layer = i % 24;
        write!(
            s,
            "0\nLWPOLYLINE\n8\nNET_{layer}\n90\n6\n70\n0\n10\n{e}\n20\n{n}\n10\n{}\n20\n{}\n10\n{}\n20\n{n}\n10\n{}\n20\n{}\n10\n{}\n20\n{}\n10\n{}\n20\n{n}\n",
            e + 7, n + 3, e + 14, e + 21, n + 5, e + 28, n + 9, e + 35,
        )
        .unwrap();
        write!(
            s,
            "0\nINSERT\n8\nPOLES\n2\nPOLE\n66\n1\n10\n{e}\n20\n{n}\n0\nATTRIB\n8\nPOLES\n2\nID\n1\nP{i}\n0\nATTRIB\n8\nPOLES\n2\nSTATE\n1\ngood\n0\nSEQEND\n0\nTEXT\n8\nTEXTS\n10\n{e}\n20\n{n}\n1\nLot {i}\n",
        )
        .unwrap();
    }
    s.push_str("0\nENDSEC\n0\nEOF\n");
    let path = dir.join("large.dxf");
    std::fs::write(&path, s).unwrap();
    path
}

/// A KMZ as GIS programs export it: the fields in an HTML table.
fn gis_kmz(dir: &Path, items: usize) -> PathBuf {
    let mut s =
        String::from("<kml xmlns=\"http://www.opengis.net/kml/2.2\"><Document><name>GIS</name>");
    for f in 0..20 {
        write!(s, "<Folder><name>Layer {f}</name>").unwrap();
        for i in 0..items / 20 {
            let (lon, lat) = (-46.6 + i as f64 * 1e-5, -23.5 - f as f64 * 1e-3);
            write!(s, "<Placemark><name>N{i}</name><description><![CDATA[<table><tr><td>ID</td><td>{i}</td></tr><tr><td>STATE</td><td>good</td></tr></table>]]></description><Style><LineStyle><color>ff{:06x}</color></LineStyle></Style><LineString><coordinates>{lon},{lat},0 {},{lat},0</coordinates></LineString></Placemark>", i % 500, lon + 1e-4).unwrap();
        }
        s.push_str("</Folder>");
    }
    s.push_str("</Document></kml>");
    let path = dir.join("gis.kmz");
    std::fs::write(&path, projetista::kml::kmz_bytes(&s, &[]).unwrap()).unwrap();
    path
}

fn run(session: &mut Session, name: &str, route: &str, body: &Value) -> Value {
    let start = Instant::now();
    let out = session
        .call(route, body.clone())
        .unwrap_or_else(|e| panic!("{name}: {}", e.error));
    println!(
        "{name:<34}{:>9.0} ms",
        start.elapsed().as_secs_f64() * 1000.0
    );
    out
}

fn main() {
    let dir = std::env::temp_dir().join(format!("projetista-bench-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let cad =
        json!({"file": {"name": "large.dxf", "path": drawing(&dir, 20_000)}, "online": false});
    let kmz = json!({"name": "gis.kmz", "path": gis_kmz(&dir, 40_000)});
    let mut s = Session::new().unwrap();

    run(&mut s, "CAD: open (60,000 objects)", "cad/layers", &cad);
    let mut body = cad.clone();
    body["zone"] = json!("23");
    body["south"] = json!(true);
    let found = run(&mut s, "CAD: locate and make the KMZ", "cad/locate", &body);
    body["transform"] = found["transform"].clone();
    run(&mut s, "CAD: apply an adjustment", "cad/export", &body);
    run(&mut s, "CAD: takeoff", "takeoff", &cad);

    run(
        &mut s,
        "KMZ: open (40,000 items)",
        "kmz/open",
        &json!({"file": kmz}),
    );
    let edits = json!({"file": kmz, "edits": {"groups": {"Layer 1": {"color": "#ff0000"}}}});
    run(&mut s, "KMZ: edit", "kmz/edit", &edits);
    let rules = json!({"file": kmz, "rules": {"first_match": true, "keep_unmatched": true, "rules": [
        {"name": "A", "color": "#e53935", "if": {"field": "ID", "regex": "^1.*7$"}},
        {"name": "B", "color": "#1e88e5", "if": {"field": "STATE", "equals": "good"}}]}});
    run(&mut s, "KMZ: rules", "map", &rules);
    let _ = std::fs::remove_dir_all(dir);
}
