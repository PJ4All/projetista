// SPDX-License-Identifier: GPL-3.0-or-later
//! The homes counted, as a KMZ with the blocks coloured by density and as an Excel workbook.

use super::{By, CLASSES, Homes, Network, Pick, Row, Tally, class_of};
use crate::kmz::{Doc, Geom, ICONS, Placemark, Style};
use crate::xlsx::{Cell, Sheet};
use anyhow::{Result, bail};
use std::collections::BTreeMap;

/// More front doors than this make a KMZ that Google Earth cannot open.
const MOST_DOORS: usize = 50_000;
/// Rows of one table, a little under what Excel takes.
const MOST_ROWS: usize = 1_000_000;

/// How close together the homes of each class are, in words.
const WORDS: [(&str, &str); 6] = [
    ("Muito baixa", "Very low"),
    ("Baixa", "Low"),
    ("Média", "Medium"),
    ("Alta", "High"),
    ("Muito alta", "Very high"),
    ("Altíssima", "Extreme"),
];

fn class_name(class: usize, pt: bool) -> String {
    let word = if pt { WORDS[class].0 } else { WORDS[class].1 };
    let from = CLASSES[class].0;
    match CLASSES.get(class + 1) {
        Some(next) if pt => format!("{word}: {from} a {} casas em 100 × 100 m", next.0),
        Some(next) => format!("{word}: {from} to {} homes in 100 × 100 m", next.0),
        None if pt => format!("{word}: mais de {from} casas em 100 × 100 m"),
        None => format!("{word}: over {from} homes in 100 × 100 m"),
    }
}

/// The day of the count, as people write it.
fn day(date: &str, pt: bool) -> String {
    match date.split('-').collect::<Vec<_>>()[..] {
        [y, m, d] if pt => format!("{d}/{m}/{y}"),
        _ => date.to_string(),
    }
}

/// The blocks of a choice: each one that has an address in it, whole.
fn blocks_of(homes: &Homes, pick: &Pick, network: &Network) -> Vec<Row> {
    let mut ids: Vec<u32> = homes
        .chosen(pick, network)
        .into_iter()
        .map(|i| homes.addresses[i as usize].block)
        .filter(|&b| b != super::NONE)
        .collect();
    ids.sort_unstable();
    ids.dedup();
    homes.rows_of(By::Block, ids)
}

/// One folder for each class of density, with the blocks, and one with the front doors if asked.
pub fn document(
    homes: &Homes,
    pick: &Pick,
    network: &Network,
    title: &str,
    doors: bool,
    pt: bool,
) -> Result<Doc> {
    let say = |portuguese: &str, english: &str| if pt { portuguese } else { english }.to_string();
    let mut doc = Doc {
        name: title.to_string(),
        ..Default::default()
    };
    let rows = blocks_of(homes, pick, network);
    for class in (0..CLASSES.len()).rev() {
        let group = class_name(class, pt);
        let before = doc.placemarks.len();
        for row in &rows {
            let density = row.tally.density.unwrap_or(0.0);
            let Some(ring) = homes.block_ring(row.id).filter(|r| r.len() > 2) else {
                continue;
            };
            if class_of(density) != class {
                continue;
            }
            let color = crate::kml::to_kml_color(CLASSES[class].1);
            let t = &row.tally;
            let mut fields = BTreeMap::from([
                (
                    say("Domicílios em 2022", "Homes in 2022"),
                    t.homes.to_string(),
                ),
                (say("Casas", "Houses"), (t.houses + t.condos).to_string()),
                (say("Apartamentos", "Flats"), t.flats.to_string()),
                (say("Comércio e serviços", "Shops"), t.shops.to_string()),
                (
                    say("Casas em 100 × 100 m", "Homes in 100 × 100 m"),
                    format!("{density:.0}"),
                ),
                (say("Bairro", "Neighbourhood"), row.place.clone()),
            ]);
            if let Some(off) = t.off {
                fields.insert(
                    say("Residências com luz ligada", "Homes with the power on"),
                    format!("{:.0}", t.total),
                );
                fields.insert(
                    say("Residências com luz desligada", "Homes with the power off"),
                    format!("{off:.0}"),
                );
            }
            if homes.census {
                fields.insert(
                    say("Moradores (estimativa)", "People (estimate)"),
                    format!("{:.0}", t.people),
                );
            }
            let mut ring = ring.to_vec();
            ring.push(ring[0]);
            doc.placemarks.push(Placemark {
                name: row.name.clone(),
                description: String::new(),
                group: group.clone(),
                fields,
                style: Style {
                    line_color: Some(color.clone()),
                    width: Some(1.5),
                    fill_color: Some(crate::kml::with_alpha(&color, 0.55)),
                    ..Default::default()
                },
                geom: Geom::Polygon(vec![ring]),
            });
        }
        if doc.placemarks.len() > before {
            doc.groups.push(group);
        }
    }
    if doors {
        let ids = homes.chosen(pick, network);
        if ids.len() > MOST_DOORS {
            bail!("TOO_MANY_DOORS: too many addresses for one file; choose a smaller area");
        }
        let (live, others) = (
            say("Domicílios", "Homes"),
            say("Outros endereços", "Other addresses"),
        );
        for wanted in [true, false] {
            let group = if wanted { &live } else { &others };
            let before = doc.placemarks.len();
            for door in homes.doors(ids.clone()) {
                if (door.homes > 0) != wanted {
                    continue;
                }
                doc.placemarks.push(Placemark {
                    name: door.name,
                    description: String::new(),
                    group: group.clone(),
                    fields: BTreeMap::from([
                        (live.clone(), door.homes.to_string()),
                        (others.clone(), door.others.to_string()),
                    ]),
                    style: Style {
                        icon_color: Some(if wanted { "ffffffff" } else { "fff6823b" }.into()),
                        icon_href: Some(ICONS[2].1.to_string()),
                        icon_scale: Some(0.4),
                        label_scale: Some(0.0),
                        ..Default::default()
                    },
                    geom: Geom::Point(door.at),
                });
            }
            if doc.placemarks.len() > before {
                doc.groups.push(group.clone());
            }
        }
    }
    if doc.placemarks.is_empty() {
        bail!("NO_HOMES: there is nothing here to put in the file");
    }
    Ok(doc)
}

