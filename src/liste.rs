//! Die Odoo-Liste (Excel) einlesen.
use anyhow::{bail, Context, Result};
use calamine::{open_workbook_auto, Data, Range, Reader};
use indexmap::IndexMap;
use regex::Regex;
use std::collections::HashMap;
use std::path::Path;

pub type Zeile = Vec<Data>;

pub fn text(d: &Data) -> String {
    match d {
        Data::Empty => String::new(),
        Data::Float(f) if f.fract() == 0.0 => format!("{f:.1}"),
        Data::Bool(b) => if *b { "WAHR" } else { "FALSCH" }.into(),
        d => d.to_string(),
    }
}

pub struct Produkt {
    pub zeile: Zeile,
    pub name: String,
    pub id: String,
    pub kategorie: String,
    pub attribut: String,
}
impl Produkt {
    pub fn oberkategorie(&self) -> &str {
        ober(&self.kategorie)
    }
}
pub fn ober(kategorie: &str) -> &str {
    kategorie.split(" / ").next().unwrap_or("")
}

#[derive(Default, Clone)]
pub struct Attribut {
    pub id: String,
    /// (Wert, variantID)
    pub werte: Vec<(String, String)>,
}

/// Zeile aus dem Blatt "Ignore": Name im Spiel, Name in Odoo, External ID. Die letzten beiden duerfen fehlen.
#[derive(Clone, Debug, Default)]
pub struct Ignoriert {
    /// Zeilennummer in der Tabelle
    pub zeile: usize,
    pub spiel: String,
    pub odoo: String,
    pub id: String,
}

pub struct Liste {
    pub ignoriert: Vec<Ignoriert>,
    pub blaetter: HashMap<String, Range<Data>>,
    pub produkte: Vec<Produkt>,
    pub attribute: IndexMap<String, Attribut>,
    /// (Parent, Kategorie)
    pub kategorien: Vec<(String, String)>,
}

pub const PRODUCTS: &str = "Products";
pub const ATTRIBUTE: &str = "Attributes & Variants";
pub const KATEGORIEN: &str = "Kategorien";
pub const IGNORE: &str = "Ignore";
pub const WEITERE: [&str; 2] = ["Ecommerce Kategorien", "Tags"];

pub fn zeilen(r: &Range<Data>, ab: u32) -> Vec<Zeile> {
    let Some((h, b)) = r.end() else { return vec![] };
    (ab..=h)
        .map(|z| (0..=b).map(|s| r.get_value((z, s)).cloned().unwrap_or_default()).collect::<Zeile>())
        .filter(|z| z.iter().any(|d| *d != Data::Empty))
        .collect()
}

fn lese_ignoriert(r: &Range<Data>) -> Vec<Ignoriert> {
    let feld = |z: u32, s: u32| r.get_value((z, s)).map(text).unwrap_or_default().trim().to_owned();
    let bis = r.end().map_or(0, |e| e.0);
    let zeile = |z| Ignoriert { zeile: z as usize + 1, spiel: feld(z, 0), odoo: feld(z, 1), id: feld(z, 2) };
    (1..=bis).map(zeile).filter(|i| !i.spiel.is_empty()).collect()
}

impl Liste {
    pub fn lese(pfad: &Path) -> Result<Self> {
        let mut wb = open_workbook_auto(pfad).with_context(|| format!("{} lässt sich nicht als Excel-Datei öffnen", pfad.display()))?;
        let mut blaetter = HashMap::new();
        for n in wb.sheet_names() {
            blaetter.insert(n.clone(), wb.worksheet_range(&n).with_context(|| format!("Blatt „{n}“ ist nicht lesbar"))?);
        }
        for n in [PRODUCTS, ATTRIBUTE, KATEGORIEN] {
            if !blaetter.contains_key(n) {
                bail!("Das Blatt „{n}“ fehlt. Bitte die ganze Mappe exportieren (Datei → Herunterladen → Microsoft Excel).");
            }
        }
        let feld = |z: &Zeile, i: usize| z.get(i).map(text).unwrap_or_default();
        let mut produkte = vec![];
        for mut z in zeilen(&blaetter[PRODUCTS], 1) {
            z.resize(14, Data::Empty);
            if feld(&z, 0).is_empty() {
                continue;
            }
            produkte.push(Produkt { name: feld(&z, 0), id: feld(&z, 1), kategorie: feld(&z, 2), attribut: feld(&z, 12).trim().into(), zeile: z });
        }
        if produkte.is_empty() || !produkte.iter().any(|p| p.id.starts_with("productid")) {
            bail!("Im Blatt „Products“ stehen keine Produkte mit External ID „productid…“ in Spalte B.");
        }
        let mut attribute: IndexMap<String, Attribut> = IndexMap::new();
        let mut aktuell = String::new();
        for z in zeilen(&blaetter[ATTRIBUTE], 1) {
            let name = feld(&z, 0);
            if !name.is_empty() {
                aktuell = name.trim().into();
                attribute.insert(aktuell.clone(), Attribut { id: feld(&z, 1), werte: vec![] });
            }
            if !feld(&z, 7).is_empty() {
                if let Some(a) = attribute.get_mut(&aktuell) {
                    a.werte.push((feld(&z, 6).trim().into(), feld(&z, 7)));
                }
            }
        }
        let kategorien = zeilen(&blaetter[KATEGORIEN], 1).iter().map(|z| (feld(z, 1), feld(z, 2))).collect();
        let ignoriert = blaetter.iter().find(|(n, _)| n.trim().eq_ignore_ascii_case(IGNORE)).map(|(_, r)| lese_ignoriert(r)).unwrap_or_default();
        Ok(Self { ignoriert, blaetter, produkte, attribute, kategorien })
    }
    pub fn varianten(&self, p: &Produkt) -> &[(String, String)] {
        self.attribute.get(&p.attribut).map_or(&[], |a| &a.werte)
    }
}

/// Hoechste Nummer am Ende der IDs, z. B. productid002680 -> 2680
pub fn max_id<'a>(ids: impl Iterator<Item = &'a str>) -> u64 {
    let r = Regex::new(r"\d+$").unwrap();
    ids.filter_map(|s| r.find(s)?.as_str().parse().ok()).max().unwrap_or(0)
}
