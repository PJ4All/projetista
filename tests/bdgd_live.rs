// SPDX-License-Identifier: GPL-3.0-or-later
//! Checks the poles against the live ANEEL and ArcGIS services. It needs the network and fetches
//! about 150 MB the first time (the pole table of the distributor), then reads the cache.
//!
//!     cargo test --test bdgd_live -- --ignored --nocapture

use projetista::bdgd;

/// The box around the cables of Itaúna (MG), in degrees: west, south, east, north.
const ITAUNA_CABLES: [f64; 4] = [-44.622744, -20.107364, -44.560979, -20.049260];

#[test]
#[ignore = "needs the network"]
fn poles_of_itauna_come_from_the_bdgd() {
    let cache = std::env::temp_dir().join("projetista-bdgd-test");
    let poles = bdgd::poles_in_area(ITAUNA_CABLES, &cache).expect("poles from the BDGD");
    println!("poles in the box: {}", poles.len());
    let mut ids: Vec<&str> = poles.iter().map(|pole| pole.id.as_str()).collect();
    ids.sort_unstable();
    std::fs::write(
        std::env::temp_dir().join("projetista-itauna-ids.txt"),
        ids.join("\n"),
    )
    .unwrap();
    assert_eq!(poles.len(), 11_911);
    assert!(
        poles
            .iter()
            .all(|pole| pole.id.chars().all(|c| c.is_ascii_digit()))
    );

    // The second run reads the cache and gives the same poles.
    let again = bdgd::poles_in_area(ITAUNA_CABLES, &cache).expect("poles from the cache");
    assert_eq!(again.len(), poles.len());
}

/// A box in São José dos Campos (SP), served by another distributor (EDP SP, agent code 391).
const SAO_JOSE_BOX: [f64; 4] = [-45.91, -23.23, -45.85, -23.17];

#[test]
#[ignore = "needs the network"]
fn poles_of_another_distributor_come_from_its_bdgd() {
    let cache = std::env::temp_dir().join("projetista-bdgd-test");
    let poles = bdgd::poles_in_area(SAO_JOSE_BOX, &cache).expect("poles from the BDGD of EDP SP");
    println!("EDP SP poles in the box: {}", poles.len());
    assert!(poles.len() > 100, "found only {}", poles.len());
    assert!(poles.iter().all(|pole| {
        pole.lon >= SAO_JOSE_BOX[0] - 0.001
            && pole.lon <= SAO_JOSE_BOX[2] + 0.001
            && pole.lat >= SAO_JOSE_BOX[1] - 0.001
            && pole.lat <= SAO_JOSE_BOX[3] + 0.001
    }));
}

/// Cemig-D (agent code 4950) in Itaúna (IBGE 3133808), without asking the ANEEL map.
#[test]
#[ignore = "needs the network"]
fn poles_of_a_known_distributor_need_only_arcgis() {
    let cache = std::env::temp_dir().join("projetista-bdgd-test");
    let poles = bdgd::poles_of(4950, &[3133808].into(), ITAUNA_CABLES, &cache).expect("poles");
    println!("Itaúna, from ArcGIS alone: {}", poles.len());
    assert!(poles.len() > 5_000);
    assert!(poles.iter().all(|pole| pole.municipality == 3133808));
}
