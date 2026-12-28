// SPDX-License-Identifier: GPL-3.0-or-later
//! What IBGE publishes about homes: the CNEFE (every address of the 2022 Census, with its
//! coordinate, one file for each municipality) and the Census totals by sector (people and income).
//! Everything is kept in the cache after the first time.

use super::Pt;
use super::ground::Face;
use anyhow::{Context, Result, bail};
use regex::Regex;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::HashMap;
use std::fs::{self, File};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::time::Duration;

const ADDRESSES: &str = "https://ftp.ibge.gov.br/Cadastro_Nacional_de_Enderecos_para_Fins_Estatisticos/Censo_Demografico_2022/Arquivos_CNEFE/CSV/Municipio";
const SECTORS: &str = "https://ftp.ibge.gov.br/Censos/Censo_Demografico_2022/Agregados_por_Setores_Censitarios/Agregados_por_Setor_csv";
const INCOME: &str = "https://ftp.ibge.gov.br/Censos/Censo_Demografico_2022/Agregados_por_Setores_Censitarios_Rendimento_do_Responsavel";
const FACES: &str = "https://geoftp.ibge.gov.br/recortes_para_fins_estatisticos/malha_de_setores_censitarios/censo_2022/base_de_faces_de_logradouros_versao_2022_censo_demografico/json";
const TOWNS: &str = "https://servicodados.ibge.gov.br/api/v1/localidades/municipios?view=nivelado";

/// The states by the two digits every IBGE code starts with.
#[rustfmt::skip]
const STATES: [(u32, &str); 27] = [
    (11, "RO"), (12, "AC"), (13, "AM"), (14, "RR"), (15, "PA"), (16, "AP"), (17, "TO"),
    (21, "MA"), (22, "PI"), (23, "CE"), (24, "RN"), (25, "PB"), (26, "PE"), (27, "AL"),
    (28, "SE"), (29, "BA"), (31, "MG"), (32, "ES"), (33, "RJ"), (35, "SP"), (41, "PR"),
    (42, "SC"), (43, "RS"), (50, "MS"), (51, "MT"), (52, "GO"), (53, "DF"),
];

/// People and income of a census sector.
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
pub struct Sector {
    pub people: u32,
    /// Private homes, lived in or not.
    pub homes: u32,
    /// Mean monthly income of the person responsible for each home, in reais of 2022.
    pub income: Option<f32>,
}

fn agent() -> ureq::Agent {
    // No limit for the whole answer: the file of São Paulo has 180 MB.
    ureq::AgentBuilder::new()
        .timeout_connect(Duration::from_secs(20))
        .timeout_read(Duration::from_secs(60))
        .user_agent("projetista")
        .build()
}

/// The name of a published file: IBGE puts a date in some, which changes with each correction.
fn listed(folder: &str, pattern: &str) -> Result<String> {
    let page = agent()
        .get(&format!("{folder}/"))
        .call()
        .context("IBGE_DOWN: could not reach IBGE")?
        .into_string()
        .context("IBGE_DOWN: IBGE stopped answering")?;
    find_link(&page, pattern).context("NO_CENSUS: IBGE has no such file")
}

