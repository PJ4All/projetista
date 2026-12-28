// SPDX-License-Identifier: GPL-3.0-or-later
//! Checks the count of homes against the totals IBGE publishes. It needs the network and fetches
//! about 25 MB the first time, then reads the cache.
//!
//!     cargo test --test homes_live -- --ignored --nocapture

use projetista::homes::{self, By, Network, Pick};

/// Itaúna (MG). The Census counted 42,862 private homes and 97,669 people there.
#[test]
#[ignore = "needs the network"]
fn itauna_has_the_homes_the_census_counted() {
    let cache = std::env::temp_dir().join("projetista-homes-test");
    let itauna = homes::open(&[3_133_808], &cache).expect("the addresses");
    let all = itauna.count(&Pick::All, &Network::default());
    println!("{all:#?}");
    assert!(itauna.census);
    assert_eq!(all.homes, 42_862);
    assert!((all.people - 97_669.0).abs() < 2_000.0, "{}", all.people);
    let hoods = itauna.rows(By::Hood, "");
    assert_eq!(hoods.iter().map(|h| h.tally.homes).sum::<usize>(), 42_862);
    for by in [By::Hood, By::Street, By::Block] {
        for row in itauna.rows(by, "").iter().take(5) {
            let t = &row.tally;
            println!(
                "{by:?} {} ({}): {} homes, {:.1} ha, {:.1}/ha, {:?} m",
                row.name,
                row.place,
                t.homes,
                t.area_ha,
                t.density.unwrap_or(0.0),
                t.length_m
            );
        }
    }
}

/// The homes on the power network of Itaúna, from ANEEL. It downloads about 1.6 GB the first time.
#[test]
#[ignore = "needs the network"]
fn itauna_has_the_homes_the_distributor_feeds() {
    let cache = std::env::temp_dir().join("projetista-homes-test");
    let offer = homes::offer(&[3_133_808], &cache).expect("an offer");
    println!("{offer:?}");
    homes::fetch_recent(&[3_133_808], &cache).expect("the power network");
    let itauna = homes::open(&[3_133_808], &cache).expect("the homes");
    let all = itauna.count(&Pick::All, &Network::default());
    println!(
        "{:?} {} {:?} {:?}",
        itauna.recent, all.total, all.off, all.trade
    );
    // The file of 2025-12-31 has 41,348 homes with the power on.
    assert!(all.total > 40_000.0 && all.total < 50_000.0);
    let mut apart: Vec<_> = itauna.rows(By::Hood, "");
    apart.truncate(40);
    for r in apart {
        println!(
            "{:<32} {:>6} {:>6.0} {:>5.0}",
            r.name,
            r.tally.homes,
            r.tally.total,
            r.tally.off.unwrap_or(0.0)
        );
    }
}
