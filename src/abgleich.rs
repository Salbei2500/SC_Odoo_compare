//! Vergleich: was ist schon da, was fehlt, was ist unsicher. Danach Trennung in Produkt und Variante.
use crate::daten::{Item, Schiff};
use crate::liste::{ober, Liste, Produkt};
use crate::namen::*;
use crate::regeln::*;
use indexmap::IndexMap;
use regex::Regex;
use std::collections::{HashMap, HashSet};
use std::sync::LazyLock;

/// Zaehler, der bei Gleichstand den zuerst gesehenen Wert nimmt
#[derive(Default)]
pub struct Zaehler<T: std::hash::Hash + Eq>(IndexMap<T, usize>);
impl<T: std::hash::Hash + Eq> Zaehler<T> {
    pub fn plus(&mut self, t: T) {
        *self.0.entry(t).or_default() += 1;
    }
    pub fn haeufigster(&self) -> Option<&T> {
        let max = *self.0.values().max()?;
        self.0.iter().find(|(_, n)| **n == max).map(|(t, _)| t)
    }
}

pub struct Fund {
    pub item: Item,
    pub kategorie: String,
}
pub struct Unsicher {
    pub item: Item,
    pub kategorie: String,
    /// Produkt und Variante, falls es doch ein eigenes Item ist
    pub aufteilung: (String, Option<String>),
    pub vermutlich: String,
    /// Index in liste.produkte
    pub produkt: usize,
    pub grund: &'static str,
}
pub struct Gruppe {
    pub produkt: String,
    pub kategorie: String,
    pub varianten: Vec<(Option<String>, Fund)>,
}
pub struct Abgleich {
    pub neue: Vec<Gruppe>,
    /// Index des vorhandenen Produkts -> fehlende Varianten
    pub ergaenzungen: IndexMap<usize, Vec<(String, Item)>>,
    pub unsicher: Vec<Unsicher>,
    /// Vorhanden, nur anders geschrieben
    pub erkannt: Vec<Unsicher>,
    /// Anzahl der Items, die ueber das Blatt "Ignore" zugeordnet sind
    pub ignoriert: usize,
    /// Auffaelligkeiten in der Liste
    pub warnungen: Vec<String>,
    pub items: usize,
    pub vorhanden: usize,
}

type WurzelProdukt = HashMap<(String, bool, String), Zaehler<usize>>;

fn ist_waffe(typ: &str) -> bool {
    typ == "WeaponPersonal" || typ == "WeaponAttachment"
}

