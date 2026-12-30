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
    /// Kommt ins Blatt "Ignore"
    Ignore { odoo: String, id: String },
    /// Noch nicht entschieden, wird nicht ausgegeben
    Offen,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Art {
    Produkt,
    Variante,
    Ignore,
    Offen,
}
impl Entscheidung {
    pub fn art(&self) -> Art {
        match self {
            Self::Produkt { .. } => Art::Produkt,
            Self::Variante { .. } => Art::Variante,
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
    pub fn geaendert(&self) -> bool {
        self.vorschlag != self.entscheidung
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
    Ignore { odoo: String, id: String },
    Offen,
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
                eintraege.push(Eintrag { item: f.item, herkunft: Herkunft::NeuesProdukt, kategorie: g.kategorie.clone(), aufteilung, vermutlich: None, grund: String::new(), vorschlag: e.clone(), entscheidung: e });
            }
        }
        for (i, vs) in a.ergaenzungen {
            for (v, item) in vs {
                let p = &liste.produkte[i];
                let e = Entscheidung::Variante { produkt: i, variante: v.clone() };
                eintraege.push(Eintrag { item, herkunft: Herkunft::FehlendeVariante, kategorie: p.kategorie.clone(), aufteilung: (sauber(&p.name), v), vermutlich: None, grund: String::new(), vorschlag: e.clone(), entscheidung: e });
            }
        }
        let unklar = |l: Vec<Unsicher>, herkunft| {
            l.into_iter().map(move |u| {
                let aufteilung = (u.aufteilung.0, u.aufteilung.1.unwrap_or_default());
                Eintrag { item: u.item, herkunft, kategorie: u.kategorie, aufteilung, vermutlich: Some((sauber(&u.vermutlich), u.produkt)), grund: u.grund.into(), vorschlag: Entscheidung::Offen, entscheidung: Entscheidung::Offen }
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
        let doppelt = self.eintraege.iter().enumerate().find(|(i, x)| *i != eintrag && gleiches_ziel(&x.entscheidung, &e));
        if let Some((_, x)) = doppelt {
            bail!("„{}“ ist schon für genau diese Variante vorgesehen", x.item.name);
        }
        self.eintraege[eintrag].entscheidung = e;
        Ok(())
    }
    /// Alle Entscheidungen verwerfen, es gelten wieder die Vorschlaege
    pub fn setze_zurueck(&mut self) {
        for e in &mut self.eintraege {
            e.entscheidung = e.vorschlag.clone();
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
                Entscheidung::Variante { produkt, variante }
            }
            Entscheidung::Ignore { odoo, id } => Entscheidung::Ignore { odoo: sauber(&odoo), id: sauber(&id) },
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
        let alle: BTreeMap<String, Gespeichert> = match serde_json::from_str(&t) {
            Ok(a) => a,
            Err(_) => {
                self.warnungen.push("Die gespeicherten Entscheidungen sind nicht lesbar und wurden nicht übernommen.".into());
                return 0;
            }
        };
        let mut n = 0;
        for i in 0..self.eintraege.len() {
            let Some(g) = alle.get(&self.eintraege[i].schluessel()) else { continue };
            let e = match g.clone() {
                Gespeichert::Produkt { name, variante, kategorie } => Some(Entscheidung::Produkt { name, variante, kategorie }),
                Gespeichert::Variante { id, produkt, variante } => {
                    let passt = |p: &Produkt| p.id == id && sauber(&p.name) == produkt;
                    self.liste.produkte.iter().position(passt).map(|produkt| Entscheidung::Variante { produkt, variante })
                }
                Gespeichert::Ignore { odoo, id } => Some(Entscheidung::Ignore { odoo, id }),
                Gespeichert::Offen => Some(Entscheidung::Offen),
            };
            n += e.is_some_and(|e| self.setze(i, e).is_ok()) as usize;
        }
        n
    }
    /// Speichert alles, was vom Vorschlag abweicht. Entscheidungen zu Items, die gerade nicht vorkommen, bleiben erhalten.
    pub fn speichere_entscheidungen(&self, ordner: &Path) -> Result<()> {
        let pfad = Self::pfad(ordner);
        let mut alle: BTreeMap<String, Gespeichert> = fs::read_to_string(&pfad).ok().and_then(|t| serde_json::from_str(&t).ok()).unwrap_or_default();
        for e in &self.eintraege {
            if !e.geaendert() {
                alle.remove(&e.schluessel());
                continue;
            }
            let g = match e.entscheidung.clone() {
                Entscheidung::Produkt { name, variante, kategorie } => Gespeichert::Produkt { name, variante, kategorie },
                Entscheidung::Variante { produkt, variante } => {
                    let p = &self.liste.produkte[produkt];
                    Gespeichert::Variante { id: p.id.clone(), produkt: sauber(&p.name), variante }
                }
                Entscheidung::Ignore { odoo, id } => Gespeichert::Ignore { odoo, id },
                Entscheidung::Offen => Gespeichert::Offen,
            };
            alle.insert(e.schluessel(), g);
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
