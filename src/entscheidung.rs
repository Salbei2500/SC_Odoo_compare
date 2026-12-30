//! Fuer jeden fehlenden oder unklaren Eintrag: Vorschlag des Programms und Entscheidung des Benutzers.
use crate::abgleich::{Abgleich, Unsicher};
use crate::daten::Item;
use crate::liste::{Liste, Produkt};
use crate::namen::{glatt, worte, zitat};
use crate::nummern::Nummern;
use crate::regeln::ist_tragbar;
use anyhow::{bail, Context, Result};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

/// Wo der Eintrag beim Vergleich gelandet ist
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Herkunft {
    NeuesProdukt,
    FehlendeVariante,
    Unsicher,
    AndereSchreibweise,
}
/// Was mit dem Eintrag passieren soll
#[derive(Clone, Debug, PartialEq)]
pub enum Entscheidung {
    /// Neuer Eintrag in Products. Gleicher Produktname und gleiche Kategorie ergeben ein Produkt mit mehreren Varianten.
    Produkt { name: String, variante: String, kategorie: String },
    /// Variante eines vorhandenen Produkts (Index in liste.produkte): erweitert dessen Attribut oder legt es an
    Variante { produkt: usize, variante: String },
    /// Das Item steht schon in der Liste, aber unter falschem Namen. wert_id: betroffene Variante, leer = nur das Produkt.
    Umbenennen { produkt: usize, wert_id: String, name: String, variante: String },
    /// Kommt ins Blatt "Ignore"
    Ignore { odoo: String, id: String },
    /// Noch nicht entschieden, wird nicht ausgegeben
    Offen,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Art {
    Produkt,
    Variante,
    Umbenennen,
    Ignore,
    Offen,
}
impl Entscheidung {
    pub fn art(&self) -> Art {
        match self {
            Self::Produkt { .. } => Art::Produkt,
            Self::Variante { .. } => Art::Variante,
            Self::Umbenennen { .. } => Art::Umbenennen,
            Self::Ignore { .. } => Art::Ignore,
            Self::Offen => Art::Offen,
        }
    }
}
pub struct Eintrag {
    pub item: Item,
    pub herkunft: Herkunft,
    /// Kategorie, die das Programm fuer ein neues Produkt nehmen wuerde
    pub kategorie: String,
    /// Produkt und Variante, wie das Programm den Namen aufteilt
    pub aufteilung: (String, String),
    /// Bei unklaren Eintraegen: vermutetes Gegenstueck (Name, Index in liste.produkte)
    pub vermutlich: Option<(String, usize)>,
    pub grund: String,
    pub vorschlag: Entscheidung,
    pub entscheidung: Entscheidung,
    /// Vom Benutzer abgehakt, auch wenn es beim Vorschlag bleibt
    pub bestaetigt: bool,
}
impl Eintrag {
    /// Bezeichnung der Variante, wenn das Item zu diesem Produkt gehoert: alles, was nicht im Produktnamen steckt
    pub fn variante_von(&self, produkt: &str) -> String {
        let p = worte(&zitat(produkt).map_or_else(|| produkt.to_owned(), |(p, _)| p));
        let rest: Vec<&str> = self.item.name.split_whitespace().filter(|w| !worte(w).is_subset(&p)).collect();
        let rest = rest.join(" ").replace(['"', '“', '”'], "");
        if rest.is_empty() { "Default".into() } else { rest }
    }
    pub fn als_produkt(&self) -> Entscheidung {
        Entscheidung::Produkt { name: self.aufteilung.0.clone(), variante: self.aufteilung.1.clone(), kategorie: self.kategorie.clone() }
    }
    pub fn als_ignore(&self, liste: &Liste) -> Entscheidung {
        match &self.vermutlich {
            Some((n, i)) => Entscheidung::Ignore { odoo: n.clone(), id: liste.produkte[*i].id.clone() },
            None => Entscheidung::Ignore { odoo: String::new(), id: String::new() },
        }
    }
    /// Vorschlag fuer den richtigen Namen des Eintrags, der in der Liste vermutlich gemeint ist
    pub fn als_umbenennung(&self, liste: &Liste) -> Option<Entscheidung> {
        let (vermutlich, i) = self.vermutlich.as_ref()?;
        let p = &liste.produkte[*i];
        let varianten = liste.varianten(p);
        let ohne_livery = |t: &str| worte(t).into_iter().filter(|w| w != "livery").collect::<std::collections::BTreeSet<_>>();
        let gemeint = ohne_livery(&vermutlich.replace(" + ", " "));
        let treffer = varianten.iter().find(|(v, _)| ohne_livery(&format!("{} {v}", p.name)) == gemeint).or_else(|| varianten.iter().find(|(v, _)| v == "Default"));
        let (alt, wert_id) = treffer.cloned().unwrap_or_default();
        Some(self.umbenennung_fuer(*i, sauber(&p.name), alt, wert_id))
    }
    /// Welcher Teil des Spielnamens gehoert zum Produkt, welcher zu dieser Variante?
    pub fn umbenennung_fuer(&self, produkt: usize, name: String, variante: String, wert_id: String) -> Entscheidung {
        let livery = |w: &str| self.item.typ == "Paints" && !worte(&variante).contains("livery") && w.eq_ignore_ascii_case("Livery");
        let spiel: Vec<&str> = self.item.name.split_whitespace().filter(|w| !livery(w)).collect();
        let (n, p, v) = (worte(&spiel.join(" ")), worte(&name), worte(&variante));
        let ohne = |weg: &crate::namen::Worte| spiel.iter().copied().filter(|w| !worte(w).is_subset(weg)).collect::<Vec<_>>().join(" ");
        let (name, variante) = if wert_id.is_empty() {
            (self.item.name.clone(), String::new())
        } else if !v.is_empty() && v.is_subset(&n) && !ohne(&v).is_empty() {
            (ohne(&v), variante)
        } else if p.is_subset(&n) {
            let rest = ohne(&p).replace(['"', '“', '”'], "");
            (name, if rest.is_empty() { "Default".into() } else { rest })
        } else if v.is_empty() {
            (spiel.join(" "), variante)
        } else {
            (name, variante)
        };
        Entscheidung::Umbenennen { produkt, wert_id, name, variante }
    }
    pub fn geaendert(&self) -> bool {
        self.vorschlag != self.entscheidung
    }
    /// Hat der Benutzer hier etwas entschieden oder abgehakt?
    pub fn bearbeitet(&self) -> bool {
        self.bestaetigt || self.geaendert()
    }
    pub fn verwerfe(&mut self) {
        self.entscheidung = self.vorschlag.clone();
        self.bestaetigt = false;
    }
    /// Eindeutiger Name fuer die gespeicherten Entscheidungen
    fn schluessel(&self) -> String {
        format!("{}|{}", self.item.typ, self.item.name)
    }
}

pub struct Arbeitsstand {
    pub liste: Liste,
    pub eintraege: Vec<Eintrag>,
    pub items: usize,
    pub vorhanden: usize,
    /// ueber das Blatt "Ignore" zugeordnet
    pub ignoriert: usize,
    pub rohzahl: usize,
    pub stand: String,
    pub warnungen: Vec<String>,
    /// frueher vergebene External IDs
    pub nummern: Nummern,
}

/// So steht eine Entscheidung in der Datei. Produkte ueber ID und Name, damit ein verschobener Index nichts vertauscht.
#[derive(Serialize, Deserialize, Clone, PartialEq, Debug)]
#[serde(tag = "art", rename_all = "lowercase")]
enum Gespeichert {
    Produkt { name: String, variante: String, kategorie: String },
    Variante { id: String, produkt: String, variante: String },
    Umbenennen { id: String, produkt: String, wert_id: String, name: String, variante: String },
    Ignore { odoo: String, id: String },
    Offen,
}
#[derive(Serialize, Deserialize, Clone, Debug)]
struct Ablage {
    #[serde(flatten)]
    was: Gespeichert,
    /// Aeltere Dateien kennen das Feld nicht, dort stehen nur bewusst getroffene Entscheidungen
    #[serde(default = "ja")]
    bestaetigt: bool,
}
fn ja() -> bool {
    true
}
const DATEI: &str = "entscheidungen.json";

impl Arbeitsstand {
    pub fn neu(liste: Liste, a: Abgleich, rohzahl: usize, stand: String) -> Self {
        let mut eintraege = vec![];
        for g in a.neue {
            // Einzelstueck ohne erkennbare Variante: ganzer Name, kein Attribut
            let einzeln = g.varianten.len() == 1 && !echte_variante(&g.varianten[0].1.item, g.varianten[0].0.as_deref());
            for (v, f) in g.varianten {
                let aufteilung = if einzeln { (f.item.name.clone(), String::new()) } else { (g.produkt.clone(), v.unwrap_or_else(|| "Default".into())) };
                let e = Entscheidung::Produkt { name: aufteilung.0.clone(), variante: aufteilung.1.clone(), kategorie: g.kategorie.clone() };
                eintraege.push(Eintrag { item: f.item, herkunft: Herkunft::NeuesProdukt, kategorie: g.kategorie.clone(), aufteilung, vermutlich: None, grund: String::new(), vorschlag: e.clone(), entscheidung: e, bestaetigt: false });
            }
        }
        for (i, vs) in a.ergaenzungen {
            for (v, item) in vs {
                let p = &liste.produkte[i];
                let e = Entscheidung::Variante { produkt: i, variante: v.clone() };
                eintraege.push(Eintrag { item, herkunft: Herkunft::FehlendeVariante, kategorie: p.kategorie.clone(), aufteilung: (sauber(&p.name), v), vermutlich: None, grund: String::new(), vorschlag: e.clone(), entscheidung: e, bestaetigt: false });
            }
        }
        let unklar = |l: Vec<Unsicher>, herkunft| {
            l.into_iter().map(move |u| {
                let aufteilung = (u.aufteilung.0, u.aufteilung.1.unwrap_or_default());
                Eintrag { item: u.item, herkunft, kategorie: u.kategorie, aufteilung, vermutlich: Some((sauber(&u.vermutlich), u.produkt)), grund: u.grund.into(), vorschlag: Entscheidung::Offen, entscheidung: Entscheidung::Offen, bestaetigt: false }
            })
        };
        eintraege.extend(unklar(a.unsicher, Herkunft::Unsicher));
        eintraege.extend(unklar(a.erkannt, Herkunft::AndereSchreibweise));
        let ordnung: indexmap::IndexSet<String> = liste.produkte.iter().map(|p| p.kategorie.clone()).collect();
        eintraege.sort_by_cached_key(|e| (e.herkunft as u8, ordnung.get_index_of(&e.kategorie).unwrap_or(usize::MAX), glatt(&e.aufteilung.0), e.aufteilung.1 != "Default", glatt(&e.item.name)));
        Self { liste, eintraege, items: a.items, vorhanden: a.vorhanden, ignoriert: a.ignoriert, rohzahl, stand, warnungen: a.warnungen, nummern: Nummern::default() }
    }