impl Abgleich {
    pub fn rechne(liste: &Liste, items: Vec<Item>, schiffe: &[Schiff]) -> Self {
        // "Default" ist das Grundprodukt ohne Zusatz. Steht im Produktnamen schon eine Variante in Anfuehrungszeichen,
        // tritt die jeweilige Variante an deren Stelle: TBF-4 "Balefire" Combat Knife + "Sunspike" = TBF-4 Combat Knife "Sunspike"
        let voll = |p: &Produkt, v: &str| match zitat(&p.name) {
            _ if v.eq_ignore_ascii_case("default") => p.name.clone(),
            Some((ohne, _)) => format!("{ohne} {v}"),
            None => format!("{} {v}", p.name),
        };
        // ---- Index der eigenen Liste
        let mut im_spiel: HashMap<&Worte, usize> = HashMap::new();
        for x in &items {
            *im_spiel.entry(&x.worte).or_default() += 1;
        }
        let mut erstes: IndexMap<Worte, usize> = IndexMap::new();
        let mut alle: HashMap<Worte, Vec<usize>> = HashMap::new();
        let mut offen: Vec<(String, usize)> = vec![];
        let mut merke = |w: Worte, i: usize| {
            erstes.entry(w.clone()).or_insert(i);
            alle.entry(w).or_default().push(i);
        };
        let mut eigene_varianten = vec![];
        for (i, p) in liste.produkte.iter().enumerate() {
            let vs = liste.varianten(p);
            if vs.is_empty() {
                let w = worte(&p.name);
                if !im_spiel.contains_key(&w) {
                    offen.push((p.name.clone(), i));
                }
                merke(w, i);
                continue;
            }
            let mut treffer = false;
            for (v, _) in vs {
                let name = voll(p, v);
                let w = worte(&name);
                if im_spiel.contains_key(&w) {
                    treffer = true;
                } else {
                    offen.push((name, i));
                }
                merke(w, i);
                let nur = worte(v);
                if nur.len() > 2 {
                    merke(nur, i); // die Variante enthaelt schon den vollen Namen
                }
            }
            if !treffer {
                eigene_varianten.push(i); // Qualitaetsstufen, Mk1/Mk2 ...: kennt das Spiel nicht
            }
        }
        for i in eigene_varianten {
            let p = &liste.produkte[i];
            let w = worte(&p.name);
            if !im_spiel.contains_key(&w) {
                offen.push((p.name.clone(), i));
            }
            merke(w, i);
        }
        // ---- Treffer nur im passenden Bereich: "Torrent" (Quantum Drive) ist nicht "Torrent" (Laufaufsatz)
        let finde = |x: &Item| -> Option<usize> {
            alle.get(&x.worte)?.iter().copied().find(|&i| {
                let k = &liste.produkte[i].kategorie;
                let schiffsteil = k.starts_with("Ship Components");
                match komponente(&x.typ) {
                    None => !schiffsteil || x.typ == "FlightController",
                    Some(t) => *k == format!("Ship Components / {t}") || (schiffsteil && im_spiel[&x.worte] == 1),
                }
            })
        };
        let gefunden: Vec<Option<usize>> = items.iter().map(finde).collect();
        // ---- Blatt "Ignore": vom Benutzer bestaetigte Zuordnungen, Name im Spiel -> Produkt der Liste
        let mut warnungen = liste.auffaelligkeiten();
        let mut bestaetigt: HashMap<Worte, Option<usize>> = HashMap::new();
        let mut belegt: HashSet<Worte> = HashSet::new();
        for z in &liste.ignoriert {
            let (spiel, odoo) = (worte(&z.spiel), worte(&z.odoo));
            let nach_id = || liste.produkte.iter().position(|p| !z.id.is_empty() && (p.id == z.id || liste.varianten(p).iter().any(|(_, v)| *v == z.id)));
            let nach_name = || erstes.get(&odoo).copied().or_else(|| liste.produkte.iter().position(|p| !odoo.is_empty() && worte(&p.name) == odoo));
            let produkt = nach_name().or_else(nach_id);
            if !im_spiel.contains_key(&spiel) {
                warnungen.push(format!("Blatt Ignore, Zeile {}: „{}“ gibt es im Spiel nicht (Spalte „Name im Spiel“).", z.zeile, z.spiel));
            }
            if produkt.is_none() && !(z.odoo.is_empty() && z.id.is_empty()) {
                let was = if z.odoo.is_empty() { &z.id } else { &z.odoo };
                warnungen.push(format!("Blatt Ignore, Zeile {}: „{was}“ steht nicht in deiner Liste.", z.zeile));
            }
            belegt.insert(odoo);
            bestaetigt.insert(spiel, produkt);
        }
        let gleichnamig: HashSet<Worte> = im_spiel.iter().filter(|(_, n)| **n > 1).map(|(w, _)| (*w).clone()).collect();
        // ---- Kategorien aus den Treffern lernen
        let mut lern: HashMap<(String, Option<String>, Option<String>), Zaehler<String>> = HashMap::new();
        let mut wurzel_produkt = WurzelProdukt::new();
        let schluessel = |x: &Item| {
            let (t, s) = (x.typ.clone(), Some(x.subtyp.clone()));
            [(t.clone(), s.clone(), Some(x.itemtyp().unwrap_or("").to_owned())), (t.clone(), s, None), (t, None, None)]
        };
        for (x, i) in items.iter().zip(&gefunden) {
            let Some(i) = *i else { continue };
            for k in schluessel(x) {
                lern.entry(k).or_default().plus(liste.produkte[i].kategorie.clone());
            }
            if ist_waffe(&x.typ) {
                wurzel_produkt.entry((x.typ.clone(), x.subtyp == "Magazine", x.wurzel())).or_default().plus(i);
            }
        }
        let bekannte_kat = kategorienamen(liste);
        let schiff: HashMap<Worte, &Schiff> = schiffe.iter().map(|s| (worte(&s.name), s)).collect();
        let kategorie = |x: &Item| -> String {
            let (n, i) = (x.name.as_str(), x.itemtyp());
            if let Some(k) = feste_kategorie(&x.typ) {
                return k.into();
            }
            if x.typ == "WeaponGun" {
                if n.starts_with("MRX") {
                    return "Ship Weapons / PDC".into();
                }
                match i {
                    Some("Laser Cannon") if n.contains("Repeater") => return "Ship Weapons / Laser Repeater".into(),
                    Some(i) => {
                        let k = format!("Ship Weapons / {i}");
                        if bekannte_kat.contains(&k) {
                            return k;
                        }
                    }
                    None => {
                        for (w, k) in [("Beam", "Laser Beam"), ("Gatling", "Ballistic Gatling"), ("Repeater", "Laser Repeater")] {
                            if n.contains(w) {
                                return format!("Ship Weapons / {k}");
                            }
                        }
                    }
                }
            }
            let fest = if n == "Ramming Blade" {
                Some("Ship Weapons / Mounts")
            } else if n.contains("Ore Pod") {
                Some("Other / Container")
            } else if n.contains("Cryptokey") {
                Some("Gadgets / Keycards")
            } else if x.klasse.to_lowercase().starts_with("un_condiments") {
                Some("Consumables / Food")
            } else if n == "Cleever's Tool Set" {
                Some("Other / Collectibles")
            } else if x.subtyp != "Knife" {
                i.and_then(text_kategorie)
            } else {
                None
            };
            if let Some(k) = fest {
                return k.into();
            }
            if x.typ == "Commodity" {
                let erz = re!(r"\((Raw|R|Ore)\)|^Raw ").is_match(n);
                return if erz { "Commodities / Ore" } else { "Commodities / Refined" }.into();
            }
            if x.typ == "NOITEM_Vehicle" {
                // Sondermodell: Kategorie des Grundmodells uebernehmen
                let anfang = |s: &str| wortliste(s).into_iter().take(2).collect::<Vec<_>>();
                let a = anfang(n);
                let mut basis: Option<(usize, &str)> = None;
                for (w, &i) in &erstes {
                    let p = &liste.produkte[i];
                    if w.len() >= 2 && w.len() < x.worte.len() && w.is_subset(&x.worte)
                        && p.kategorie.starts_with("Ships / ") && p.kategorie != "Ships / Skin"
                        && basis.is_none_or(|(l, _)| w.len() > l) && anfang(&p.name) == a
                    {
                        basis = Some((w.len(), &p.kategorie));
                    }
                }
                if let Some((_, k)) = basis {
                    return k.into();
                }
                return match schiff.get(&x.worte).and_then(|s| s.rolle.as_deref()).filter(|r| !r.is_empty()) {
                    Some(r) => format!("Ships / {}", rolle(r)),
                    None => "Ships / Versatile".into(),
                };
            }
            schluessel(x).iter().find_map(|k| lern.get(k)?.haeufigster()).cloned().unwrap_or_else(|| "Other / Collectibles".into())
        };
        // ---- Fehlende Items: wirklich neu oder nur anders geschrieben?
        let offen_locker: Vec<Worte> = offen.iter().map(|(n, _)| locker(n)).collect();
        let mut nach_locker: HashMap<Worte, Vec<usize>> = HashMap::new();
        for (o, (n, _)) in offen.iter().enumerate() {
            nach_locker.entry(offen_locker[o].clone()).or_default().push(o);
            nach_locker.entry(locker(&ohne_klammer(n))).or_default().push(o);
        }
        let (mut neu, mut unsicher) = (vec![], vec![]);
        let mut vergeben: Vec<bool> = offen.iter().map(|(n, _)| belegt.contains(&worte(n))).collect();
        let anzahl = items.len();
        let zugeordnet: Vec<(Item, String)> = {
            let fehlt: Vec<Option<String>> = items.iter().zip(&gefunden).map(|(x, g)| g.is_none().then(|| kategorie(x))).collect();
            drop(im_spiel);
            items.iter().zip(fehlt).filter_map(|(x, k)| Some((x.clone(), k?))).collect()
        };
        // Erst die sicheren Faelle: gleiche Oberkategorie, gleichwertiger Name, Listeneintrag noch keinem Item zugeordnet.
        // "TrueDef-Pro Arms" ist "TruDef-Pro Arms" (Default), "Calva Racing Helmet" ist "Calva Helmet" (Default).
        let mut gleichwertige: HashMap<Worte, Vec<usize>> = HashMap::new();
        for (i, (n, _)) in offen.iter().enumerate() {
            gleichwertige.entry(gleichwertig(n)).or_default().push(i);
        }
        let basis = basisnamen(&items, liste, schiffe);
        let mut erkannt = vec![];
        let mut rest = vec![];
        let mut ignoriert = 0;
        for (item, kategorie) in zugeordnet {
            if let Some(p) = bestaetigt.get(&item.worte) {
                // Heissen mehrere Items gleich, gilt die Zeile nur fuer das in derselben Oberkategorie
                let passt = p.is_none_or(|i| liste.produkte[i].oberkategorie() == ober(&kategorie));
                if passt || !gleichnamig.contains(&item.worte) {
                    ignoriert += 1;
                    continue;
                }
            }
            let frei = |i: &usize| !vergeben[*i] && liste.produkte[offen[*i].1].oberkategorie() == ober(&kategorie);
            match gleichwertige.get(&gleichwertig(&item.name)).and_then(|v| v.iter().copied().find(frei)) {
                Some(i) => {
                    vergeben[i] = true;
                    erkannt.push(Unsicher { aufteilung: trenne(&item, &basis), item, kategorie, vermutlich: offen[i].0.clone(), produkt: offen[i].1, grund: "Andere Schreibweise" });
                }
                None => rest.push((item, kategorie)),
            }
        }
        let vorhanden = anzahl - rest.len();
        for (item, kategorie) in rest {
            let o = ober(&kategorie).to_owned();
            let l = locker(&item.name);
            let produkt = |i: usize| &liste.produkte[offen[i].1];
            let grosszuegig = ["Other", "Clothing", "Ships"].contains(&o.as_str());
            let mut grund = "Name weicht leicht ab (Zusatz, Umbenennung oder Schreibweise)";
            let mut t = nach_locker.get(&l).and_then(|v| v.iter().copied().find(|&i| !vergeben[i] && (grosszuegig || produkt(i).oberkategorie() == o)));
            if t.is_none() {
                t = (0..offen.len()).find(|&i| !vergeben[i] && produkt(i).oberkategorie() == o && aehnlich(&l, &offen_locker[i]));
                grund = "Vermutlich Tippfehler";
            }
            match t {
                Some(i) => {
                    vergeben[i] = true;
                    unsicher.push(Unsicher { aufteilung: trenne(&item, &basis), item, kategorie, vermutlich: offen[i].0.clone(), produkt: offen[i].1, grund });
                }
                None => neu.push(Fund { item, kategorie }),
            }
        }
        // Ein Listeneintrag kann nur fuer ein Item im Spiel stehen: "Odyssey II Helmet Tan" gehoert zum
        // "Odyssey II Racing Helmet Tan" und erklaert deshalb nicht auch noch den "Odyssey Helmet Tan".
        let offen: Vec<_> = offen.into_iter().zip(vergeben).filter(|(_, v)| !v).map(|(o, _)| o).collect();
        let (neue, ergaenzungen) = gruppiere(liste, neu, &basis, &wurzel_produkt, &offen, &mut unsicher);
        Self { neue, ergaenzungen, unsicher, erkannt, ignoriert, warnungen, items: anzahl, vorhanden }
    }
}