fn find_link(page: &str, pattern: &str) -> Option<String> {
    let link = Regex::new(&format!(r#"href="({pattern})""#)).ok()?;
    link.captures_iter(page).map(|c| c[1].to_string()).max() // the newest date
}

/// A file fetched before, and whole.
fn is_kept(file: &Path) -> bool {
    File::open(file).is_ok_and(|f| zip::ZipArchive::new(f).is_ok())
}

/// Fetches a zip to `file`. A download that stops half way goes on from there.
fn fetch(url: &str, file: &Path) -> Result<()> {
    if let Some(dir) = file.parent() {
        fs::create_dir_all(dir)?;
    }
    // Under its own name first, so two runs at once cannot write the same file.
    let partial = file.with_extension(format!("{}.part", std::process::id()));
    let result = download(url, &partial).and_then(|()| {
        if !is_kept(&partial) {
            bail!("IBGE_DOWN: the file from IBGE is damaged");
        }
        Ok(fs::rename(&partial, file)?)
    });
    if result.is_err() {
        let _ = fs::remove_file(&partial);
    }
    result
}

fn download(url: &str, partial: &Path) -> Result<()> {
    let mut out = File::create(partial)?;
    let mut done = 0;
    let mut last = None;
    for _ in 0..3 {
        match download_from(url, &mut out, &mut done) {
            Ok(()) => return Ok(()),
            Err(error) => last = Some(error),
        }
        std::thread::sleep(Duration::from_secs(1));
    }
    Err(last.unwrap_or_else(|| anyhow::anyhow!("no answer")))
        .context("IBGE_DOWN: the download from IBGE did not finish")
}

fn download_from(url: &str, out: &mut File, done: &mut u64) -> Result<()> {
    let mut request = agent().get(url);
    if *done > 0 {
        request = request.set("Range", &format!("bytes={done}-"));
    }
    let answer = request.call()?;
    if *done > 0 && answer.status() != 206 {
        bail!("the download cannot go on from where it stopped");
    }
    let left: u64 = answer
        .header("Content-Length")
        .and_then(|n| n.parse().ok())
        .unwrap_or(0);
    let total = *done + left;
    let mut body = answer.into_reader();
    let mut piece = vec![0; 1 << 16];
    loop {
        crate::bdgd::report("homes_download", *done, total);
        let n = body.read(&mut piece)?;
        if n == 0 {
            break;
        }
        out.write_all(&piece[..n])?;
        *done += n as u64;
    }
    if *done < total {
        bail!("the download ended early");
    }
    Ok(())
}

/// The addresses of a municipality, by its IBGE code: a zip with one CSV.
pub fn addresses(code: u32, cache: &Path) -> Result<PathBuf> {
    let file = cache.join("homes").join(format!("{code}.zip"));
    if !is_kept(&file) {
        crate::bdgd::report("homes_find", 0, 0);
        let state = STATES
            .iter()
            .find(|s| s.0 == code / 100_000)
            .context("NO_CENSUS: this is not the code of a municipality")?;
        let folder = format!("{ADDRESSES}/{}_{}", state.0, state.1);
        let name = listed(&folder, &format!(r#"{code}_[^"/]+\.zip"#))?;
        fetch(&format!("{folder}/{name}"), &file)?;
    }
    Ok(file)
}

/// The census sectors of a municipality, by the 15 digits of their code.
pub fn sectors(code: u32, cache: &Path) -> Result<HashMap<u64, Sector>> {
    let dir = cache.join("homes");
    let own = dir.join(format!("{code}-sectors.json"));
    if let Some(kept) = fs::read(&own)
        .ok()
        .and_then(|b| serde_json::from_slice(&b).ok())
    {
        return Ok(kept);
    }
    // One file for the whole country each: kept, for the next municipalities.
    let mut files = Vec::new();
    for (folder, name, pattern) in [
        (
            SECTORS,
            "sectors-people.zip",
            r#"Agregados_por_setores_basico_BR[^"/]*\.zip"#,
        ),
        (
            INCOME,
            "sectors-income.zip",
            r#"Agregados_por_setores_renda_responsavel_BR[^"/]*csv\.zip"#,
        ),
    ] {
        let file = dir.join(name);
        if !is_kept(&file) {
            fetch(&format!("{folder}/{}", listed(folder, pattern)?), &file)?;
        }
        files.push(file);
    }
    crate::bdgd::report("homes_census", 0, 0);
    let mut out: HashMap<u64, Sector> = HashMap::new();
    rows(
        &files[0],
        code,
        ["v0001", "v0003"],
        |sector, [people, homes]| {
            let s = out.entry(sector).or_default();
            s.people = people.unwrap_or(0.0) as u32;
            s.homes = homes.unwrap_or(0.0) as u32;
        },
    )?;
    rows(&files[1], code, ["v06004"], |sector, [income]| {
        out.entry(sector).or_default().income = income.map(|v| v as f32);
    })?;
    fs::write(&own, serde_json::to_vec(&out)?)?;
    Ok(out)
}

/// Reads some columns of the rows of one municipality in a zipped CSV of the whole country.
fn rows<const N: usize>(
    file: &Path,
    code: u32,
    columns: [&str; N],
    mut each: impl FnMut(u64, [Option<f64>; N]),
) -> Result<()> {
    let mut zip = zip::ZipArchive::new(File::open(file)?)?;
    let mut csv = table(zip.by_index(0)?, true);
    let head = csv.byte_headers()?.clone();
    let find = |name: &str| {
        head.iter()
            .position(|h| h.eq_ignore_ascii_case(name.as_bytes()))
            .with_context(|| format!("NO_CENSUS: the census table has no column {name}"))
    };
    let key = find("CD_SETOR")?;
    let mut at = [0; N];
    for (place, name) in at.iter_mut().zip(columns) {
        *place = find(name)?;
    }
    let start = code.to_string();
    let mut row = csv::ByteRecord::new();
    while csv.read_byte_record(&mut row)? {
        let sector = row.get(key).unwrap_or_default();
        if !sector.starts_with(start.as_bytes()) {
            continue;
        }
        // Numbers IBGE keeps back, not to identify anyone, are written "X" or ".".
        let number = |i: usize| -> Option<f64> {
            let text = std::str::from_utf8(row.get(i)?).ok()?;
            text.replace(',', ".").parse().ok()
        };
        each(sector_code(sector), at.map(number));
    }
    Ok(())
}

pub(super) fn table<R: Read>(from: R, quoted: bool) -> csv::Reader<R> {
    csv::ReaderBuilder::new()
        .delimiter(b';')
        .quoting(quoted)
        .flexible(true)
        .buffer_capacity(1 << 18)
        .from_reader(from)
}

/// Every side of every block of a municipality, from the file of its state.
pub fn faces(code: u32, cache: &Path) -> Result<Vec<Face>> {
    let file = cache.join("homes").join(format!("{code}-faces.zip"));
    if !is_kept(&file) {
        crate::bdgd::report("homes_blocks", 0, 0);
        let state = STATES
            .iter()
            .find(|s| s.0 == code / 100_000)
            .context("NO_CENSUS: this is not the code of a municipality")?
            .1;
        let url = format!("{FACES}/{state}_faces_de_logradouros_2022_json.zip");
        let mut zip = crate::bdgd::open_zip(&url)?;
        let name = zip
            .file_names()
            .filter_map(Result::ok)
            .find(|name| name.contains(&format!("{code}_")))
            .map(|name| name.to_string())
            .context("NO_CENSUS: IBGE has no blocks for this city")?;
        let partial = file.with_extension(format!("{}.part", std::process::id()));
        let mut out = zip::ZipWriter::new(File::create(&partial)?);
        out.raw_copy_file(zip.by_name(&name)?)?;
        out.finish()?;
        fs::rename(&partial, &file)?;
    }
    let mut zip = zip::ZipArchive::new(File::open(&file)?)?;
    let mut text = Vec::new();
    zip.by_index(0)?.read_to_end(&mut text)?;
    read_faces(&text)
}

fn read_faces(text: &[u8]) -> Result<Vec<Face>> {
    #[derive(Deserialize)]
    struct All {
        features: Vec<Feature>,
    }
    #[derive(Deserialize)]
    struct Feature {
        geometry: Option<Line>,
        properties: Codes,
    }
    #[derive(Deserialize)]
    struct Line {
        #[serde(rename = "type")]
        kind: String,
        coordinates: Value,
    }
    #[derive(Deserialize)]
    struct Codes {
        #[serde(rename = "CD_SETOR", default)]
        sector: String,
        #[serde(rename = "CD_QUADRA", default)]
        block: Option<String>,
        #[serde(rename = "CD_FACE", default)]
        face: Option<String>,
    }
    let all: All = serde_json::from_slice(text).context("NO_CENSUS: the blocks are unreadable")?;
    let mut out = Vec::new();
    for feature in all.features {
        let number = |text: &Option<String>| text.as_ref().and_then(|t| t.trim().parse().ok());
        let (Some(line), Some(block), Some(face)) = (
            feature.geometry,
            number(&feature.properties.block),
            number(&feature.properties.face),
        ) else {
            continue; // a railway, a river or a street without addresses
        };
        let lines: Vec<Vec<Pt>> = if line.kind == "MultiLineString" {
            serde_json::from_value(line.coordinates)?
        } else {
            vec![serde_json::from_value(line.coordinates)?]
        };
        out.extend(lines.into_iter().filter(|l| l.len() > 1).map(|line| Face {
            sector: sector_code(feature.properties.sector.as_bytes()),
            block,
            face,
            line,
        }));
    }
    Ok(out)
}

/// The digits of a sector's code; the CNEFE adds a letter after them.
pub(super) fn sector_code(text: &[u8]) -> u64 {
    text.iter()
        .take_while(|c| c.is_ascii_digit())
        .take(15)
        .fold(0, |n, c| n * 10 + u64::from(c - b'0'))
}

/// Every municipality of Brazil: code, name and state.
pub fn towns(cache: &Path) -> Result<Vec<(u32, String, String)>> {
    let file = cache.join("homes").join("towns.json");
    if let Some(kept) = fs::read(&file)
        .ok()
        .and_then(|b| serde_json::from_slice::<Vec<_>>(&b).ok())
        .filter(|list| !list.is_empty())
    {
        return Ok(kept);
    }
    let all: Value = agent()
        .get(TOWNS)
        .call()
        .context("IBGE_DOWN: could not reach IBGE")?
        .into_json()
        .context("IBGE_DOWN: IBGE sent something unreadable")?;
    let list: Vec<(u32, String, String)> = all
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|town| {
            Some((
                town["municipio-id"].as_u64()? as u32,
                town["municipio-nome"].as_str()?.to_string(),
                town["UF-sigla"].as_str()?.to_string(),
            ))
        })
        .collect();
    if list.is_empty() {
        bail!("IBGE_DOWN: IBGE sent an empty list of municipalities");
    }
    if let Some(dir) = file.parent() {
        fs::create_dir_all(dir)?;
    }
    fs::write(&file, serde_json::to_vec(&list)?)?;
    Ok(list)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_newest_edition_is_taken() {
        let page = r#"<a href="Agregados_basico_BR_20250417.zip">x</a>
            <a href="Agregados_basico_BR_20260520.zip">x</a> <a href="Agregados_cor_BR.zip">x</a>"#;
        assert_eq!(
            find_link(page, r#"Agregados_basico_BR[^"/]*\.zip"#).as_deref(),
            Some("Agregados_basico_BR_20260520.zip")
        );
        assert_eq!(find_link(page, r#"Outro[^"/]*\.zip"#), None);
    }

    #[test]
    fn the_sides_of_the_blocks_are_read() {
        let text = r#"{"features":[
            {"geometry":{"type":"LineString","coordinates":[[-44.5,-20.1],[-44.6,-20.2]]},"properties":{"CD_SETOR":"313380805000001P"}},
            {"geometry":{"type":"LineString","coordinates":[[-44.5,-20.1],[-44.6,-20.2]]},
             "properties":{"CD_SETOR":"313380805000001P","CD_QUADRA":"003","CD_FACE":"002","NM_LOG":"X"}}]}"#;
        let faces = read_faces(text.as_bytes()).unwrap();
        assert_eq!(faces.len(), 1);
        assert_eq!(
            (faces[0].sector, faces[0].block, faces[0].face),
            (313_380_805_000_001, 3, 2)
        );
        assert_eq!(faces[0].line[1], (-44.6, -20.2));
    }

    #[test]
    fn sector_codes_lose_their_letter() {
        assert_eq!(sector_code(b"313380805000173P"), 313_380_805_000_173);
        assert_eq!(sector_code(b"313380805000173"), 313_380_805_000_173);
    }
}
