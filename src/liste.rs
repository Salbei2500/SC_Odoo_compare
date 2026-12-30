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
    /// Varianten, denen in der Liste die External ID fehlt
    pub ohne_id: Vec<String>,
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
        Self::aus_blaettern(blaetter)
    }
    pub fn aus_blaettern(blaetter: HashMap<String, Range<Data>>) -> Result<Self> {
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
                attribute.insert(aktuell.clone(), Attribut { id: feld(&z, 1), ..Default::default() });
            }
            if !feld(&z, 7).is_empty() {
                if let Some(a) = attribute.get_mut(&aktuell) {
                    a.werte.push((feld(&z, 6).trim().into(), feld(&z, 7)));
                }
            } else if let Some(a) = attribute.get_mut(&aktuell).filter(|_| !feld(&z, 6).is_empty()) {
                a.ohne_id.push(feld(&z, 6).trim().into());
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

impl Liste {
    /// Kopfzeile eines Blatts, wie sie in der Liste steht
    pub fn kopf(&self, blatt: &str) -> Vec<String> {
        let Some(r) = self.blaetter.get(blatt) else { return vec![] };
        let mut k: Vec<String> = (0..=r.end().map_or(0, |e| e.1)).map(|j| r.get_value((0, j)).map(text).unwrap_or_default()).collect();
        while k.last().is_some_and(String::is_empty) {
            k.pop();
        }
        k
    }
    /// Dinge, an denen ein Import in Odoo scheitert
    pub fn auffaelligkeiten(&self) -> Vec<String> {
        let mut w = vec![];
        let mut namen: IndexMap<&str, Vec<&str>> = IndexMap::new();
        for p in &self.produkte {
            namen.entry(&p.id).or_default().push(&p.name);
        }
        let doppelt = namen.into_iter().filter(|(id, n)| !id.is_empty() && n.len() > 1);
        w.extend(doppelt.map(|(id, n)| format!("Doppelte External ID {id} in Products: {}.", n.join(", "))));
        let mit = |f: &dyn Fn(&Produkt) -> bool| self.produkte.iter().filter(|p| f(p)).map(|p| p.name.as_str()).collect::<Vec<_>>().join(", ");
        let ohne = mit(&|p| !p.attribut.is_empty() && !self.attribute.contains_key(&p.attribut));
        if !ohne.is_empty() {
            w.push(format!("Das Attribut in Spalte M fehlt im Blatt Attributes & Variants bei: {ohne}."));
        }
        let umbruch = mit(&|p| text(&p.zeile[13]).contains(['\n', '\r']));
        if !umbruch.is_empty() {
            w.push(format!("Zeilenumbruch in den Varianten-IDs (Spalte N), der Odoo-Import scheitert daran bei: {umbruch}."));
        }
        let mut attribut = String::new();
        let mut ohne_id = vec![];
        for z in self.blaetter.get(ATTRIBUTE).map(|r| zeilen(r, 1)).unwrap_or_default() {
            let feld = |i: usize| z.get(i).map(text).unwrap_or_default();
            if !feld(0).is_empty() {
                attribut = feld(0).trim().to_owned();
            }
            if !feld(6).is_empty() && feld(7).trim().is_empty() {
                ohne_id.push(format!("{attribut} / {}", feld(6)));
            }
        }
        if !ohne_id.is_empty() {
            w.push(format!("Variante ohne External ID im Blatt Attributes & Variants: {}.", ohne_id.join(", ")));
        }
        w
    }
}

/// Hoechste Nummer am Ende der IDs, z. B. productid002680 -> 2680
pub fn max_id<'a>(ids: impl Iterator<Item = &'a str>) -> u64 {
    let r = Regex::new(r"\d+$").unwrap();
    ids.filter_map(|s| r.find(s)?.as_str().parse().ok()).max().unwrap_or(0)
}