pub fn kategorienamen(liste: &Liste) -> HashSet<String> {
    liste.kategorien.iter().map(|(o, k)| if o.is_empty() { k.clone() } else { format!("{o} / {k}") }).collect()
}

// ---------------------------------------------------------------- Produkt / Variante trennen
fn trenne(x: &Item, basis: &HashMap<String, String>) -> (String, Option<String>) {
    static STUECK: LazyLock<[(&str, Regex); 5]> =
        LazyLock::new(|| ["Helmet", "Arms", "Core", "Legs", "Backpack"].map(|n| (n, Regex::new(&format!(r"^(.*?\b{n})\b(.*)$")).unwrap())));
    static KLEID: LazyLock<Regex> = LazyLock::new(|| Regex::new(&format!(r"^(.*\b(?:{KLEIDUNG}))\b(.*)$")).unwrap());
    let n = x.name.as_str();
    let ganz = || (n.to_owned(), None);
    if let Some((p, v)) = zitat(n).filter(|_| !beiname(&x.typ) && !ist_tragbar(&x.typ) && !ist_waffe(&x.typ) && x.typ != "Paints") {
        return (p, Some(v));
    }
    match x.typ.as_str() {
        "Paints" => match basis.get(&x.klasse) {
            Some(b) if b != n => {
                let rest: String = n.chars().skip(b.chars().count()).collect();
                (if b == "Zeus" { "Zeus Mk II" } else { b }.into(), Some(rest.trim().into()))
            }
            _ => ganz(),
        },
        "MobiGlas" => ("mobiGlas Casing".into(), Some(n.replace("mobiGlas", "").replace("Casing", "").trim().into())),
        "WeaponAttachment" if x.subtyp == "Barrel" => {
            let (a, r) = n.split_once(' ').unwrap_or((n, ""));
            (a.into(), Some(r.into()))
        }
        "WeaponPersonal" | "WeaponAttachment" => {
            if ["Magazine", "Missile", "Grenade", "Utility"].contains(&x.subtyp.as_str()) {
                return ganz();
            }
            let ohne_zitat = re!(r#"\s*["“][^"”]*["”]"#).replace_all(n, "").trim().to_owned();
            let b = basis.get(&x.wurzel()).filter(|b| zitat(b).is_none()).cloned().unwrap_or_else(|| ohne_zitat.clone());
            let bw = worte(&b);
            if bw == x.worte {
                return (b, Some("Default".into()));
            }
            if !bw.is_subset(&x.worte) {
                return match re!(r#"["“]([^"”]*)["”]"#).captures(n) {
                    Some(c) => (ohne_zitat, Some(c[1].into())),
                    None => ganz(),
                };
            }
            if erstes_wort(n) != erstes_wort(&b) {
                return zitat(n).map_or_else(ganz, |(p, v)| (p, Some(v)));
            }
            (b, Some(rest_worte(n, &bw).replace(['"', '“', '”'], "")))
        }
        "Commodity" => ganz(),
        t => {
            let mut m = ruestungsteil(t).and_then(|teil| STUECK.iter().find(|(s, _)| *s == teil)?.1.captures(n));
            if m.is_none() && t.starts_with("Char_Armor_") {
                // das erste Teil-Wort im Namen gilt
                m = STUECK.iter().filter_map(|(_, r)| r.captures(n)).min_by_key(|c| c[1].len());
            }
            if m.is_none() && ist_tragbar(t) {
                m = KLEID.captures(n);
            }
            match m {
                Some(m) if !m[2].trim().starts_with("and ") => {
                    let v = m[2].trim();
                    let v = re!(r#"^["“]([^"”]*)["”]$"#).captures(v).map_or(v, |q| q.get(1).unwrap().as_str());
                    (m[1].trim().into(), Some(if v.is_empty() { "Default" } else { v }.into()))
                }
                _ => ganz(),
            }
        }
    }
}
fn erstes_wort(s: &str) -> Option<String> {
    glatt(s).split_whitespace().next().map(str::to_owned)
}
fn rest_worte(name: &str, ohne: &Worte) -> String {
    name.split_whitespace().filter(|w| !worte(w).is_subset(ohne)).collect::<Vec<_>>().join(" ")
}

/// Waffen: Klassenstamm -> Grundname. Skins: Klasse -> Schiffsname.
fn basisnamen(items: &[Item], liste: &Liste, schiffe: &[Schiff]) -> HashMap<String, String> {
    let mut b = HashMap::new();
    let mut stamm: HashMap<String, Vec<&Item>> = HashMap::new();
    for x in items.iter().filter(|x| ist_waffe(&x.typ)) {
        stamm.entry(x.wurzel()).or_default().push(x);
    }
    for (w, l) in stamm {
        let mut k: Vec<_> = l.iter().filter(|x| x.klasse.to_lowercase() == w).collect();
        if k.is_empty() {
            k = l.iter().filter(|x| !x.name.contains('"')).collect();
        }
        if let Some(x) = k.iter().min_by_key(|x| x.name.chars().count()) {
            b.insert(w, x.name.clone());
        }
    }
    // Schiffsname am Anfang des Livery-Namens: erst die Skin-Produkte der Liste, dann Schiffsnamen aus dem Spiel
    let mut skins: Vec<&str> = liste.produkte.iter().filter(|p| p.kategorie == "Ships / Skin").map(|p| p.name.trim()).collect();
    skins.sort_by_key(|s| std::cmp::Reverse(s.chars().count()));
    let mut modelle = HashSet::new();
    for s in schiffe {
        let w: Vec<_> = s.name.split_whitespace().collect();
        for i in 0..w.len() {
            for j in i + 1..=w.len() {
                modelle.insert(w[i..j].join(" "));
            }
        }
    }
    let anfaenge = |n: &str| -> Vec<String> {
        let w: Vec<_> = n.split_whitespace().collect();
        (1..w.len()).map(|i| w[..i].join(" ")).collect()
    };
    let mut anzahl: HashMap<String, usize> = HashMap::new();
    for x in items.iter().filter(|x| x.typ == "Paints") {
        for a in anfaenge(&x.name) {
            *anzahl.entry(a).or_default() += 1;
        }
    }
    for x in items.iter().filter(|x| x.typ == "Paints") {
        let n = &x.name;
        let nach = |s: &str| n.chars().skip(s.chars().count()).collect::<String>();
        let treffer = skins.iter().copied().find(|s| glatt(n).starts_with(&(glatt(s) + " ")) && glatt(&nach(s)).trim() != "livery").filter(|s| {
            let rest = nach(s).to_lowercase();
            let mut rest = rest.split_whitespace();
            // "Aurora Mk II" ist ein anderes Schiff als "Aurora", "Aurora Mk I" nicht
            rest.next() != Some("mk") || (["iv", "i"].contains(&rest.next().unwrap_or("")) && ["Constellation", "Aurora", "Hornet"].contains(s))
        });
        let basis = match treffer {
            Some(s) => Some(n.chars().take(s.chars().count()).collect()),
            None => {
                let a = anfaenge(n);
                let mut k: Vec<_> = a.iter().filter(|a| modelle.contains(*a)).cloned().collect();
                if k.len() > 1 && *n == format!("{} Livery", k[k.len() - 1]) {
                    k.pop(); // "Gladius Pirate Livery" -> Gladius
                }
                k.pop().or_else(|| a.into_iter().rfind(|a| anzahl[a] >= 2))
            }
        };
        if let Some(s) = basis {
            b.insert(x.klasse.clone(), s);
        }
    }
    b
}

/// Schiffswaffen und Torpedos: hier ist das Wort in Anfuehrungszeichen meist ein Beiname wie bei M2C "Swarm"
fn beiname(typ: &str) -> bool {
    ["WeaponGun", "Missile", "MissileLauncher", "BombLauncher"].contains(&typ)
}
/// Typen, bei denen Farben und Editionen als Variante gefuehrt werden. Schiffe, Bauteile oder Magazine nicht.
fn kann_varianten(x: &Item) -> bool {
    ist_tragbar(&x.typ) || x.typ == "Paints" || (ist_waffe(&x.typ) && !["Magazine", "Missile", "Grenade", "Utility"].contains(&x.subtyp.as_str()))
}
/// Steckt der Produktname vollstaendig und in dieser Reihenfolge im Item-Namen, ist der Rest die Variante.
/// Beide muessen gleich anfangen. Modellnummern trennen Produkte: "Odyssey II Helmet" ist keine Variante von "Odyssey Helmet".
fn rest_als_variante(item: &str, produkt: &str, mind_zwei_worte: bool) -> Option<String> {
    let putze = |s: &str| glatt(s).trim_matches(['"', '“', '”']).to_owned();
    let p: Vec<String> = produkt.replace("\\n", " ").split_whitespace().map(putze).collect();
    let mut p = p.iter().filter(|w| *w != "armor").peekable();
    if mind_zwei_worte && p.clone().count() < 2 || p.peek().map(|w| w.as_str()) != item.split_whitespace().next().map(putze).as_deref() {
        return None;
    }
    let mut rest = vec![];
    for w in item.split_whitespace() {
        if p.peek().is_some_and(|q| **q == putze(w)) {
            p.next();
        } else if putze(w) != "armor" {
            rest.push(w);
        }
    }
    const MODELL: [&str; 13] = ["i", "ii", "iii", "iv", "v", "vi", "vii", "viii", "ix", "x", "mk", "and", "&"];
    if p.next().is_some() || MODELL.contains(&putze(rest.first()?).as_str()) {
        return None;
    }
    Some(rest.join(" ").replace(['"', '“', '”'], ""))
}
/// Dasselbe unter den neuen Produkten: "Skullcap Bloodbath Helmet" wird Variante von "Skullcap Helmet"
fn buendle(mut gruppen: Vec<Gruppe>) -> Vec<Gruppe> {
    // laengste Namen zuerst, damit ein Produkt erst aufgeht, wenn alles Laengere schon einsortiert ist
    let mut reihe: Vec<usize> = (0..gruppen.len()).collect();
    reihe.sort_by_key(|&i| std::cmp::Reverse(gruppen[i].produkt.split_whitespace().count()));
    for i in reihe {
        if gruppen[i].varianten.is_empty() || !kann_varianten(&gruppen[i].varianten[0].1.item) || gruppen[i].varianten[0].1.item.typ == "Paints" {
            continue;
        }
        let ziel = (0..gruppen.len())
            .filter(|&j| j != i && !gruppen[j].varianten.is_empty() && gruppen[j].kategorie == gruppen[i].kategorie)
            .filter_map(|j| Some((j, rest_als_variante(&gruppen[i].produkt, &gruppen[j].produkt, true)?)))
            .max_by_key(|(j, _)| gruppen[*j].produkt.split_whitespace().count());
        let Some((j, merkmal)) = ziel else { continue };
        for (v, f) in std::mem::take(&mut gruppen[i].varianten) {
            let v = match v.as_deref() {
                None | Some("" | "Default") => merkmal.clone(),
                Some(v) => format!("{merkmal} {v}"),
            };
            gruppen[j].varianten.push((Some(v), f));
        }
    }
    gruppen.retain(|g| !g.varianten.is_empty());
    gruppen
}

/// Eintrag der Liste, dessen Name im Spiel nicht genau so vorkommt
struct Offen {
    name: String,
    produkt: usize,
    /// (alle Woerter, Woerter des Produktnamens), einmal genau und einmal locker
    formen: [(Worte, Worte); 2],
}
impl Offen {
    fn neu(name: &str, produkt: usize, liste: &Liste) -> Self {
        let p = &liste.produkte[produkt].name;
        Self { name: name.into(), produkt, formen: [(worte(name), worte(p)), (locker(name), locker(p))] }
    }
}
/// Sucht einen Listeneintrag ohne Gegenstueck im Spiel, der sich nur durch ein Wort im Produktnamen unterscheidet:
/// "Odyssey Helmet Tan" / "Odyssey II Helmet Tan", "C8 Pisces ..." / "Pisces ...". Andere Farben zaehlen nicht,
/// denn dort steckt der Unterschied in der Variante.
fn fast_gleich<'a>(x: &Item, produkt: &str, ober: &str, offen: &'a [Offen], liste: &Liste) -> Option<&'a Offen> {
    let formen = [(x.worte.clone(), worte(produkt)), (locker(&x.name), locker(produkt))];
    let jahr = |w: &str| w.len() == 4 && w.bytes().all(|b| b.is_ascii_digit());
    let passt = |o: &&Offen| {
        let p = &liste.produkte[o.produkt];
        p.oberkategorie() == ober
            && (p.kategorie == "Ships / Skin") == (x.typ == "Paints")
            && formen.iter().zip(&o.formen).any(|((a, ap), (b, bp))| {
                let mut d = a.symmetric_difference(b);
                match (d.next(), d.next()) {
                    (Some(w), None) if a.intersection(b).next().is_some() => if a.contains(w) { ap.contains(w) } else { bp.contains(w) || jahr(w) },
                    _ => false,
                }
            })
    };
    offen.iter().filter(passt).min_by_key(|o| x.worte.symmetric_difference(&o.formen[0].0).count())
}

