//! External IDs der Liste pruefen: doppelt, fehlend, mit Leerzeichen oder Umbruechen, Verweise ins Leere.
use crate::entscheidung::sauber;
use crate::liste::*;
use crate::nummern::Nummern;
use std::collections::{BTreeMap, HashMap, HashSet};

const ECOMMERCE: &str = WEITERE[0];
const TAGS: &str = WEITERE[1];

/// Spalte mit External IDs. Spalten zaehlen ab 0.
struct IdSpalte {
    blatt: &'static str,
    spalte: u32,
    /// steht hier etwas, muss es auch eine ID geben
    name: u32,
    praefix: &'static str,
    breite: usize,
}
const SPALTEN: [IdSpalte; 6] = [
    IdSpalte { blatt: PRODUCTS, spalte: 1, name: 0, praefix: "productid", breite: 6 },
    IdSpalte { blatt: ATTRIBUTE, spalte: 1, name: 0, praefix: "attributeID", breite: 7 },
    IdSpalte { blatt: ATTRIBUTE, spalte: 7, name: 6, praefix: "variantID", breite: 7 },
    IdSpalte { blatt: KATEGORIEN, spalte: 0, name: 2, praefix: "katergorieid", breite: 5 },
    IdSpalte { blatt: ECOMMERCE, spalte: 0, name: 2, praefix: "ecomkatid", breite: 7 },
    IdSpalte { blatt: TAGS, spalte: 0, name: 1, praefix: "ecomtagid", breite: 3 },
];
/// (Blatt, Spalte ab 0) aller ID-Spalten
pub fn id_spalten() -> impl Iterator<Item = (&'static str, u32)> {
    SPALTEN.iter().map(|s| (s.blatt, s.spalte))
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Sorte {
    Doppelt,
    Fehlt,
    Unsauber,
    /// Nur Hinweis, nicht automatisch loesbar
    Verweis,
}
#[derive(Clone, Debug)]
pub struct Stelle {
    /// Index in SPALTEN
    art: usize,
    pub blatt: &'static str,
    /// Zeile wie im Sheet, ab 1
    pub zeile: u32,
    pub name: String,
    /// bei Varianten das Attribut
    attribut: String,
    roh: String,
}
#[derive(Clone, Debug)]
pub struct Problem {
    pub sorte: Sorte,
    pub id: String,
    pub stellen: Vec<Stelle>,
    /// Bei doppelten IDs: wer sie behalten darf (Index in stellen)
    pub behaelt: usize,
    pub text: String,
}

/// Eine Zelle, die sich aendert. Zeile und Spalte ab 1, wie im Sheet.
#[derive(Clone, Debug, PartialEq)]
pub struct Zelle {
    pub blatt: &'static str,
    pub zeile: u32,
    pub spalte: u32,
    pub alt: String,
    pub neu: String,
    pub grund: String,
}
#[derive(Default)]
pub struct Korrektur {
    pub zellen: Vec<Zelle>,
    /// Produkt (Index) -> neue Varianten-IDs fuer Spalte N
    pub werte: BTreeMap<usize, Vec<String>>,
    pub neue_ids: Vec<String>,
}

pub fn roh(liste: &Liste, blatt: &str, zeile: u32, spalte: u32) -> String {
    liste.blaetter.get(blatt).and_then(|r| r.get_value((zeile, spalte))).map(text).unwrap_or_default()
}
pub fn letzte_zeile(liste: &Liste, blatt: &str) -> u32 {
    liste.blaetter.get(blatt).and_then(|r| r.end()).map_or(0, |e| e.0)
}
fn ohne_leer(t: &str) -> String {
    t.split_whitespace().collect()
}
/// Zeile (ab 1) jedes Produkts, in der Reihenfolge von liste.produkte
pub fn produktzeilen(liste: &Liste) -> Vec<u32> {
    (1..=letzte_zeile(liste, PRODUCTS)).filter(|z| !roh(liste, PRODUCTS, *z, 0).is_empty()).map(|z| z + 1).collect()
}
/// IDs aus Spalte N
pub fn werte_ids(t: &str) -> Vec<String> {
    let mut aus: Vec<String> = vec![];
    for id in t.split(',').map(ohne_leer).filter(|i| !i.is_empty()) {
        if !aus.contains(&id) {
            aus.push(id);
        }
    }
    aus
}
fn alle_stellen(liste: &Liste) -> Vec<Stelle> {
    let mut aus = vec![];
    for (art, s) in SPALTEN.iter().enumerate() {
        let mut attribut = String::new();
        for z in 1..=letzte_zeile(liste, s.blatt) {
            if s.blatt == ATTRIBUTE && !roh(liste, ATTRIBUTE, z, 0).is_empty() {
                attribut = roh(liste, ATTRIBUTE, z, 0).trim().to_owned();
            }
            let (id, name) = (roh(liste, s.blatt, z, s.spalte), sauber(&roh(liste, s.blatt, z, s.name)));
            if id.trim().is_empty() && name.is_empty() {
                continue;
            }
            let name = if s.name == 6 { format!("{attribut}: {name}") } else { name };
            aus.push(Stelle { art, blatt: s.blatt, zeile: z + 1, name, attribut: attribut.clone(), roh: id });
        }
    }
    aus
}
/// Alle External IDs, die es in der Liste schon gibt
pub fn vergeben(liste: &Liste) -> HashSet<String> {
    alle_stellen(liste).iter().map(|s| ohne_leer(&s.roh)).filter(|i| !i.is_empty()).collect()
}

pub fn pruefe(liste: &Liste) -> Vec<Problem> {
    let mut aus = vec![];
    let mut nach_id: indexmap::IndexMap<String, Vec<Stelle>> = indexmap::IndexMap::new();
    let mut attribut_von: HashMap<String, String> = HashMap::new();
    for s in alle_stellen(liste) {
        let id = ohne_leer(&s.roh);
        if id.is_empty() {
            aus.push(Problem { sorte: Sorte::Fehlt, id, text: format!("{} hat keine External ID", s.name), stellen: vec![s], behaelt: 0 });
            continue;
        }
        if id != s.roh {
            aus.push(Problem { sorte: Sorte::Unsauber, id: id.clone(), text: format!("Leerzeichen oder Zeilenumbruch in der External ID von {}", s.name), stellen: vec![s.clone()], behaelt: 0 });
        }
        if s.art == 2 {
            attribut_von.entry(id.clone()).or_insert_with(|| s.attribut.clone());
        }
        nach_id.entry(id).or_default().push(s);
    }
    // Eine External ID darf es in Odoo ueber alle Blaetter hinweg nur einmal geben
    for (id, stellen) in nach_id.into_iter().filter(|(_, s)| s.len() > 1) {
        let namen: Vec<&str> = stellen.iter().map(|s| s.name.as_str()).collect();
        aus.push(Problem { sorte: Sorte::Doppelt, text: format!("{id} ist {}× vergeben: {}", stellen.len(), namen.join(", ")), id, stellen, behaelt: 0 });
    }
    let verweis = |zeile, name: &str, id: &str, text| Problem { sorte: Sorte::Verweis, id: id.into(), stellen: vec![Stelle { art: 0, blatt: PRODUCTS, zeile, name: name.into(), attribut: String::new(), roh: String::new() }], behaelt: 0, text };
    for (p, zeile) in liste.produkte.iter().zip(produktzeilen(liste)) {
        let (name, n) = (sauber(&p.name), text(&p.zeile[13]));
        if n.contains(char::is_whitespace) {
            let s = Stelle { art: 0, blatt: PRODUCTS, zeile, name: name.clone(), attribut: "N".into(), roh: n.clone() };
            aus.push(Problem { sorte: Sorte::Unsauber, id: p.id.clone(), text: format!("Leerzeichen oder Zeilenumbruch in den Varianten-IDs (Spalte N) von {name}"), stellen: vec![s], behaelt: 0 });
        }
        if !p.attribut.is_empty() && !liste.attribute.contains_key(&p.attribut) {
            aus.push(verweis(zeile, &name, &p.id, format!("{name}: Das Attribut „{}“ fehlt im Blatt Attributes & Variants", p.attribut)));
            continue;
        }
        for id in werte_ids(&n) {
            match attribut_von.get(&id) {
                None => aus.push(verweis(zeile, &name, &id, format!("{name}: Die Variante {id} gibt es nicht"))),
                Some(a) if *a != p.attribut => aus.push(verweis(zeile, &name, &id, format!("{name}: Die Variante {id} gehört zum Attribut „{a}“, nicht zu „{}“", p.attribut))),
                _ => {}
            }
        }
    }
    aus.sort_by_key(|p| p.sorte as u8);
    aus
}

/// Neue IDs fuer doppelte und fehlende, saubere Schreibweise fuer die anderen. Verweise ziehen mit um.
pub fn korrigiere(liste: &Liste, probleme: &[Problem], nummern: &[&Nummern]) -> Korrektur {
    let mut k = Korrektur::default();
    let belegt = vergeben(liste);
    let mut hoechste: HashMap<&str, u64> = HashMap::new();
    let mut frei = |art: usize| {
        let s = &SPALTEN[art];
        let n = hoechste.entry(s.praefix).or_insert_with(|| {
            let aus_liste = max_id(belegt.iter().map(String::as_str).filter(|i| i.starts_with(s.praefix)));
            nummern.iter().map(|n| n.hoechste(s.praefix)).fold(aus_liste, u64::max)
        });
        *n += 1;
        format!("{}{:0b$}", s.praefix, n, b = s.breite)
    };
    let mut werte: BTreeMap<usize, Vec<String>> = BTreeMap::new();
    let bisher = |i: usize| werte_ids(&text(&liste.produkte[i].zeile[13]));
    let zeilen = produktzeilen(liste);
    let zelle = |s: &Stelle, neu: &str, grund: &str| Zelle { blatt: s.blatt, zeile: s.zeile, spalte: SPALTEN[s.art].spalte + 1, alt: s.roh.clone(), neu: neu.into(), grund: format!("{}: {grund}", s.name) };
    let mut neu_vergeben: HashSet<(&str, u32, usize)> = HashSet::new();
    for p in probleme {
        let betroffen: Vec<&Stelle> = match p.sorte {
            Sorte::Verweis => continue,
            Sorte::Doppelt => p.stellen.iter().enumerate().filter(|(i, _)| *i != p.behaelt).map(|(_, s)| s).collect(),
            Sorte::Fehlt => p.stellen.iter().collect(),
            Sorte::Unsauber => continue,
        };
        // Behaelt eine Variante desselben Attributs die alte ID, bleibt der Verweis darauf stehen
        let bleibt = |s: &Stelle| p.sorte == Sorte::Doppelt && p.stellen[p.behaelt].art == 2 && p.stellen[p.behaelt].attribut == s.attribut;
        for s in betroffen {
            let id = frei(s.art);
            let grund = if p.sorte == Sorte::Doppelt { "doppelte External ID, bekommt eine neue" } else { "fehlende External ID" };
            k.zellen.push(zelle(s, &id, grund));
            neu_vergeben.insert((s.blatt, s.zeile, s.art));
            if s.art == 2 {
                for i in (0..liste.produkte.len()).filter(|i| liste.produkte[*i].attribut == s.attribut) {
                    let w = werte.entry(i).or_insert_with(|| bisher(i));
                    match w.iter().position(|x| !p.id.is_empty() && *x == p.id) {
                        Some(j) if !bleibt(s) => w[j] = id.clone(),
                        Some(j) => w.insert(j + 1, id.clone()),
                        None if p.sorte == Sorte::Fehlt => w.push(id.clone()),
                        None => {}
                    }
                }
            }
            if s.art == 4 && p.sorte == Sorte::Doppelt {
                // Unterkategorien nennen ihre Elternkategorie mit ID und Name
                for z in 1..=letzte_zeile(liste, ECOMMERCE) {
                    let alt = roh(liste, ECOMMERCE, z, 1);
                    if ohne_leer(&alt) == p.id && sauber(&roh(liste, ECOMMERCE, z, 4)) == s.name {
                        k.zellen.push(Zelle { blatt: ECOMMERCE, zeile: z + 1, spalte: 2, alt, neu: id.clone(), grund: format!("Elternkategorie {} hat eine neue External ID", s.name) });
                    }
                }
            }
            k.neue_ids.push(id);
        }
    }
    for p in probleme.iter().filter(|p| p.sorte == Sorte::Unsauber) {
        for s in &p.stellen {
            if s.attribut == "N" && s.art == 0 {
                if let Some(i) = zeilen.iter().position(|z| *z == s.zeile) {
                    werte.entry(i).or_insert_with(|| bisher(i));
                }
            } else if !neu_vergeben.contains(&(s.blatt, s.zeile, s.art)) {
                k.zellen.push(zelle(s, &p.id, "External ID ohne Leerzeichen und Umbruch"));
            }
        }
    }
    k.werte = werte;
    k
}