    /// Setzt eine Entscheidung, wenn sie zur Liste passt
    pub fn setze(&mut self, eintrag: usize, e: Entscheidung) -> Result<()> {
        let e = self.pruefe(e)?;
        if let Entscheidung::Umbenennen { produkt, wert_id, name, variante } = &e {
            let kategorie = |i: usize| &self.liste.produkte[i].kategorie;
            for (_, x) in self.eintraege.iter().enumerate().filter(|(i, _)| *i != eintrag) {
                match &x.entscheidung {
                    Entscheidung::Umbenennen { produkt: p, name: n, .. } if p == produkt && n != name => {
                        bail!("Über „{}“ bekommt dasselbe Produkt schon den Namen „{n}“. Bitte bei beiden denselben Produktnamen nehmen", x.item.name)
                    }
                    Entscheidung::Umbenennen { produkt: p, name: n, .. } if p != produkt && kategorie(*p) == kategorie(*produkt) && glatt(n) == glatt(name) => {
                        bail!("Den Namen „{name}“ bekommt über „{}“ schon ein anderes Produkt", x.item.name)
                    }
                    Entscheidung::Produkt { name: n, kategorie: k, .. } if k == kategorie(*produkt) && glatt(n) == glatt(name) => {
                        bail!("„{name}“ ist über „{}“ schon als neues Produkt vorgesehen", x.item.name)
                    }
                    Entscheidung::Umbenennen { produkt: p, wert_id: w, variante: v, .. } if p == produkt && !w.is_empty() && (w == wert_id || glatt(v) == glatt(variante)) => {
                        bail!("Dieselbe Variante wird schon über „{}“ umbenannt", x.item.name)
                    }
                    _ => {}
                }
            }
        }
        let doppelt = self.eintraege.iter().enumerate().find(|(i, x)| *i != eintrag && gleiches_ziel(&x.entscheidung, &e));
        if let Some((_, x)) = doppelt {
            bail!("„{}“ ist schon für genau diese Variante vorgesehen", x.item.name);
        }
        self.eintraege[eintrag].entscheidung = e;
        Ok(())
    }
    /// Bekommt ein Produkt einen neuen Namen, sind damit oft weitere offene Eintraege desselben Produkts geklaert
    pub fn ziehe_namen_mit(&mut self) {
        let neu: Vec<(usize, String)> = self.eintraege.iter().filter_map(|e| match &e.entscheidung {
            Entscheidung::Umbenennen { produkt, name, .. } => Some((*produkt, name.clone())),
            _ => None,
        }).collect();
        for i in 0..self.eintraege.len() {
            let e = &self.eintraege[i];
            if e.entscheidung != Entscheidung::Offen || e.vermutlich.as_ref().is_none_or(|v| !neu.iter().any(|n| n.0 == v.1)) {
                continue;
            }
            let Some(Entscheidung::Umbenennen { produkt, wert_id, name, variante }) = e.als_umbenennung(&self.liste) else { continue };
            let p = &self.liste.produkte[produkt];
            let gleich = sauber(&p.name) != name && self.liste.varianten(p).iter().any(|w| w.1 == wert_id && w.0 == variante);
            if gleich && neu.contains(&(produkt, name.clone())) {
                let _ = self.setze(i, Entscheidung::Umbenennen { produkt, wert_id, name, variante });
            }
        }
    }
    /// Alle Entscheidungen verwerfen, es gelten wieder die Vorschlaege
    pub fn setze_zurueck(&mut self) {
        for e in &mut self.eintraege {
            e.verwerfe();
        }
    }
    /// Kategorien der Liste und der neuen Eintraege
    pub fn kategorien(&self) -> Vec<String> {
        let mut k: Vec<String> = crate::abgleich::kategorienamen(&self.liste).into_iter().collect();
        k.extend(self.liste.produkte.iter().map(|p| p.kategorie.clone()));
        k.extend(self.eintraege.iter().map(|e| e.kategorie.clone()));
        k.retain(|k| !k.is_empty());
        k.sort();
        k.dedup();
        k
    }
    fn pruefe(&self, e: Entscheidung) -> Result<Entscheidung> {
        Ok(match e {
            Entscheidung::Produkt { name, variante, kategorie } => {
                let (name, variante, kategorie) = (sauber(&name), sauber(&variante), sauber(&kategorie));
                if name.is_empty() {
                    bail!("Für ein neues Produkt fehlt der Produktname");
                }
                if kategorie.is_empty() {
                    bail!("Für „{name}“ fehlt die Kategorie");
                }
                if self.liste.produkte.iter().any(|p| p.kategorie == kategorie && glatt(&sauber(&p.name)) == glatt(&name)) {
                    bail!("„{name}“ gibt es in {kategorie} schon. Bitte „Variante“ wählen oder einen anderen Produktnamen nehmen");
                }
                Entscheidung::Produkt { name, variante, kategorie }
            }
            Entscheidung::Variante { produkt, variante } => {
                let variante = sauber(&variante);
                let p = self.liste.produkte.get(produkt).context("Das Produkt steht nicht mehr in der Liste")?;
                if variante.is_empty() {
                    bail!("Für die Variante fehlt der Name");
                }
                if p.kategorie.starts_with("Commodities") && p.attribut == "Quality" {
                    bail!("„{}“ nutzt die gemeinsamen Qualitätsstufen, dort passen keine eigenen Varianten", p.name);
                }
                if hat_variante(&self.liste, p, &variante) {
                    bail!("„{}“ hat die Variante „{variante}“ schon. Ist es dasselbe Item, gehört es auf die Ignore-Liste", sauber(&p.name));
                }
                if self.liste.attribute.get(&p.attribut).is_some_and(|a| a.ohne_id.iter().any(|v| glatt(v) == glatt(&variante))) {
                    bail!("„{}“ hat die Variante „{variante}“ schon, ihr fehlt in deiner Liste nur die External ID", sauber(&p.name));
                }
                Entscheidung::Variante { produkt, variante }
            }
            Entscheidung::Umbenennen { produkt, wert_id, name, variante } => {
                let (name, variante) = (sauber(&name), sauber(&variante));
                let p = self.liste.produkte.get(produkt).context("Das Produkt steht nicht mehr in der Liste")?;
                let alt = sauber(&p.name);
                if name.is_empty() {
                    bail!("Der neue Produktname fehlt");
                }
                let varianten = self.liste.varianten(p);
                let wert = varianten.iter().find(|w| w.1 == wert_id);
                if !wert_id.is_empty() {
                    let (alte, _) = wert.context("Die Variante steht nicht mehr in der Liste")?;
                    if variante.is_empty() {
                        bail!("Der neue Variantenname fehlt");
                    }
                    if *alte != variante && p.attribut == "Quality" {
                        bail!("Die gemeinsamen Qualitätsstufen lassen sich hier nicht umbenennen");
                    }
                    if varianten.iter().any(|(v, id)| *id != wert_id && glatt(v) == glatt(&variante)) {
                        bail!("„{alt}“ hat die Variante „{variante}“ schon");
                    }
                    if self.liste.attribute.get(&p.attribut).is_some_and(|a| a.ohne_id.iter().any(|v| glatt(v) == glatt(&variante))) {
                        bail!("„{alt}“ hat die Variante „{variante}“ schon, in deiner Liste fehlt dort nur die External ID");
                    }
                }
                if name == alt && wert.is_none_or(|w| w.0 == variante) {
                    bail!("Der Name ist unverändert");
                }
                if self.liste.produkte.iter().enumerate().any(|(i, q)| i != produkt && q.kategorie == p.kategorie && glatt(&sauber(&q.name)) == glatt(&name)) {
                    bail!("„{name}“ gibt es in {} schon", p.kategorie);
                }
                Entscheidung::Umbenennen { produkt, wert_id, name, variante }
            }
            Entscheidung::Ignore { odoo, id } => {
                let id = sauber(&id);
                if !id.is_empty() && !self.liste.produkte.iter().any(|p| p.id.trim() == id) && !self.liste.attribute.values().any(|a| a.werte.iter().any(|w| w.1.trim() == id)) {
                    bail!("Die External ID „{id}“ gibt es in deiner Liste nicht");
                }
                Entscheidung::Ignore { odoo: sauber(&odoo), id }
            }
            Entscheidung::Offen => Entscheidung::Offen,
        })
    }
    pub fn anzahl(&self, art: Art) -> usize {
        self.eintraege.iter().filter(|e| e.entscheidung.art() == art).count()
    }