type Ergaenzungen = IndexMap<usize, Vec<(String, Item)>>;

fn gruppiere(liste: &Liste, neu: Vec<Fund>, basis: &HashMap<String, String>, wurzel_produkt: &WurzelProdukt, offen: &[(String, usize)], unsicher: &mut Vec<Unsicher>) -> (Vec<Gruppe>, Ergaenzungen) {
    let skins = || liste.produkte.iter().enumerate().filter(|(_, p)| p.kategorie == "Ships / Skin");
    let mut nach_name: HashMap<Worte, Vec<usize>> = HashMap::new();
    let mut nach_locker: HashMap<(String, Worte), usize> = HashMap::new();
    for (i, p) in liste.produkte.iter().enumerate() {
        nach_name.entry(worte(&p.name)).or_default().push(i);
        if let Some((ohne, _)) = zitat(&p.name).filter(|_| !liste.varianten(p).is_empty()) {
            nach_name.entry(worte(&ohne)).or_default().push(i);
        }
        nach_locker.entry((p.oberkategorie().into(), locker(&p.name))).or_insert(i);
    }
    let offen: Vec<Offen> = offen.iter().map(|(n, i)| Offen::neu(n, *i, liste)).collect();
    let mut gruppen: IndexMap<(String, String), Gruppe> = IndexMap::new();
    let mut erg = Ergaenzungen::new();
    for f in neu {
        let x = &f.item;
        let (mut prod, mut var) = trenne(x, basis);
        let o = ober(&f.kategorie).to_owned();
        let skin = x.typ == "Paints";
        if let Some(o) = fast_gleich(x, &prod, &o, &offen, liste) {
            unsicher.push(Unsicher { aufteilung: (prod, var), item: f.item, kategorie: f.kategorie, vermutlich: o.name.clone(), produkt: o.produkt, grund: "Nur ein Wort Unterschied zu einem Eintrag, den es so im Spiel nicht gibt" });
            continue;
        }
        if let Some((p, v)) = zitat(&x.name).filter(|(p, _)| beiname(&x.typ) && nach_name.contains_key(&worte(p))) {
            (prod, var) = (p, Some(v)); // CF-117 Bulldog "Hazard-Zone" Repeater: das Grundmodell steht in der Liste
        }
        // Variantenmerkmal mitten im Namen: "Aztalan Bloodbath Arms" -> vorhandenes "Aztalan Arms" + "Bloodbath"
        let mut mitte = None;
        let bekannt = nach_name.contains_key(&worte(&prod)) || nach_locker.contains_key(&(o.clone(), locker(&prod)));
        if !skin && kann_varianten(x) && !bekannt {
            let passend = liste.produkte.iter().enumerate().filter(|(_, p)| p.kategorie == f.kategorie);
            let passend = passend.filter_map(|(i, p)| Some((i, p, rest_als_variante(&x.name, &p.name, liste.varianten(p).is_empty())?)));
            if let Some((i, p, v)) = passend.max_by_key(|(i, p, _)| (worte(&p.name).len(), std::cmp::Reverse(*i))) {
                (prod, var, mitte) = (p.name.clone(), Some(v), Some(i));
            }
        }
        if skin {
            // die Liste fuehrt Constellation und Aurora ohne "Mk"
            var = var.map(|v| re!(r"^Mk (IV|I) ").replace(&v, "").into_owned());
        }
        if !skin && komponente(&x.typ).is_none() && var.as_deref().is_none_or(str::is_empty) {
            // Name ohne Variante, das Produkt steht aber schon mit Varianten in der Liste
            let gleich = nach_name.get(&x.worte).map_or(&[][..], Vec::as_slice);
            if gleich.iter().any(|&i| liste.produkte[i].oberkategorie() == o) {
                var = Some("Default".into());
            } else if let Some(&i) = gleich.iter().find(|&&i| !liste.produkte[i].kategorie.starts_with("Ship Components")) {
                unsicher.push(Unsicher { aufteilung: (prod, var), item: f.item, kategorie: f.kategorie, vermutlich: liste.produkte[i].name.clone(), produkt: i, grund: "Produkt mit diesem Namen gibt es bei dir in einer anderen Kategorie" });
                continue;
            }
        }
        let mut ziel = mitte;
        if ziel.is_none() && ist_waffe(&x.typ) && !["Barrel", "Magazine"].contains(&x.subtyp.as_str()) {
            if let Some(&i) = wurzel_produkt.get(&(x.typ.clone(), false, x.wurzel())).and_then(Zaehler::haeufigster) {
                let p = &liste.produkte[i];
                let (k, n) = (worte(&p.name), x.name.replace("P8AR", "P8-AR"));
                if k.difference(&worte(&n)).count() <= 1 && erstes_wort(&n) == erstes_wort(&p.name) {
                    ziel = Some(i);
                    let v = rest_worte(&n, &k).replace('"', "");
                    var = Some(if v.trim().is_empty() { "Default".into() } else { v.trim().into() });
                }
            }
        }
        if ziel.is_none() && var.as_deref().is_some_and(|v| !v.is_empty()) {
            ziel = nach_name.get(&worte(&prod)).and_then(|v| v.iter().copied().find(|&i| liste.produkte[i].oberkategorie() == o));
            if ziel.is_none() && ist_tragbar(&x.typ) {
                // Kleidung strenger: "Renegade Vest" und "Renegade Vest Racing" sind verschiedene Produkte
                let ruestung = ruestungsteil(&x.typ).is_some();
                ziel = nach_locker.get(&(o.clone(), locker(&prod))).copied().filter(|&i| ruestung || vereinheitlicht(&prod) == vereinheitlicht(&liste.produkte[i].name));
            }
        }
        if skin {
            if ziel.is_none() {
                // Liste: "Aegis Hammerhead", Livery-Name: "Hammerhead ..."
                ziel = skins().find(|(_, p)| p.name.split_once(' ').map_or(p.name.as_str(), |(_, r)| r) == prod).map(|(i, _)| i);
            }
            if ziel.is_some_and(|i| liste.produkte[i].kategorie != "Ships / Skin") {
                ziel = skins().find(|(_, p)| worte(&p.name) == worte(&prod)).map(|(i, _)| i);
            }
        }
        if let Some(i) = ziel {
            let p = &liste.produkte[i];
            let v = var.unwrap_or_else(|| "Default".into());
            let w = worte(&v);
            let schon_da = |a: &str| if w.is_empty() { a.eq_ignore_ascii_case(&v) } else { worte(a) == w };
            if liste.varianten(p).iter().any(|(a, _)| schon_da(a)) {
                unsicher.push(Unsicher { aufteilung: (prod, Some(v.clone())), item: f.item, kategorie: f.kategorie, vermutlich: format!("{} + {v}", p.name), produkt: i, grund: "Variante mit diesem Namen gibt es bei dir schon" });
            } else {
                erg.entry(i).or_default().push((v, f.item));
            }
        } else {
            gruppen
                .entry((glatt(&prod), f.kategorie.clone()))
                .or_insert_with(|| Gruppe { produkt: prod, kategorie: f.kategorie.clone(), varianten: vec![] })
                .varianten
                .push((var, f));
        }
    }
    // Gleiches Produkt in mehreren Unterkategorien (z. B. Helm teils ohne Typangabe) zusammenlegen
    let mut zusammen: IndexMap<(String, String, String), Gruppe> = IndexMap::new();
    for g in gruppen.into_values() {
        let einzeln = if g.varianten[0].0.is_none() { g.varianten[0].1.item.typ.clone() } else { String::new() };
        let k = (glatt(&g.produkt), ober(&g.kategorie).to_owned(), einzeln);
        if let Some(z) = zusammen.get_mut(&k) {
            z.varianten.extend(g.varianten);
            let mut n = Zaehler::default();
            z.varianten.iter().for_each(|(_, f)| n.plus(f.kategorie.clone()));
            z.kategorie = n.haeufigster().unwrap().clone();
        } else {
            zusammen.insert(k, g);
        }
    }
    (buendle(zusammen.into_values().collect()), erg)
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::liste::Attribut;
    pub(crate) fn liste(produkte: &[(&str, &str, &[&str])]) -> Liste {
        let mut l = Liste { ignoriert: vec![], blaetter: HashMap::new(), produkte: vec![], attribute: IndexMap::new(), kategorien: vec![] };
        for (i, (n, k, v)) in produkte.iter().enumerate() {
            l.produkte.push(Produkt { zeile: vec![Default::default(); 14], name: n.to_string(), id: format!("productid{i:06}"), kategorie: k.to_string(), attribut: if v.is_empty() { String::new() } else { n.to_string() } });
            if !v.is_empty() {
                let werte = v.iter().enumerate().map(|(j, v)| (v.to_string(), format!("variantID{i}{j}"))).collect();
                l.attribute.insert(n.to_string(), Attribut { id: format!("attributeID{i}"), werte, ohne_id: vec![] });
            }
        }
        l
    }
    pub(crate) fn item(name: &str, typ: &str) -> Item {
        Item { name: name.into(), worte: worte(name), typ: typ.into(), subtyp: "Helmet".into(), klasse: name.to_lowercase().replace(' ', "_"), groesse: None, beschreibung: String::new() }
    }
    fn helm(produkte: &[(&str, &str, &[&str])], items: &[&str]) -> Abgleich {
        // ein exakter Treffer, damit die Kategorie gelernt wird
        let mut p = produkte.to_vec();
        p.push(("Calva Helmet", "Armor / Flight Helmet", &[]));
        let i = items.iter().chain(&["Calva Helmet"]).map(|n| item(n, "Char_Armor_Helmet")).collect();
        Abgleich::rechne(&liste(&p), i, &[])
    }
    const ODYSSEY2: (&str, &str, &[&str]) = ("Odyssey II Helmet", "Armor / Flight Helmet", &["Tan"]);
    #[test]
    fn odyssey_ohne_produkt_wird_produkt_mit_variante() {
        let a = helm(&[ODYSSEY2], &["Odyssey II Racing Helmet Tan", "Odyssey Helmet Tan"]);
        assert_eq!((a.unsicher.len(), a.erkannt.len()), (0, 1));
        assert_eq!(a.neue.iter().map(|g| (g.produkt.as_str(), g.varianten[0].0.as_deref())).collect::<Vec<_>>(), [("Odyssey Helmet", Some("Tan"))]);
    }
    #[test]
    fn odyssey_mit_produkt_wird_variante() {
        let a = helm(&[ODYSSEY2, ("Odyssey Helmet", "Armor / Flight Helmet", &["Red"])], &["Odyssey II Racing Helmet Tan", "Odyssey Helmet Tan", "Odyssey Helmet Red"]);
        assert!(a.neue.is_empty());
        assert_eq!(a.ergaenzungen[&1][0].0, "Tan");
    }
    #[test]
    fn merkmal_in_der_mitte_und_kategorie_trennt() {
        let namen = ["Skullcap Helmet", "Skullcap Dark Night Helmet"];
        let a = helm(&[("Skullcap Helmet", "Armor / Flight Helmet", &[])], &namen);
        assert_eq!(a.ergaenzungen[&0][0].0, "Dark Night");
        // gleiches Produkt in fremder Kategorie: nicht anhaengen
        let a = helm(&[("Skullcap Helmet", "Other / Collectibles", &[])], &namen[1..]);
        assert!(a.ergaenzungen.is_empty());
        assert_eq!(a.neue.len(), 1);
        // beide neu: ein Produkt, zwei Varianten
        let a = helm(&[], &namen);
        assert_eq!((a.neue.len(), a.neue[0].varianten.len()), (1, 2));
    }
    fn zeile(spiel: &str, odoo: &str, id: &str) -> crate::liste::Ignoriert {
        crate::liste::Ignoriert { zeile: 2, spiel: spiel.into(), odoo: odoo.into(), id: id.into() }
    }
    #[test]
    fn blatt_ignore_loest_unstimmigkeiten() {
        let namen = ["Calva Helmet", "Dusk Helmet Epoque", "Crypt Helmet", "Nova Helmet"];
        let rechne = |ignoriert: Vec<_>| {
            let mut l = liste(&[("Calva Helmet", "Armor / Flight Helmet", &[]), ("Dawn Helmet", "Armor / Flight Helmet", &["Epoque"]), ("Crypt Helmet (Gold)", "Armor / Flight Helmet", &[])]);
            l.ignoriert = ignoriert;
            Abgleich::rechne(&l, namen.iter().map(|n| item(n, "Char_Armor_Helmet")).collect(), &[])
        };
        let a = rechne(vec![]);
        assert_eq!((a.vorhanden, a.ignoriert, a.unsicher.len(), a.neue.len()), (1, 0, 1, 2));
        // mit Odoo-Name, nur mit External ID und ganz ohne Zuordnung
        let a = rechne(vec![zeile("Dusk Helmet \"Epoque\"", "Dawn Helmet Epoque", ""), zeile("Crypt Helmet", "", "productid000002"), zeile("Nova Helmet", "", "")]);
        assert_eq!((a.vorhanden, a.ignoriert, a.unsicher.len(), a.neue.len()), (4, 3, 0, 0));
        assert!(a.warnungen.is_empty(), "{:?}", a.warnungen);
    }
    #[test]
    fn blatt_ignore_meldet_tippfehler() {
        let mut l = liste(&[("Calva Helmet", "Armor / Flight Helmet", &[])]);
        l.ignoriert = vec![zeile("Clava Helmet", "Calva Helm", "")];
        let a = Abgleich::rechne(&l, vec![item("Calva Helmet", "Char_Armor_Helmet")], &[]);
        assert_eq!((a.warnungen.len(), a.ignoriert), (2, 0));
    }
    #[test]
    fn wort_in_anfuehrungszeichen_ist_variante() {
        let messer = |n: &str, k: &str| Item { subtyp: "Knife".into(), klasse: k.into(), ..item(n, "WeaponPersonal") };
        let l = liste(&[("TBF-4 \"Balefire\" Combat Knife", "Weapons / Knife", &["\"Balefire\"", "\"Sunspike\""])]);
        let i = vec![
            messer("TBF-4 \"Balefire\" Combat Knife", "rrs_melee_01_fallout01"),
            messer("TBF-4 \"Sunspike\" Combat Knife", "rrs_melee_01_orange01"),
            messer("TBF-4 \"Frost\" Combat Knife", "rrs_melee_01_blue01"),
            messer("Cambio-II \"Glacier\" SRT", "grin_cutter_02"),
        ];
        let a = Abgleich::rechne(&l, i, &[]);
        assert_eq!((a.vorhanden, a.unsicher.len()), (2, 0));
        assert_eq!(a.ergaenzungen[&0].iter().map(|v| v.0.as_str()).collect::<Vec<_>>(), ["Frost"]);
        assert_eq!((a.neue[0].produkt.as_str(), a.neue[0].varianten[0].0.as_deref()), ("Cambio-II SRT", Some("Glacier")));
    }
    #[test]
    fn default_ist_das_grundprodukt() {
        for d in ["Default", "default"] {
            let a = helm(&[("TruDef-Pro Helmet", "Armor / Flight Helmet", &[d, "Aqua"])], &["TrueDef-Pro Helmet", "TrueDef-Pro Helmet Aqua", "TrueDef-Pro Helmet Red"]);
            assert_eq!(a.erkannt.iter().map(|u| u.vermutlich.as_str()).collect::<Vec<_>>(), ["TruDef-Pro Helmet", "TruDef-Pro Helmet Aqua"]);
            assert!(a.unsicher.is_empty() && a.neue.is_empty());
            assert_eq!(a.ergaenzungen[&0].iter().map(|v| v.0.as_str()).collect::<Vec<_>>(), ["Red"]);
        }
    }
    #[test]
    fn modellnummern_trennen() {
        assert_eq!(rest_als_variante("Odyssey II Helmet Tan", "Odyssey Helmet", true), None);
        assert_eq!(rest_als_variante("Morozov-SH-I Core Red", "Morozov-SH Core", true), None);
        assert_eq!(rest_als_variante("Rabat Hat Covalex", "Covalex Hat", true), None);
        assert_eq!(rest_als_variante("Quartz \"microTech\" Energy SMG", "Quartz Energy SMG", true).as_deref(), Some("microTech"));
        assert_eq!(rest_als_variante("ThermoWeave Boots ASD Edition", "ThermoWeave", false).as_deref(), Some("Boots ASD Edition"));
    }
    #[test]
    fn vorhandenes_produkt_wird_nicht_doppelt_angelegt() {
        let l = liste(&[("Mirai Razor", "Ships / Racer", &["EX", "LX"])]);
        let i = ["Mirai Razor", "Mirai Razor EX", "Mirai Razor LX"].iter().map(|n| item(n, "NOITEM_Vehicle")).collect();
        let a = Abgleich::rechne(&l, i, &[]);
        assert!(a.neue.is_empty());
        assert_eq!(a.ergaenzungen[&0][0].0, "Default");
    }
}
