// SPDX-License-Identifier: GPL-3.0-or-later
//! What a company sets once for everyone: its name, logo and layer standard.
//!
//! The interface keeps it and sends it to the session; the command line reads the
//! file the interface exports (`--company company.json`).

use crate::kmz::{Doc, Edits, GroupEdit};
use base64::Engine;
use base64::engine::general_purpose::STANDARD as B64;
use serde::Deserialize;

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default)]
pub struct Company {
    pub name: String,
    /// Phone, site, address: one line under the name.
    pub contact: String,
    /// The engineer or technician who signs the drawings, with the register number.
    pub responsible: String,
    /// PNG for the KMZ, as a data URL or plain base64.
    pub logo: String,
    /// The same picture as JPEG, for the PDF sheets.
    pub logo_jpeg: String,
    pub layers: Vec<LayerStandard>,
}

/// How the folders with some names must look.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default)]
pub struct LayerStandard {
    /// Names separated by commas; `*` stands for anything: `POSTE*, *POLE*`.
    pub pattern: String,
    pub name: String,
    /// "#rrggbb"
    pub color: String,
    /// A name of `kmz::ICONS`.
    pub icon: String,
    pub width: Option<f64>,
}

impl LayerStandard {
    fn covers(&self, group: &str) -> bool {
        let last = group.rsplit(" / ").next().unwrap_or(group);
        self.pattern
            .split(',')
            .map(str::trim)
            .filter(|p| !p.is_empty())
            .any(|p| like(p, last) || like(p, group))
    }
}

/// Whether `text` fits `pattern`, where `*` is any run of characters. Case is ignored.
fn like(pattern: &str, text: &str) -> bool {
    let (pattern, text) = (pattern.to_lowercase(), text.to_lowercase());
    let parts: Vec<&str> = pattern.split('*').collect();
    let [first, middle @ .., last] = parts.as_slice() else {
        return pattern == text;
    };
    let Some(mut rest) = text.strip_prefix(first) else {
        return false;
    };
    for part in middle {
        match rest.find(part) {
            Some(i) => rest = &rest[i + part.len()..],
            None => return false,
        }
    }
    rest.ends_with(last)
}

fn picture(data: &str) -> Option<Vec<u8>> {
    let b64 = data.rsplit(',').next()?.trim();
    B64.decode(b64).ok().filter(|bytes| !bytes.is_empty())
}

impl Company {
    /// The changes the layer standard makes to folders with these names.
    pub fn edits<'a>(&self, groups: impl IntoIterator<Item = &'a String>) -> Edits {
        let some = |s: &str| Some(s.trim().to_string()).filter(|s| !s.is_empty());
        let mut edits = Edits::default();
        for group in groups {
            if let Some(l) = self.layers.iter().find(|l| l.covers(group)) {
                edits.groups.insert(
                    group.clone(),
                    GroupEdit {
                        rename: some(&l.name),
                        color: some(&l.color),
                        icon: some(&l.icon),
                        width: l.width.filter(|w| *w > 0.0),
                        ..Default::default()
                    },
                );
            }
        }
        edits
    }

    /// A new document following the layer standard, with the company's mark.
    pub fn dress(&self, mut doc: Doc) -> Doc {
        let edits = self.edits(&doc.groups);
        if !edits.groups.is_empty() {
            doc = crate::kmz::apply(&doc, &edits).0;
        }
        self.sign(&mut doc);
        doc
    }

    /// Puts only the name and the logo, for files whose look the user chose.
    pub fn sign(&self, doc: &mut Doc) {
        doc.about = [&self.name, &self.responsible, &self.contact]
            .into_iter()
            .map(|s| s.trim())
            .filter(|s| !s.is_empty())
            .collect::<Vec<_>>()
            .join(" · ");
        doc.logo = picture(&self.logo);
    }

    pub fn jpeg(&self) -> Option<Vec<u8>> {
        picture(&self.logo_jpeg)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{kml, kmz};

    #[test]
    fn patterns() {
        assert!(like("POSTE*", "postes_bt"));
        assert!(like("*rede*mt", "NOVA REDE 13 MT"));
        assert!(like("grid", "GRID"));
        assert!(!like("poste", "postes"));
        assert!(!like("*bt", "BT_1"));
        assert!(like("*", "x"));
        assert!(!like("ab*b", "ab"), "the ends do not overlap");
    }

    #[test]
    fn the_standard_renames_recolours_and_joins_folders() {
        let kml_text = "<kml><Document><name>x</name><Folder><name>POLE_A</name><Placemark><Point><coordinates>1,1</coordinates></Point></Placemark></Folder>\
<Folder><name>POLE_B</name><Placemark><Point><coordinates>1,2</coordinates></Point></Placemark></Folder><Folder><name>OTHER</name><Placemark><Point><coordinates>1,3</coordinates></Point></Placemark></Folder></Document></kml>";
        let company = Company {
            name: "ACME & Co".into(),
            logo: "data:image/png;base64,iVBORw0KGgo=".into(),
            layers: vec![LayerStandard {
                pattern: "POLE*".into(),
                name: "Poles".into(),
                color: "#ff0000".into(),
                ..Default::default()
            }],
            ..Default::default()
        };
        let doc = company.dress(kmz::parse(kml_text, "x").unwrap());
        assert_eq!(doc.groups, ["Poles", "OTHER"]);
        assert_eq!(
            doc.placemarks[1].style.icon_color.as_deref(),
            Some("ff0000ff")
        );
        let bytes = kmz::to_kmz(&doc, 7, None).unwrap();
        let text = kml::read_bytes(&bytes).unwrap();
        assert!(text.contains("ACME &amp; Co") && text.contains("files/company.png"));
        let mut zip = zip::ZipArchive::new(std::io::Cursor::new(bytes)).unwrap();
        assert!(zip.by_name("files/company.png").is_ok());
        // Opened again, the logo is not reported as something lost.
        assert!(kmz::parse(&text, "x").unwrap().dropped.is_empty());
    }
}