fn text(v: &str, look: &str) -> Cell {
    Cell::Styled {
        v: Box::new(Cell::Text(v.to_string())),
        s: look.into(),
        f: None,
    }
}

fn number(v: f64, look: &str) -> Cell {
    Cell::Styled {
        v: Box::new(Cell::Number(v)),
        s: look.into(),
        f: None,
    }
}

fn maybe(v: Option<f64>, look: &str) -> Cell {
    v.map_or(Cell::Empty(None), |v| number(v, look))
}

fn whole(n: usize) -> Cell {
    number(n as f64, "int")
}

/// Homes in every 100 m of a street; a very short one says nothing.
fn along(t: &Tally) -> Option<f64> {
    t.length_m
        .filter(|m| *m >= 50.0)
        .map(|m| t.total / m * 100.0)
}

/// The summary, and the neighbourhoods, streets and blocks of a choice.
pub fn sheets(
    homes: &Homes,
    pick: &Pick,
    network: &Network,
    title: &str,
    what: &str,
    pt: bool,
) -> Vec<Sheet> {
    let say =
        |portuguese: &'static str, english: &'static str| if pt { portuguese } else { english };
    let t = homes.count(pick, network);
    let line = |name: &str, value: Cell| vec![text(name, ""), value];
    let mut rows = vec![
        vec![text(title, "title")],
        vec![text(what, "note")],
        vec![],
        vec![
            text(say("Total", "Total"), "head"),
            text(say("Quantidade", "Amount"), "headr"),
        ],
        vec![
            text(
                say("Domicílios no Censo 2022", "Homes in the 2022 Census"),
                "bold",
            ),
            whole(t.homes),
        ],
        line(say("Casas", "Houses"), whole(t.houses)),
        line(
            say("Casas de vila ou condomínio", "Houses in condominiums"),
            whole(t.condos),
        ),
        line(say("Apartamentos", "Flats"), whole(t.flats)),
        line(
            say("Outros domicílios", "Other homes"),
            whole(t.other_homes),
        ),
        line(
            say("Domicílios coletivos", "Collective homes"),
            whole(t.collective),
        ),
        line(
            say("Comércio, serviços e outros", "Shops, services and others"),
            whole(t.shops),
        ),
        line(say("Ensino", "Schools"), whole(t.schools)),
        line(say("Saúde", "Health"), whole(t.health)),
        line(say("Religiosos", "Religious"), whole(t.religious)),
        line(say("Agropecuários", "Farms"), whole(t.farms)),
        line(
            say("Em construção ou reforma", "Being built or renovated"),
            whole(t.sites),
        ),
        line(say("Quadras", "Blocks"), whole(t.blocks)),
        line(
            say("Área considerada (ha)", "Area taken (ha)"),
            number(t.area_ha, "metre"),
        ),
        line(
            say(
                "Casas a cada 100 × 100 m (1 hectare)",
                "Homes in every 100 × 100 m (1 hectare)",
            ),
            maybe(t.density, "metre"),
        ),
    ];
    if let (Some(date), Some(off), Some(trade)) = (&homes.recent, t.off, t.trade) {
        let on = say("Residências com luz ligada", "Homes with the power on");
        let newest = [
            vec![
                text(&format!("{on} ({})", day(date, pt)), "bold"),
                number(t.total.round(), "int"),
            ],
            line(
                say("Residências com luz desligada", "Homes with the power off"),
                number(off.round(), "int"),
            ),
            line(
                say(
                    "Comércio e indústria com luz ligada",
                    "Businesses with the power on",
                ),
                number(trade.round(), "int"),
            ),
        ];
        rows.splice(4..4, newest);
    }
    if let Some(m) = t.length_m {
        rows.push(line(
            say("Extensão das ruas (m)", "Length of the streets (m)"),
            number(m, "metre"),
        ));
        rows.push(line(
            say("Domicílios a cada 100 m", "Homes in every 100 m"),
            maybe(along(&t), "metre"),
        ));
    }
    if homes.census {
        rows.push(line(
            say("Moradores (estimativa)", "People (estimate)"),
            number(t.people.round(), "int"),
        ));
        rows.push(line(
            say(
                "Renda média do responsável (R$ de 2022)",
                "Mean income of who answers for the home (R$ of 2022)",
            ),
            maybe(t.income, "money"),
        ));
    }
    rows.push(vec![]);
    for note in [
        say(
            "Fonte: IBGE, Censo Demográfico 2022: Cadastro Nacional de Endereços para Fins Estatísticos (CNEFE) e Agregados por Setores Censitários.",
            "Source: IBGE, 2022 Census: National Address File for Statistical Purposes (CNEFE) and totals by census sector.",
        ),
        say(
            "A coleta foi em 2022: o que foi construído depois não aparece. Os bairros são os que o recenseador anotou.",
            "Collected in 2022: what was built later is not here. Neighbourhoods are as the census taker noted them.",
        ),
        say(
            "Área das quadras: o contorno oficial do IBGE (Base de Faces de Logradouros 2022); onde falta, o contorno das portas.",
            "Area of the blocks: IBGE's own outline (street faces of 2022); where it is missing, the outline of the front doors.",
        ),
        say(
            "Moradores e renda: médias do setor censitário aplicadas aos domicílios daqui.",
            "People and income: means of the census sector applied to the homes here.",
        ),
    ] {
        rows.push(vec![text(note, "note")]);
    }
    if homes.recent.is_some() {
        rows.push(vec![text(
            say(
                "Luz ligada e desligada: unidades consumidoras residenciais da BDGD (ANEEL), contadas no poste e divididas entre os endereços em volta. Numa cidade ou bairro é a soma dos postes; numa quadra ou rua é aproximado. Casa sem medidor próprio não aparece, e as desligadas podem incluir ligações antigas.",
                "Power on and off: residential customers in the BDGD (ANEEL), counted at the pole and shared among the addresses around it. For a city or a neighbourhood it is the sum of the poles; for a block or a street it is approximate. A home without its own meter is not there, and the ones off may include old connections.",
            ),
            "note",
        )]);
    }
    let mut out = vec![Sheet {
        name: say("Resumo", "Summary").into(),
        widths: vec![58.0, 16.0],
        freeze: 0,
        rows,
    }];
    // Only what was chosen of each place, not the whole of it.
    let chosen = homes.chosen(pick, network);
    for (by, name) in [
        (By::Hood, say("Bairros", "Neighbourhoods")),
        (By::Street, say("Ruas", "Streets")),
        (By::Block, say("Quadras", "Blocks")),
    ] {
        out.push(table(homes, by, name, &chosen, pt));
    }
    out
}