    fn pfad(ordner: &Path) -> PathBuf {
        ordner.join(DATEI)
    }
    /// Uebernimmt gespeicherte Entscheidungen. Was nicht mehr passt, bleibt beim Vorschlag.
    pub fn lade_entscheidungen(&mut self, ordner: &Path) -> usize {
        let Ok(t) = fs::read_to_string(Self::pfad(ordner)) else { return 0 };
        let alle: BTreeMap<String, Ablage> = match serde_json::from_str(&t) {
            Ok(a) => a,
            Err(_) => {
                self.warnungen.push("Die gespeicherten Entscheidungen sind nicht lesbar und wurden nicht übernommen.".into());
                return 0;
            }
        };
        let mut n = 0;
        for i in 0..self.eintraege.len() {
            let Some(g) = alle.get(&self.eintraege[i].schluessel()) else { continue };
            let bestaetigt = g.bestaetigt;
            let e = match g.was.clone() {
                Gespeichert::Produkt { name, variante, kategorie } => Some(Entscheidung::Produkt { name, variante, kategorie }),
                Gespeichert::Variante { id, produkt, variante } => {
                    let passt = |p: &Produkt| p.id == id && sauber(&p.name) == produkt;
                    self.liste.produkte.iter().position(passt).map(|produkt| Entscheidung::Variante { produkt, variante })
                }
                Gespeichert::Umbenennen { id, produkt, wert_id, name, variante } => {
                    let passt = |p: &Produkt| p.id == id && sauber(&p.name) == produkt;
                    self.liste.produkte.iter().position(passt).map(|produkt| Entscheidung::Umbenennen { produkt, wert_id, name, variante })
                }
                Gespeichert::Ignore { odoo, id } => Some(Entscheidung::Ignore { odoo, id }),
                Gespeichert::Offen => Some(Entscheidung::Offen),
            };
            if e.is_some_and(|e| self.setze(i, e).is_ok()) {
                self.eintraege[i].bestaetigt = bestaetigt;
                n += 1;
            }
        }
        n
    }
    /// Speichert alles, was bestaetigt ist oder vom Vorschlag abweicht. Entscheidungen zu Items, die gerade nicht vorkommen, bleiben erhalten.
    pub fn speichere_entscheidungen(&self, ordner: &Path) -> Result<()> {
        let pfad = Self::pfad(ordner);
        let mut alle: BTreeMap<String, Ablage> = fs::read_to_string(&pfad).ok().and_then(|t| serde_json::from_str(&t).ok()).unwrap_or_default();
        for e in &self.eintraege {
            if !e.bearbeitet() {
                alle.remove(&e.schluessel());
                continue;
            }
            let g = match e.entscheidung.clone() {
                Entscheidung::Produkt { name, variante, kategorie } => Gespeichert::Produkt { name, variante, kategorie },
                Entscheidung::Variante { produkt, variante } => {
                    let p = &self.liste.produkte[produkt];
                    Gespeichert::Variante { id: p.id.clone(), produkt: sauber(&p.name), variante }
                }
                Entscheidung::Umbenennen { produkt, wert_id, name, variante } => {
                    let p = &self.liste.produkte[produkt];
                    Gespeichert::Umbenennen { id: p.id.clone(), produkt: sauber(&p.name), wert_id, name, variante }
                }
                Entscheidung::Ignore { odoo, id } => Gespeichert::Ignore { odoo, id },
                Entscheidung::Offen => Gespeichert::Offen,
            };
            alle.insert(e.schluessel(), Ablage { was: g, bestaetigt: e.bestaetigt });
        }
        let teil = pfad.with_extension("teil");
        let schreibe = || -> Result<()> {
            fs::create_dir_all(ordner)?;
            fs::write(&teil, serde_json::to_string_pretty(&alle)?)?;
            Ok(fs::rename(&teil, &pfad)?)
        };
        schreibe().with_context(|| format!("Die Entscheidungen lassen sich nicht in {} speichern", pfad.display()))
    }
}

/// Wuerden zwei Items zur selben Variante?
fn gleiches_ziel(a: &Entscheidung, b: &Entscheidung) -> bool {
    let v = |v: &str| if v.is_empty() { "default".to_owned() } else { glatt(v) };
    match (a, b) {
        (Entscheidung::Produkt { name: n1, variante: v1, kategorie: k1 }, Entscheidung::Produkt { name: n2, variante: v2, kategorie: k2 }) => k1 == k2 && n1.eq_ignore_ascii_case(n2) && v(v1) == v(v2),
        (Entscheidung::Variante { produkt: p1, variante: v1 }, Entscheidung::Variante { produkt: p2, variante: v2 }) => p1 == p2 && v(v1) == v(v2),
        (Entscheidung::Umbenennen { produkt: p1, variante: v1, wert_id, .. }, Entscheidung::Variante { produkt: p2, variante: v2 })
        | (Entscheidung::Variante { produkt: p2, variante: v2 }, Entscheidung::Umbenennen { produkt: p1, variante: v1, wert_id, .. }) => !wert_id.is_empty() && p1 == p2 && v(v1) == v(v2),
        _ => false,
    }
}

/// Einzelnes Kleidungsstueck oder Livery mit Variantenmerkmal: "Odyssey Helmet" + "Tan"
fn echte_variante(x: &Item, v: Option<&str>) -> bool {
    (ist_tragbar(&x.typ) || x.typ == "Paints" || zitat(&x.name).is_some()) && v.is_some_and(|v| !v.is_empty() && v != "Default")
}
pub fn hat_variante(liste: &Liste, p: &Produkt, v: &str) -> bool {
    let w = worte(v);
    liste.varianten(p).iter().any(|(a, _)| if w.is_empty() { a.eq_ignore_ascii_case(v) } else { worte(a) == w })
}
/// Ohne "\n"-Reste aus der Liste und doppelte Leerzeichen
pub fn sauber(s: &str) -> String {
    s.replace("\\n", " ").split_whitespace().collect::<Vec<_>>().join(" ")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::abgleich::tests::{item, liste};
    use crate::ausgabe::Ergebnis;

    const HELM: &str = "Armor / Flight Helmet";
    fn stand() -> Arbeitsstand {
        let l = liste(&[("Calva Helmet", HELM, &["Default"]), ("Odyssey Helmet", HELM, &["Red"])]);
        let i = ["Calva Helmet", "Odyssey Helmet Tan", "Nova Helmet Blue", "Nova Helmet Green"].map(|n| item(n, "Char_Armor_Helmet")).into();
        let a = Abgleich::rechne(&l, i, &[]);
        Arbeitsstand::neu(l, a, 4, String::new())
    }
    fn suche(s: &Arbeitsstand, n: &str) -> usize {
        s.eintraege.iter().position(|e| e.item.name == n).unwrap()
    }
    #[test]
    fn vorschlaege() {
        let s = stand();
        assert_eq!((s.anzahl(Art::Produkt), s.anzahl(Art::Variante)), (2, 1));
        assert_eq!(s.eintraege[suche(&s, "Odyssey Helmet Tan")].vorschlag, Entscheidung::Variante { produkt: 1, variante: "Tan".into() });
        let e = Ergebnis::baue(&s);
        assert_eq!((e.produkte.len(), e.ergaenzungen.len(), e.attribute.len()), (1, 1, 3));
    }
    #[test]
    fn umentscheiden_aendert_die_ausgabe() {
        let mut s = stand();
        let (tan, blau, gruen) = (suche(&s, "Odyssey Helmet Tan"), suche(&s, "Nova Helmet Blue"), suche(&s, "Nova Helmet Green"));
        s.setze(tan, Entscheidung::Produkt { name: "Odyssey Tan".into(), variante: String::new(), kategorie: HELM.into() }).unwrap();
        s.setze(blau, Entscheidung::Variante { produkt: 0, variante: "Blue".into() }).unwrap();
        s.setze(gruen, Entscheidung::Ignore { odoo: "Calva Helmet".into(), id: "productid000000".into() }).unwrap();
        let e = Ergebnis::baue(&s);
        assert_eq!((e.produkte.len(), e.ergaenzungen.len(), e.fehlende_varianten), (1, 1, 1));
        assert_eq!(e.ignore, [["Nova Helmet Green".to_owned(), "Calva Helmet".into(), "productid000000".into()]]);
        s.setze(tan, Entscheidung::Offen).unwrap();
        assert_eq!(Ergebnis::baue(&s).pruefen.len(), 1);
    }
    #[test]
    fn namen_anpassen() {
        // Produkt falsch benannt, Variante falsch benannt, Tippfehler ohne Varianten
        let l = liste(&[("Calva Helmet", HELM, &[]), ("Giocoso Helmet Azure", HELM, &["Azure", "Ivory"]), ("Invictus Helmet", HELM, &["Blue 2951"]), ("Quantanium Helmet", HELM, &[])]);
        let i = ["Calva Helmet", "Giocoso Helmet Ivory", "Invictus Helmet Blue", "Quantainium Helmet"].map(|n| item(n, "Char_Armor_Helmet")).into();
        let mut s = Arbeitsstand::neu(l, Abgleich::rechne(&liste(&[]), vec![], &[]), 4, String::new());
        let i: Vec<Item> = i;
        for (x, (v, p)) in i.into_iter().skip(1).zip([("Giocoso Helmet Azure Ivory", 1), ("Invictus Helmet Blue 2951", 2), ("Quantanium Helmet", 3)]) {
            let (aufteilung, vermutlich) = ((x.name.clone(), String::new()), Some((v.to_owned(), p)));
            s.eintraege.push(Eintrag { item: x, herkunft: Herkunft::Unsicher, kategorie: HELM.into(), aufteilung, vermutlich, grund: String::new(), vorschlag: Entscheidung::Offen, entscheidung: Entscheidung::Offen, bestaetigt: false });
        }
        let u = |produkt, wert_id: &str, name: &str, variante: &str| Entscheidung::Umbenennen { produkt, wert_id: wert_id.into(), name: name.into(), variante: variante.into() };
        let soll = [u(1, "variantID11", "Giocoso Helmet", "Ivory"), u(2, "variantID20", "Invictus Helmet", "Blue"), u(3, "", "Quantainium Helmet", "")];
        for (i, soll) in soll.into_iter().enumerate() {
            let e = s.eintraege[i].als_umbenennung(&s.liste).unwrap();
            assert_eq!(e, soll);
            s.setze(i, e).unwrap();
        }
        let e = Ergebnis::baue(&s);
        let id = |z: &crate::liste::Zeile| (crate::liste::text(&z[0]), crate::liste::text(&z[1]));
        assert_eq!(e.korrekturen.iter().map(id).collect::<Vec<_>>(), [("Giocoso Helmet".to_owned(), "productid000001".to_owned()), ("Quantainium Helmet".into(), "productid000003".into())]);
        assert_eq!((e.attribute.len(), crate::liste::text(&e.attribute[0][6]), crate::liste::text(&e.attribute[0][7])), (1, "Blue".into(), "variantID20".into()));
        assert_eq!((e.umbenannt.len(), e.pruefen.len(), e.produkte.len(), e.ergaenzungen.len()), (3, 0, 0, 0));
        // unveraendert, schon vergeben, zweiter Name fuer dasselbe Produkt
        for x in [u(3, "", "Quantanium Helmet", ""), u(3, "", "Calva Helmet", ""), u(1, "variantID11", "Giocoso", "Azure"), u(1, "variantID10", "Anderer Name", "Azure")] {
            assert!(s.setze(2, x.clone()).is_err(), "{x:?}");
        }
        let ordner = std::env::temp_dir().join(format!("sc-abgleich-name-{}", std::process::id()));
        s.speichere_entscheidungen(&ordner).unwrap();
        s.setze_zurueck();
        assert_eq!(s.lade_entscheidungen(&ordner), 3);
        std::fs::remove_dir_all(ordner).unwrap();
    }
    #[test]
    fn bestaetigt_wird_gemerkt() {
        let ordner = std::env::temp_dir().join(format!("sc-abgleich-best-{}", std::process::id()));
        let mut s = stand();
        let (tan, blau) = (suche(&s, "Odyssey Helmet Tan"), suche(&s, "Nova Helmet Blue"));
        s.eintraege[tan].bestaetigt = true; // Vorschlag passt
        s.setze(blau, Entscheidung::Offen).unwrap(); // geaendert, aber nicht abgehakt
        s.speichere_entscheidungen(&ordner).unwrap();
        let mut n = stand();
        assert_eq!(n.lade_entscheidungen(&ordner), 2);
        assert!(n.eintraege[tan].bestaetigt && !n.eintraege[tan].geaendert());
        assert!(!n.eintraege[blau].bestaetigt && n.eintraege[blau].geaendert());
        // Datei aus einer Version ohne das Feld
        fs::write(ordner.join(DATEI), r#"{"Char_Armor_Helmet|Nova Helmet Blue":{"art":"ignore","odoo":"","id":""}}"#).unwrap();
        let mut n = stand();
        assert_eq!(n.lade_entscheidungen(&ordner), 1);
        assert!(n.eintraege[blau].bestaetigt);
        fs::remove_dir_all(ordner).unwrap();
    }
    #[test]
    fn ids_bleiben_gleich() {
        let mut s = stand();
        let erste = Ergebnis::baue(&s).nummern;
        assert_eq!(erste.werte.len(), 3);
        // ein Eintrag faellt weg: die anderen behalten ihre IDs
        let blau = suche(&s, "Nova Helmet Blue");
        s.setze(blau, Entscheidung::Offen).unwrap();
        s.nummern = erste.clone();
        let zweite = Ergebnis::baue(&s).nummern;
        assert_eq!(zweite.werte.len(), 2);
        assert!(zweite.werte.iter().all(|(k, v)| erste.werte[k] == *v));
    }
    #[test]
    fn unsinniges_wird_abgelehnt() {
        let mut s = stand();
        let (tan, blau) = (suche(&s, "Odyssey Helmet Tan"), suche(&s, "Nova Helmet Blue"));
        let v = |produkt, v: &str| Entscheidung::Variante { produkt, variante: v.into() };
        let p = |n: &str, v: &str, k: &str| Entscheidung::Produkt { name: n.into(), variante: v.into(), kategorie: k.into() };
        // gibt es schon, ist schon vergeben, Angaben fehlen
        for e in [v(1, "red"), v(1, "Tan"), v(1, " "), v(99, "X"), p("Odyssey helmet", "X", HELM), p("Nova Helmet", "Green", HELM), p("", "X", HELM), p("X", "", "")] {
            assert!(s.setze(blau, e.clone()).is_err(), "{e:?}");
        }
        assert!(!s.eintraege[blau].geaendert());
        assert!(s.setze(tan, p("Odyssey Helmet", "", "Other / Collectibles")).is_ok());
    }
    #[test]
    fn entscheidungen_ueberleben_den_naechsten_lauf() {
        let ordner = std::env::temp_dir().join(format!("sc-abgleich-test-{}", std::process::id()));
        let mut s = stand();
        let (tan, blau) = (suche(&s, "Odyssey Helmet Tan"), suche(&s, "Nova Helmet Blue"));
        s.setze(tan, Entscheidung::Offen).unwrap();
        s.setze(blau, Entscheidung::Variante { produkt: 0, variante: "Blue".into() }).unwrap();
        s.speichere_entscheidungen(&ordner).unwrap();
        let mut n = stand();
        assert_eq!(n.lade_entscheidungen(&ordner), 2);
        assert_eq!(n.eintraege[blau].entscheidung, s.eintraege[blau].entscheidung);
        // Produkt in der Liste umbenannt: lieber wieder der Vorschlag als das falsche Produkt
        let mut n = stand();
        n.liste.produkte[0].name = "Etwas anderes".into();
        assert_eq!(n.lade_entscheidungen(&ordner), 1);
        // zurueckgesetzt heisst auch in der Datei weg
        s.setze_zurueck();
        s.speichere_entscheidungen(&ordner).unwrap();
        assert_eq!(stand().lade_entscheidungen(&ordner), 0);
        std::fs::remove_dir_all(ordner).unwrap();
    }
}