fn table(homes: &Homes, by: By, name: &str, chosen: &[u32], pt: bool) -> Sheet {
    let say =
        |portuguese: &'static str, english: &'static str| if pt { portuguese } else { english };
    let mut parts: BTreeMap<u32, Vec<u32>> = BTreeMap::new();
    for &i in chosen {
        let a = &homes.addresses[i as usize];
        let id = match by {
            By::Hood => a.hood,
            By::Street => a.street,
            By::Block => a.block,
        };
        if id != super::NONE {
            parts.entry(id).or_default().push(i);
        }
    }
    let mut found: Vec<(String, String, Tally)> = parts
        .into_iter()
        .map(|(id, ids)| {
            let (name, place) = homes.name(by, id);
            let mut tally = homes.tally(ids.iter().copied());
            if by == By::Street {
                let points: Vec<super::Pt> = ids
                    .iter()
                    .map(|&i| homes.flat(homes.addresses[i as usize].at()))
                    .collect();
                tally.length_m = Some(super::chain(&points));
            }
            (name, place, tally)
        })
        .collect();
    found.sort_by(|a, b| b.2.total.total_cmp(&a.2.total).then_with(|| a.0.cmp(&b.0)));
    found.truncate(MOST_ROWS);
    let mut head = vec![
        text(
            match by {
                By::Hood => say("Bairro", "Neighbourhood"),
                By::Street => say("Rua", "Street"),
                By::Block => say("Quadra (ruas)", "Block (streets)"),
            },
            "head",
        ),
        text(
            if by == By::Hood {
                say("Município", "City")
            } else {
                say("Bairro", "Neighbourhood")
            },
            "head",
        ),
    ];
    let live = homes.recent.is_some();
    let mut titles = vec![say("Domicílios (2022)", "Homes (2022)")];
    if live {
        titles.extend([
            say("Luz ligada", "Power on"),
            say("Luz desligada", "Power off"),
        ]);
    }
    titles.extend([
        say("Casas", "Houses"),
        say("Apartamentos", "Flats"),
        say("Comércio e serviços", "Shops and services"),
        say("Em construção", "Being built"),
    ]);
    titles.extend(if by == By::Street {
        [
            say("Extensão (m)", "Length (m)"),
            say("Casas/100 m", "Homes/100 m"),
        ]
    } else {
        [
            say("Área (ha)", "Area (ha)"),
            say("Casas em 100 × 100 m", "Homes in 100 × 100 m"),
        ]
    });
    if homes.census {
        titles.extend([
            say("Moradores (estim.)", "People (est.)"),
            say("Renda do responsável", "Income"),
        ]);
    }
    head.extend(titles.iter().map(|t| text(t, "headr")));
    let mut rows = vec![head];
    let one_town = homes.towns.first().map_or("", |t| t.name.as_str());
    for (name, place, t) in found {
        let place = if by == By::Hood && place.is_empty() {
            one_town.to_string()
        } else {
            place
        };
        let mut row = vec![Cell::Text(name), Cell::Text(place), whole(t.homes)];
        if live {
            row.extend([
                number(t.total.round(), "int"),
                number(t.off.unwrap_or(0.0).round(), "int"),
            ]);
        }
        row.extend([
            whole(t.houses + t.condos),
            whole(t.flats),
            whole(t.shops),
            whole(t.sites),
        ]);
        if by == By::Street {
            row.extend([maybe(t.length_m, "metre"), maybe(along(&t), "metre")]);
        } else {
            row.extend([number(t.area_ha, "metre"), maybe(t.density, "metre")]);
        }
        if homes.census {
            row.extend([number(t.people.round(), "int"), maybe(t.income, "money")]);
        }
        rows.push(row);
    }
    let mut widths = vec![44.0, 30.0];
    widths.extend(titles.iter().map(|_| 14.0));
    Sheet {
        name: name.into(),
        widths,
        freeze: 1,
        rows,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_file_has_the_blocks_by_density_and_the_doors() {
        let homes = super::super::tests::sample();
        let none = Network::default();
        let doc = document(&homes, &Pick::All, &none, "Itaúna", true, true).expect("a document");
        let blocks = doc
            .placemarks
            .iter()
            .filter(|p| matches!(p.geom, Geom::Polygon(_)));
        assert_eq!(blocks.count(), 2);
        assert!(
            doc.groups
                .contains(&"Baixa: 10 a 25 casas em 100 × 100 m".to_string()),
            "{:?}",
            doc.groups
        );
        assert!(doc.groups.contains(&"Domicílios".to_string()));
        let bytes = crate::kmz::to_kmz(&doc, 7, None).expect("a KMZ");
        assert!(
            crate::kml::read_bytes(&bytes)
                .unwrap()
                .contains("Rua Silva Jardim, 110")
        );
        // Nothing chosen, nothing to save.
        let nowhere = Pick::Area {
            ring: vec![(0.0, 0.0), (0.1, 0.0), (0.0, 0.1)],
        };
        assert!(document(&homes, &nowhere, &none, "x", true, true).is_err());
    }

    #[test]
    fn the_workbook_adds_up_to_the_same_homes() {
        let homes = super::super::tests::sample();
        let pages = sheets(
            &homes,
            &Pick::All,
            &Network::default(),
            "Itaúna",
            "Cidade",
            true,
        );
        assert_eq!(pages.len(), 4);
        let sum = |sheet: &Sheet| -> f64 {
            let homes = |row: &Vec<Cell>| match &row[2] {
                Cell::Styled { v, .. } => match **v {
                    Cell::Number(n) => n,
                    _ => 0.0,
                },
                _ => 0.0,
            };
            sheet.rows[1..].iter().map(homes).sum()
        };
        // The home in the countryside is in no block.
        assert_eq!([1, 2, 3].map(|i| sum(&pages[i])), [34.0, 34.0, 33.0]);
        crate::xlsx::workbook(&pages).expect("a workbook");
    }
}
