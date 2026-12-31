//! Vergleicht die Liste mit dem Stand in Odoo und stellt nur die fehlenden und falschen Eintraege zusammen.
use crate::ausgabe::{kopfzeile, schreibe, Ergebnis};
use crate::entscheidung::sauber;
use crate::liste::*;
use crate::namen::re;
use crate::nummern::{self, Nummern};
use crate::odoo::{Odoo, Satz};
use anyhow::{Context, Result};
use calamine::Data;
use indexmap::{IndexMap, IndexSet};
use rust_xlsxwriter::{Color, Format, FormatAlign, Workbook};
use serde_json::{json, Value};
use std::collections::{HashMap, HashSet};
use std::path::Path;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Art {
    /// Gibt es in Odoo nicht
    Fehlt,
    /// Steht in Odoo anders, der Import korrigiert es
    Falsch,
    /// Laesst sich nicht sicher per Import beheben
    VonHand,
    /// Hat eine ID aus der Liste, steht dort aber nicht mehr
    NurOdoo,
}
impl Art {
    pub const ALLE: [Art; 4] = [Art::Fehlt, Art::Falsch, Art::VonHand, Art::NurOdoo];
    pub fn name(self) -> &'static str {
        match self {
            Art::Fehlt => "Fehlt in Odoo",
            Art::Falsch => "Falsch in Odoo",
            Art::VonHand => "Von Hand klären",
            Art::NurOdoo => "Nur in Odoo",
        }
    }
}
#[derive(Clone, Debug, PartialEq)]
pub struct Abweichung {
    pub art: Art,
    /// Blatt der Liste
    pub bereich: &'static str,
    pub name: String,
    pub id: String,
    pub feld: &'static str,
    pub liste: String,
    pub odoo: String,
    pub hinweis: String,
}

#[derive(Clone, Copy, Default, Debug)]
pub struct Optionen {
    /// Auch Verkaufspreis, "is published" und "track inventory" vergleichen
    pub einstellungen: bool,
}

// ---------------------------------------------------------------- Soll: die Liste

#[derive(Clone)]
struct SollProdukt {
    name: String,
    id: String,
    kategorie: String,
    /// Steht noch nicht in der Liste, kommt aus dem Vergleich mit dem Spiel
    neu: bool,
    /// Schluessel in Soll::attribute, leer = ohne Varianten
    attribut: String,
    werte: Vec<String>,
    /// Das Attribut ist in Odoo archiviert: Varianten nicht vergleichen
    ohne_varianten: bool,
    zeile: Zeile,
}
#[derive(Clone)]
struct SollWert {
    name: String,
    id: String,
    neu: bool,
    /// ab Spalte I
    rest: Vec<Data>,
}
#[derive(Clone)]
struct SollAttribut {
    id: String,
    neu: bool,
    /// Spalten C bis F
    einstellungen: Vec<Data>,
    werte: Vec<SollWert>,
}
#[derive(Clone)]
pub struct Soll {
    produkte: Vec<SollProdukt>,
    attribute: IndexMap<String, SollAttribut>,
    kategorien: Vec<Zeile>,
    ecommerce: Vec<Zeile>,
    tags: Vec<Zeile>,
    koepfe: HashMap<&'static str, Vec<String>>,
    pub mit_spielabgleich: bool,
}
pub(crate) const ECOMMERCE: &str = WEITERE[0];
pub(crate) const TAGS: &str = WEITERE[1];

pub(crate) fn feld(z: &Zeile, i: usize) -> String {
    z.get(i).map(text).unwrap_or_default().trim().to_owned()
}
fn ids(t: &str) -> Vec<String> {
    re!(r"variantID\d+").find_iter(t).map(|m| m.as_str().to_owned()).collect::<IndexSet<_>>().into_iter().collect()
}
impl Soll {
    /// Die Liste, auf Wunsch samt den neuen Eintraegen aus dem Vergleich mit dem Spiel
    pub fn neu(liste: &Liste, neu: Option<&Ergebnis>) -> Self {
        let blatt = |n: &str| liste.blaetter.get(n).map(|r| zeilen(r, 1)).unwrap_or_default();
        let produkt = |z: &Zeile, neu: bool| {
            let mut z = z[..14].to_vec();
            let (attribut, werte) = (feld(&z, 12), ids(&feld(&z, 13)));
            z[0] = Data::String(sauber(&feld(&z, 0)));
            z[1] = Data::String(feld(&z, 1));
            z[12] = leer_oder(&attribut);
            SollProdukt { name: feld(&z, 0), id: feld(&z, 1), kategorie: feld(&z, 2), neu, attribut, werte, ohne_varianten: false, zeile: z }
        };
        let mut produkte: Vec<SollProdukt> = liste.produkte.iter().map(|p| produkt(&p.zeile, false)).collect();
        let mut attribute: IndexMap<String, SollAttribut> = IndexMap::new();
        let mut fuege_ein = |zeilen: &[Zeile], neu: bool| {
            let mut aktuell = String::new();
            for z in zeilen {
                if !feld(z, 0).is_empty() {
                    aktuell = feld(z, 0);
                    let mut e = z[2..6.min(z.len())].to_vec();
                    e.resize(4, Data::Empty);
                    attribute.entry(aktuell.clone()).or_insert_with(|| SollAttribut { id: feld(z, 1), neu, einstellungen: e, werte: vec![] });
                }
                let (name, id) = (feld(z, 6), feld(z, 7));
                let Some(a) = attribute.get_mut(&aktuell).filter(|_| !name.is_empty()) else { continue };
                if id.is_empty() || !a.werte.iter().any(|w| w.id == id) {
                    a.werte.push(SollWert { name, id, neu, rest: z.get(8..10).map(<[Data]>::to_vec).unwrap_or_default() });
                }
            }
        };
        fuege_ein(&blatt(ATTRIBUTE), false);
        let mut kategorien = blatt(KATEGORIEN);
        if let Some(n) = neu {
            for [blatt, id, alt, name, _] in &n.umbenannt {
                if blatt == PRODUCTS {
                    for p in produkte.iter_mut().filter(|p| p.id == *id && sauber(&p.name) == *alt) {
                        p.name = name.clone();
                        p.zeile[0] = Data::String(name.clone());
                    }
                }
            }
            fuege_ein(&n.attribute, true);
            for w in attribute.values_mut().flat_map(|a| &mut a.werte) {
                if let Some(u) = n.umbenannt.iter().find(|u| u[0] == ATTRIBUTE && u[1] == w.id) {
                    w.name = u[3].clone();
                }
            }
            for z in &n.ergaenzungen {
                let p = produkt(z, false);
                if let Some(alt) = produkte.iter_mut().find(|a| a.id == p.id && a.name == p.name) {
                    *alt = p;
                }
            }
            produkte.extend(n.produkte.iter().map(|z| produkt(z, true)));
            kategorien.extend(n.kategorie_zeilen.iter().cloned());
        }
        let koepfe = [PRODUCTS, ATTRIBUTE, KATEGORIEN, ECOMMERCE, TAGS].map(|n| (n, liste.kopf(n))).into();
        Self { produkte, attribute, kategorien, ecommerce: blatt(ECOMMERCE), tags: blatt(TAGS), koepfe, mit_spielabgleich: neu.is_some() }
    }
    /// Neue Eintraege haben nur vorlaeufige IDs. Gibt es sie in Odoo schon, gilt die ID von dort,
    /// und gehoert die ID in Odoo etwas anderem, bekommen sie eine freie.
    fn gleiche_ids(&mut self, ist: &Ist) {
        let hoechste = |praefix: &str, tab: &Tabelle, eigene: Vec<&str>| max_id(tab.nach_ext.keys().map(String::as_str).chain(eigene).filter(|i| i.starts_with(praefix)));
        let mut p_max = hoechste("productid", &ist.produkte, self.produkte.iter().map(|p| p.id.as_str()).collect());
        let mut a_max = hoechste("attributeID", &ist.attribute, self.attribute.values().map(|a| a.id.as_str()).collect());
        let mut w_max = hoechste("variantID", &ist.werte, self.attribute.values().flat_map(|a| a.werte.iter().map(|w| w.id.as_str())).collect());
        let frei = |max: &mut u64, praefix: &str, breite: usize| {
            *max += 1;
            format!("{praefix}{:0breite$}", *max)
        };
        let nach_name = ist.attribute.nach_name();
        let werte: HashMap<(Option<i64>, String), i64> = ist.werte.saetze.iter().filter(|(_, s)| aktiv(s)).map(|(i, s)| ((m2o(s, "attribute_id"), t(s, "name").trim().to_owned()), *i)).collect();
        let mut geaendert: HashMap<String, String> = HashMap::new();
        for (name, a) in &mut self.attribute {
            let mut satz = nach_name.get(name).map(|l| l[0]);
            if a.neu {
                if let Some(e) = satz.and_then(|i| ist.attribute.ext(i)) {
                    a.id = e.to_owned();
                } else if ist.attribute.id(&a.id).is_some_and(|i| !ist.attribute.archiviert_als(i, name)) {
                    a.id = frei(&mut a_max, "attributeID", 7);
                }
            } else {
                satz = ist.attribute.id(&a.id).filter(|i| satz.is_none() || aktiv(&ist.attribute.saetze[i])).or(satz);
            }
            for w in a.werte.iter_mut().filter(|w| w.neu) {
                let da = satz.and_then(|_| werte.get(&(satz, w.name.clone()))).and_then(|i| ist.werte.ext(*i));
                let id = match da {
                    Some(e) => e.to_owned(),
                    None if ist.werte.id(&w.id).is_some_and(|i| !ist.werte.archiviert_als(i, &w.name)) => frei(&mut w_max, "variantID", 7),
                    None => continue,
                };
                if id != w.id {
                    geaendert.insert(std::mem::replace(&mut w.id, id.clone()), id);
                }
            }
        }
        let nach_name = ist.produkte.nach_name();
        for p in &mut self.produkte {
            for w in &mut p.werte {
                if let Some(n) = geaendert.get(w) {
                    *w = n.clone();
                }
            }
            if !p.neu {
                continue;
            }
            let da = nach_name.get(&p.name).into_iter().flatten().find(|i| ist.kategorie(&ist.produkte.saetze[*i]) == p.kategorie).and_then(|i| ist.produkte.ext(*i));
            if let Some(e) = da {
                p.id = e.to_owned();
            } else if ist.produkte.id(&p.id).is_some_and(|i| !ist.produkte.archiviert_als(i, &p.name)) {
                p.id = frei(&mut p_max, "productid", 6);
            }
            p.zeile[1] = Data::String(p.id.clone());
        }
    }
    /// Was in Odoo archiviert ist, spielt beim Vergleich keine Rolle, weder als fehlend noch als falsch.
    /// Ausnahme: Es gibt daneben einen sichtbaren Eintrag mit demselben Namen, dann geht es um den.
    /// Rueckgabe: so viele Eintraege der Liste fallen weg
    fn ohne_archivierte(&mut self, ist: &Ist) -> usize {
        let vorher = self.produkte.len() + self.attribute.len() + self.attribute.values().map(|a| a.werte.len()).sum::<usize>();
        let archiviert = |tab: &Tabelle, id: &str| tab.id(id).is_some_and(|i| !aktiv(&tab.saetze[&i]));
        let nach_name = ist.attribute.nach_name();
        let sichtbar: HashSet<(Option<i64>, String)> = ist.werte.saetze.values().filter(|s| aktiv(s)).map(|s| (m2o(s, "attribute_id"), t(s, "name").trim().to_owned())).collect();
        let mut attribute_weg: HashSet<String> = HashSet::new();
        let mut werte_weg: HashSet<String> = HashSet::new();
        self.attribute.retain(|name, a| {
            let zwilling = nach_name.get(name).map(|l| l[0]);
            let weg = archiviert(&ist.attribute, &a.id);
            if weg && zwilling.is_none() {
                attribute_weg.insert(name.clone());
                return false;
            }
            let satz = if weg { zwilling } else { ist.attribute.id(&a.id).or(zwilling) };
            a.werte.retain(|w| {
                let weg = ist.werte.id(&w.id).is_some_and(|i| ist.wert_archiviert(i)) && !sichtbar.contains(&(satz, w.name.clone()));
                if weg {
                    werte_weg.insert(w.id.clone());
                }
                !weg
            });
            true
        });
        let nach_name = ist.produkte.nach_name();
        let mut anzahl: HashMap<String, usize> = HashMap::new();
        for p in &self.produkte {
            *anzahl.entry(p.id.clone()).or_default() += 1;
        }
        self.produkte.retain_mut(|p| {
            if attribute_weg.contains(&p.attribut) {
                p.ohne_varianten = true;
                p.attribut.clear();
                p.werte.clear();
                (p.zeile[12], p.zeile[13]) = (Data::Empty, Data::Empty);
            }
            p.werte.retain(|w| !werte_weg.contains(w));
            let zwilling = || nach_name.get(&p.name).into_iter().flatten().any(|i| ist.kategorie(&ist.produkte.saetze[i]) == p.kategorie);
            // Bei doppelt vergebener ID ist nur das gleichnamige gemeint
            let gemeint = ist.produkte.id(&p.id).is_some_and(|i| ist.produkte.archiviert_als(i, &p.name)) || (archiviert(&ist.produkte, &p.id) && anzahl[&p.id] == 1 && !p.neu);
            !gemeint || zwilling()
        });
        vorher - (self.produkte.len() + self.attribute.len() + self.attribute.values().map(|a| a.werte.len()).sum::<usize>())
    }
    /// IDs der neuen Eintraege, damit sie beim naechsten Mal gleich bleiben
    fn nummern(&self) -> Nummern {
        let mut n = Nummern::default();
        n.produkte.extend(self.produkte.iter().filter(|p| p.neu).map(|p| (nummern::produkt(&p.name, &p.kategorie), p.id.clone())));
        n.attribute.extend(self.attribute.iter().filter(|(_, a)| a.neu).map(|(k, a)| (k.clone(), a.id.clone())));
        n.werte.extend(self.attribute.iter().flat_map(|(k, a)| a.werte.iter().filter(|w| w.neu).map(move |w| (nummern::wert(k, &w.name), w.id.clone()))));
        n
    }
}
fn leer_oder(t: &str) -> Data {
    if t.is_empty() { Data::Empty } else { Data::String(t.to_owned()) }
}

// ---------------------------------------------------------------- Ist: Odoo

/// Datensaetze eines Modells mit ihren External IDs
#[derive(Default)]
struct Tabelle {
    saetze: IndexMap<i64, Satz>,
    /// Datensatz -> External IDs
    ext: HashMap<i64, Vec<String>>,
    /// External ID -> Datensatz
    nach_ext: HashMap<String, i64>,
}
fn t(s: &Satz, f: &str) -> String {
    s.get(f).and_then(Value::as_str).unwrap_or("").to_owned()
}
/// Many2one: (ID, Name)
fn m2o(s: &Satz, f: &str) -> Option<i64> {
    s.get(f)?.get(0)?.as_i64()
}
fn m2m(s: &Satz, f: &str) -> Vec<i64> {
    s.get(f).and_then(Value::as_array).map(|a| a.iter().filter_map(Value::as_i64).collect()).unwrap_or_default()
}
/// Archivierte Eintraege blendet Odoo ueberall aus, auch der Import findet sie nicht ueber den Namen
fn aktiv(s: &Satz) -> bool {
    s.get("active").is_none_or(|a| a == true)
}
fn ja(s: &Satz, f: &str) -> bool {
    s.get(f).and_then(Value::as_bool).unwrap_or(false)
}
impl Tabelle {
    fn lies(o: &Odoo, modell: &str, felder: &[&str], mit_ids: bool) -> Result<Self> {
        let da = o.felder(modell, felder)?;
        let saetze: IndexMap<i64, Satz> = o.lies(modell, json!([]), &da)?.into_iter().filter_map(|s| Some((s.get("id")?.as_i64()?, s))).collect();
        let alle: Vec<i64> = saetze.keys().copied().collect();
        let ext = if mit_ids { o.external_ids(modell, &alle)? } else { HashMap::new() };
        let nach_ext = ext.iter().flat_map(|(i, e)| e.iter().map(|e| (e.clone(), *i))).collect();
        Ok(Self { saetze, ext, nach_ext })
    }
    fn id(&self, ext: &str) -> Option<i64> {
        self.nach_ext.get(ext).copied()
    }
    /// Beste External ID eines Datensatzes
    fn ext(&self, id: i64) -> Option<&str> {
        self.ext.get(&id)?.iter().min().map(String::as_str)
    }
    fn name(&self, id: i64) -> String {
        self.saetze.get(&id).map(|s| t(s, "name")).unwrap_or_default()
    }
    /// Archiviert und unter diesem Namen bekannt
    fn archiviert_als(&self, id: i64, name: &str) -> bool {
        !aktiv(&self.saetze[&id]) && sauber(&self.name(id)) == name
    }
    /// Nur aktive Eintraege
    fn nach_name(&self) -> HashMap<String, Vec<i64>> {
        let mut m: HashMap<String, Vec<i64>> = HashMap::new();
        for (i, s) in self.saetze.iter().filter(|(_, s)| aktiv(s)) {
            m.entry(sauber(&t(s, "name"))).or_default().push(*i);
        }
        m
    }
}
pub struct Ist {
    produkte: Tabelle,
    attribute: Tabelle,
    werte: Tabelle,
    linien: Tabelle,
    kategorien: Tabelle,
    /// fehlt ohne die App eCommerce
    ecommerce: Option<Tabelle>,
    tags: Tabelle,
    /// Feld -> technischer Wert -> englische Bezeichnung
    auswahl: HashMap<&'static str, HashMap<String, String>>,
    version: String,
    sprache: String,
}
/// Felder zu den Spalten C bis F im Blatt Attributes & Variants
const EINSTELLUNGEN: [&str; 4] = ["create_variant", "preview_variants", "display_type", "visibility"];
impl Ist {
    pub fn lies(o: &Odoo, melde: &dyn Fn(String)) -> Result<Self> {
        let mut auswahl = HashMap::new();
        for f in EINSTELLUNGEN {
            auswahl.insert(f, o.auswahl("product.attribute", f)?);
        }
        melde("Lese Kategorien und Tags aus Odoo …".into());
        let kategorien = Tabelle::lies(o, "product.category", &["name", "complete_name"], true)?;
        let tags = Tabelle::lies(o, "product.tag", &["name"], false)?;
        let ecommerce = Tabelle::lies(o, "product.public.category", &["name", "parent_id"], true).ok();
        melde("Lese Attribute und Varianten aus Odoo …".into());
        let attribute = Tabelle::lies(o, "product.attribute", &["name", "active", "create_variant", "preview_variants", "display_type", "visibility"], true)?;
        let werte = Tabelle::lies(o, "product.attribute.value", &["name", "attribute_id", "active", "default_extra_price"], true)?;
        let mut linien = Tabelle::lies(o, "product.template.attribute.line", &["product_tmpl_id", "attribute_id", "value_ids", "active"], false)?;
        linien.saetze.retain(|_, s| aktiv(s));
        melde("Lese Produkte aus Odoo …".into());
        let produkte = Tabelle::lies(o, "product.template", &["name", "active", "categ_id", "product_tag_ids", "list_price", "is_published", "is_storable"], true)?;
        Ok(Self { produkte, attribute, werte, linien, kategorien, ecommerce, tags, auswahl, version: o.version.clone(), sprache: o.sprache() })
    }
    /// Eine Variante ist auch dann unsichtbar, wenn ihr Attribut archiviert ist
    fn wert_archiviert(&self, id: i64) -> bool {
        let s = &self.werte.saetze[&id];
        !aktiv(s) || m2o(s, "attribute_id").and_then(|a| self.attribute.saetze.get(&a)).is_some_and(|a| !aktiv(a))
    }
    /// Kategorie eines Produkts, wie sie in der Liste steht
    fn kategorie(&self, s: &Satz) -> String {
        m2o(s, "categ_id").and_then(|k| self.kategorien.saetze.get(&k)).map(|k| ohne_all(&t(k, "complete_name")).to_owned()).unwrap_or_default()
    }
}

// ---------------------------------------------------------------- Vergleich

pub struct OdooErgebnis {
    pub abweichungen: Vec<Abweichung>,
    pub(crate) kategorien: Vec<Zeile>,
    pub(crate) ecommerce: Vec<Zeile>,
    pub(crate) tags: Vec<Zeile>,
    pub(crate) attribute: Vec<Zeile>,
    pub(crate) produkte: Vec<Zeile>,
    /// Vorhandene Produkte, nur die Spalten, die sich aendern duerfen. Ohne Attributspalten, denn leere Zellen
    /// dort loeschen in Odoo die Varianten.
    pub(crate) korrektur_kopf: Vec<String>,
    pub(crate) korrekturen: Vec<Zeile>,
    /// Varianten vorhandener Produkte
    ergaenzung_kopf: Vec<String>,
    pub(crate) ergaenzungen: Vec<Zeile>,
    pub(crate) koepfe: HashMap<&'static str, Vec<String>>,
    pub warnungen: Vec<String>,
    pub version: String,
    pub sprache: String,
    pub produkte_liste: usize,
    pub produkte_odoo: usize,
    /// Eintraege der Liste, die in Odoo archiviert sind und deshalb nicht verglichen wurden
    pub archiviert: usize,
    pub mit_spielabgleich: bool,
    /// IDs der Eintraege, die noch nicht in der Liste stehen
    pub nummern: Nummern,
    /// Kategoriepfad -> Datensatz in Odoo
    pub(crate) kategorie_satz: HashMap<String, i64>,
    /// Attributname -> Datensatz in Odoo
    pub(crate) attribut_satz: HashMap<String, i64>,
}

/// Der Benutzer hat die Produkte in Odoo meist unter "All" einsortiert, je nach Version steht das im Namen
fn ohne_all(k: &str) -> &str {
    k.strip_prefix("All / ").or_else(|| k.strip_prefix("Alle / ")).unwrap_or(k)
}
fn ids_unserer(e: &str, muster: &regex::Regex) -> bool {
    muster.is_match(e)
}
const EIGENE_ID: &str = "Die External ID in Odoo weicht ab. Trag die ID aus Odoo in deine Liste ein, sonst legt der Import das Ganze doppelt an";
const AM_ARCHIVIERTEN: &str = "Deine External ID gehört in Odoo zu einem archivierten Eintrag. Sichtbar ist ein anderer mit demselben Namen: Trag dessen ID in deine Liste ein";
const KEINE_ID: &str = "In Odoo von Hand angelegt, ohne External ID. Exportiere den Eintrag einmal aus Odoo (mit „kompatibel für Import“) und trag die ID in deine Liste ein";

struct Vergleich<'a> {
    soll: &'a Soll,
    ist: &'a Ist,
    a: Vec<Abweichung>,
    /// External ID der Liste -> die ID, die in Odoo gilt. None: laesst sich nicht ansprechen
    wert_id: HashMap<String, Option<String>>,
    /// External ID der Liste -> Datensatz in Odoo
    wert_satz: HashMap<String, i64>,
    /// Attributname der Liste -> Datensatz in Odoo
    attribut_satz: HashMap<String, i64>,
    attribut_unklar: HashSet<String>,
}
impl Vergleich<'_> {
    #[allow(clippy::too_many_arguments)]
    fn melde(&mut self, art: Art, bereich: &'static str, name: &str, id: &str, feld: &'static str, liste: impl Into<String>, odoo: impl Into<String>, hinweis: impl Into<String>) {
        self.a.push(Abweichung { art, bereich, name: name.into(), id: id.into(), feld, liste: liste.into(), odoo: odoo.into(), hinweis: hinweis.into() });
    }

    fn kategorien(&mut self) -> Vec<Zeile> {
        let ist = self.ist;
        let da: HashSet<String> = ist.kategorien.saetze.values().map(|s| ohne_all(&t(s, "complete_name")).to_owned()).collect();
        let mut fehlt = vec![];
        let mut soll: IndexSet<String> = IndexSet::new();
        for z in &self.soll.kategorien {
            let (id, ober, name) = (feld(z, 0), feld(z, 1), feld(z, 2));
            let pfad = if ober.is_empty() { name.clone() } else { format!("{ober} / {name}") };
            if name.is_empty() || !soll.insert(pfad.clone()) || da.contains(&pfad) {
                continue;
            }
            if let Some(i) = ist.kategorien.id(&id) {
                let odoo = ohne_all(&t(&ist.kategorien.saetze[&i], "complete_name")).to_owned();
                self.melde(Art::Falsch, KATEGORIEN, &pfad, &id, "Category", &pfad, odoo, "Der Import benennt sie um");
            } else {
                self.melde(Art::Fehlt, KATEGORIEN, &pfad, &id, "", &pfad, "", "");
            }
            fehlt.push(z.clone());
        }
        for p in &self.soll.produkte {
            if !p.kategorie.is_empty() && !da.contains(&p.kategorie) && soll.insert(p.kategorie.clone()) {
                self.melde(Art::VonHand, KATEGORIEN, &p.kategorie, "", "", &p.kategorie, "", "Wird im Blatt Products benutzt, fehlt aber im Blatt Kategorien und in Odoo");
            }
        }
        fehlt
    }
    fn ecommerce(&mut self) -> Vec<Zeile> {
        let ist = self.ist;
        let Some(tab) = &ist.ecommerce else { return vec![] };
        let ober = |s: &Satz| m2o(s, "parent_id").map(|i| tab.name(i)).unwrap_or_default();
        let da: HashSet<(String, String)> = tab.saetze.values().map(|s| (ober(s), t(s, "name"))).collect();
        let mut fehlt = vec![];
        for z in &self.soll.ecommerce {
            let (id, name, eltern) = (feld(z, 0), feld(z, 2), feld(z, 4));
            if name.is_empty() || da.contains(&(eltern.clone(), name.clone())) {
                continue;
            }
            let pfad = |o: &str, n: &str| if o.is_empty() { n.to_owned() } else { format!("{o} / {n}") };
            let soll = pfad(&eltern, &name);
            if let Some(i) = tab.id(&id) {
                let s = &tab.saetze[&i];
                self.melde(Art::Falsch, ECOMMERCE, &soll, &id, "Name", &soll, pfad(&ober(s), &t(s, "name")), "Der Import korrigiert Name und Elternkategorie");
            } else {
                self.melde(Art::Fehlt, ECOMMERCE, &soll, &id, "", &soll, "", "");
            }
            fehlt.push(z.clone());
        }
        fehlt
    }
    fn tags(&mut self) -> Vec<Zeile> {
        let ist = self.ist;
        let da: HashSet<String> = ist.tags.saetze.values().map(|s| t(s, "name")).collect();
        let mut fehlt: IndexMap<String, Zeile> = IndexMap::new();
        for z in &self.soll.tags {
            let name = feld(z, 1);
            if !name.is_empty() && !da.contains(&name) {
                fehlt.insert(name, z.clone());
            }
        }
        for p in &self.soll.produkte {
            for name in tagliste(&feld(&p.zeile, 11)) {
                if !da.contains(&name) {
                    fehlt.entry(name.clone()).or_insert_with(|| vec![Data::Empty, Data::String(name)]);
                }
            }
        }
        for (name, z) in &fehlt {
            self.melde(Art::Fehlt, TAGS, name, &feld(z, 0), "", name, "", "");
        }
        fehlt.into_values().collect()
    }

    fn attribute(&mut self) -> Vec<Zeile> {
        let (soll, ist) = (self.soll, self.ist);
        let nach_name = ist.attribute.nach_name();
        let bekannt: HashSet<&str> = soll.attribute.values().flat_map(|a| a.werte.iter().map(|w| w.id.as_str())).collect();
        let mut zeilen = vec![];
        for (name, a) in &soll.attribute {
            // Zeilen, die in die Excel muessen: Wert und seine Einstellungen
            let mut aus: Vec<Vec<Data>> = vec![];
            let mut satz = ist.attribute.id(&a.id);
            if satz.is_some_and(|i| !aktiv(&ist.attribute.saetze[&i])) {
                satz = nach_name.get(name).map(|l| l[0]);
                let odoo = satz.and_then(|i| ist.attribute.ext(i)).unwrap_or("").to_owned();
                self.melde(Art::VonHand, ATTRIBUTE, name, &a.id, "External ID", &a.id, odoo, AM_ARCHIVIERTEN);
                self.attribut_unklar.insert(name.clone());
            }
            let mut kopf_noetig = false;
            if satz.is_none() {
                if let Some(i) = nach_name.get(name).map(|l| l[0]) {
                    let odoo = ist.attribute.ext(i).unwrap_or("").to_owned();
                    let hinweis = if odoo.is_empty() { KEINE_ID } else { EIGENE_ID };
                    self.melde(Art::VonHand, ATTRIBUTE, name, &a.id, "External ID", &a.id, odoo, hinweis);
                    satz = Some(i);
                    self.attribut_unklar.insert(name.clone());
                } else {
                    let namen: Vec<&str> = a.werte.iter().filter(|w| !w.id.is_empty()).map(|w| w.name.as_str()).collect();
                    self.melde(Art::Fehlt, ATTRIBUTE, name, &a.id, "", namen.join(", "), "", format!("Ganzes Attribut mit {} Varianten", namen.len()));
                }
            }
            if let Some(i) = satz {
                self.attribut_satz.insert(name.clone(), i);
                let odoo = t(&ist.attribute.saetze[&i], "name");
                if odoo != *name && !self.attribut_unklar.contains(name) {
                    let hinweis = if odoo.trim() == name { "Leerzeichen am Rand in Odoo, dadurch findet der Produktimport das Attribut nicht" } else { "" };
                    self.melde(Art::Falsch, ATTRIBUTE, name, &a.id, "Attribute", name, format!("„{odoo}“"), hinweis);
                    kopf_noetig = true;
                }
                let modus = ist.auswahl["create_variant"].get(&t(&ist.attribute.saetze[&i], "create_variant")).cloned().unwrap_or_default();
                let soll_modus = feld(&a.einstellungen, 0);
                if !soll_modus.is_empty() && modus != soll_modus {
                    self.melde(Art::VonHand, ATTRIBUTE, name, &a.id, "Variant Creation Mode", soll_modus, modus, "Odoo lässt das nicht mehr ändern, sobald ein Produkt das Attribut nutzt");
                }
                if nach_name.get(name).is_some_and(|l| l.len() > 1) {
                    self.melde(Art::VonHand, ATTRIBUTE, name, &a.id, "Attribute", name, format!("{}× vorhanden (Datenbank-ID {})", nach_name[name].len(), nach_name[name].iter().map(i64::to_string).collect::<Vec<_>>().join(", ")), "Mehrere sichtbare Attribute mit diesem Namen. Der Import nimmt das erste, bitte zusammenführen oder umbenennen");
                }
            }
            let mut in_odoo: Vec<i64> = ist.werte.saetze.iter().filter(|(_, s)| satz.is_some() && m2o(s, "attribute_id") == satz).map(|(i, _)| *i).collect();
            for w in &a.werte {
                let zeige = format!("{name}: {}", w.name);
                let wert = |rest: Vec<Data>| [vec![Data::String(w.name.clone()), leer_oder(&w.id)], rest].concat();
                if let Some(i) = ist.werte.id(&w.id).filter(|i| !w.id.is_empty() && !ist.wert_archiviert(*i)) {
                    in_odoo.retain(|x| *x != i);
                    self.wert_satz.insert(w.id.clone(), i);
                    self.wert_id.insert(w.id.clone(), Some(w.id.clone()));
                    let s = &ist.werte.saetze[&i];
                    if m2o(s, "attribute_id") != satz {
                        let da = m2o(s, "attribute_id").map(|a| ist.attribute.name(a)).unwrap_or_default();
                        self.melde(Art::VonHand, ATTRIBUTE, &zeige, &w.id, "Attribute", name, da, "Die Variante hängt in Odoo an einem anderen Attribut, das lässt sich dort nicht verschieben");
                        self.wert_id.insert(w.id.clone(), None);
                    } else if t(s, "name") != w.name {
                        let preis = s.get("default_extra_price").and_then(Value::as_f64).unwrap_or(0.0);
                        self.melde(Art::Falsch, ATTRIBUTE, &zeige, &w.id, "Values / Value", &w.name, format!("„{}“", t(s, "name")), "");
                        aus.push(wert(vec![Data::Float(preis)]));
                    }
                } else if let Some(i) = in_odoo.iter().copied().find(|i| aktiv(&ist.werte.saetze[i]) && ist.werte.name(*i).trim() == w.name) {
                    in_odoo.retain(|x| *x != i);
                    let odoo = ist.werte.ext(i).map(str::to_owned);
                    if !w.id.is_empty() {
                        self.wert_satz.insert(w.id.clone(), i);
                        self.wert_id.insert(w.id.clone(), odoo.clone());
                    }
                    let hinweis = if odoo.is_none() { KEINE_ID } else if w.id.is_empty() { "In deiner Liste fehlt die External ID. Trag die aus Odoo ein" } else { EIGENE_ID };
                    self.melde(Art::VonHand, ATTRIBUTE, &zeige, &w.id, "Values / External ID", &w.id, odoo.unwrap_or_default(), hinweis);
                } else {
                    let unklar = self.attribut_unklar.contains(name);
                    if w.id.is_empty() {
                        self.melde(Art::VonHand, ATTRIBUTE, &zeige, "", "Values / External ID", "", "", "Die Variante fehlt in Odoo und hat in deiner Liste keine External ID. Bitte eine vergeben");
                        continue;
                    }
                    let hinweis = if unklar { "Erst die External ID des Attributs klären" } else { "" };
                    self.wert_id.insert(w.id.clone(), (!unklar).then(|| w.id.clone()));
                    if satz.is_some() {
                        self.melde(Art::Fehlt, ATTRIBUTE, &zeige, &w.id, "Values / Value", &w.name, "", hinweis);
                    }
                    aus.push(wert(w.rest.clone()));
                }
            }
            // Varianten, die in der Liste zu einem anderen Attribut gehoeren, sind dort schon gemeldet
            for i in in_odoo.into_iter().filter(|i| aktiv(&ist.werte.saetze[i]) && !ist.werte.ext(*i).is_some_and(|e| bekannt.contains(e))) {
                let id = ist.werte.ext(i).unwrap_or("").to_owned();
                self.melde(Art::NurOdoo, ATTRIBUTE, &format!("{name}: {}", ist.werte.name(i)), &id, "Values / Value", "", ist.werte.name(i), "Steht nicht in deiner Liste");
            }
            if self.attribut_unklar.contains(name) || (aus.is_empty() && !kopf_noetig && satz.is_some()) {
                continue;
            }
            // Vorhandene Attribute behalten ihre Einstellungen aus Odoo
            let einstellungen: Vec<Data> = match satz {
                Some(i) => EINSTELLUNGEN.iter().map(|f| leer_oder(ist.auswahl[f].get(&t(&ist.attribute.saetze[&i], f)).map_or("", String::as_str))).collect(),
                None => a.einstellungen.clone(),
            };
            if aus.is_empty() {
                // Leere Varianten-Zellen versteht Odoo als "alle loeschen", deshalb eine vorhandene mitgeben
                let halt = satz.is_some().then(|| ist.werte.saetze.iter().find_map(|(i, s)| ist.werte.ext(*i).filter(|_| m2o(s, "attribute_id") == satz).map(|e| (s, e)))).flatten();
                let Some((s, e)) = halt else {
                    if satz.is_none() {
                        zeilen.push([vec![Data::String(name.clone()), leer_oder(&a.id)], einstellungen].concat());
                    }
                    continue;
                };
                let preis = s.get("default_extra_price").and_then(Value::as_f64).unwrap_or(0.0);
                aus.push(vec![Data::String(t(s, "name")), Data::String(e.to_owned()), Data::Float(preis)]);
            }
            for (i, w) in aus.into_iter().enumerate() {
                let kopf = if i == 0 { [vec![Data::String(name.clone()), leer_oder(&a.id)], einstellungen.clone()].concat() } else { vec![Data::Empty; 6] };
                zeilen.push([kopf, w].concat());
            }
        }
        for (i, s) in ist.attribute.saetze.iter().filter(|(_, s)| aktiv(s)) {
            if let Some(e) = ist.attribute.ext(*i).filter(|e| ids_unserer(e, re!(r"^attributeID\d+$")) && !soll.attribute.values().any(|a| a.id == *e)) {
                self.melde(Art::NurOdoo, ATTRIBUTE, &t(s, "name"), e, "Attribute", "", t(s, "name"), "Steht nicht in deiner Liste");
            }
        }
        zeilen
    }

    fn produkte(&mut self, opt: Optionen) -> (Vec<Zeile>, Vec<Aenderung>) {
        let (soll, ist) = (self.soll, self.ist);
        let nach_name = ist.produkte.nach_name();
        let mut linien: HashMap<i64, Vec<i64>> = HashMap::new();
        for (i, l) in &ist.linien.saetze {
            linien.entry(m2o(l, "product_tmpl_id").unwrap_or(0)).or_default().push(*i);
        }
        let mut anzahl: HashMap<&str, usize> = HashMap::new();
        for p in &soll.produkte {
            *anzahl.entry(&p.id).or_default() += 1;
        }
        let kategorie_von = |s: &Satz| ist.kategorie(s);
        let (mut neu, mut geaendert) = (vec![], vec![]);
        let mut vergeben: HashSet<&str> = HashSet::new();
        for p in &soll.produkte {
            // Bei doppelter ID gilt sie fuer das Produkt, das in Odoo so heisst, sonst fuer das erste
            let doppelt = anzahl[p.id.as_str()] > 1;
            let zweites = doppelt && ist.produkte.id(&p.id).map_or(vergeben.contains(p.id.as_str()), |i| sauber(&ist.produkte.name(i)) != p.name);
            if p.id.is_empty() || zweites {
                let hinweis = if doppelt { "Diese External ID haben in deiner Liste mehrere Produkte. Bitte eine eigene vergeben, sonst überschreibt der Import das andere" } else { "In deiner Liste fehlt die External ID" };
                let odoo = ist.produkte.id(&p.id).map(|i| ist.produkte.name(i)).unwrap_or_default();
                self.melde(Art::VonHand, PRODUCTS, &p.name, &p.id, "External ID", &p.name, odoo, hinweis);
                continue;
            }
            vergeben.insert(&p.id);
            let mut stimmt = true;
            let mut fehlende_ids = vec![];
            let werte: Vec<String> = (p.werte.iter())
                .filter_map(|w| {
                    let e = self.wert_id.get(w).cloned().flatten();
                    if e.is_none() {
                        fehlende_ids.push(w.clone());
                    }
                    e
                })
                .collect();
            if !fehlende_ids.is_empty() || (!p.attribut.is_empty() && !soll.attribute.contains_key(&p.attribut)) {
                stimmt = false;
            }
            let Some(satz) = ist.produkte.id(&p.id) else {
                let gleich = nach_name.get(&p.name).into_iter().flatten().find(|i| kategorie_von(&ist.produkte.saetze[*i]) == p.kategorie);
                if let Some(i) = gleich {
                    let odoo = ist.produkte.ext(*i).unwrap_or("").to_owned();
                    let hinweis = if odoo.is_empty() { KEINE_ID } else { EIGENE_ID };
                    self.melde(Art::VonHand, PRODUCTS, &p.name, &p.id, "External ID", &p.id, odoo, hinweis);
                    continue;
                }
                let hinweis = if p.ohne_varianten { "Das Attribut ist in Odoo archiviert, deshalb ohne Varianten".into() } else if stimmt { String::new() } else { "Attribut oder Varianten sind in Odoo oder in der Liste noch unklar, deshalb ohne Varianten ausgegeben. Bitte erst das klären".into() };
                self.melde(Art::Fehlt, PRODUCTS, &p.name, &p.id, "", &p.name, "", hinweis);
                let mut z = p.zeile.clone();
                if stimmt {
                    z[13] = leer_oder(&werte.join(","));
                } else {
                    (z[12], z[13]) = (Data::Empty, Data::Empty);
                }
                neu.push(z);
                continue;
            };
            let s = &ist.produkte.saetze[&satz];
            if !aktiv(s) {
                let zwilling = nach_name.get(&p.name).and_then(|l| l.iter().find(|i| kategorie_von(&ist.produkte.saetze[*i]) == p.kategorie));
                let odoo = zwilling.and_then(|z| ist.produkte.ext(*z)).unwrap_or("").to_owned();
                self.melde(Art::VonHand, PRODUCTS, &p.name, &p.id, "External ID", &p.id, odoo, AM_ARCHIVIERTEN);
                continue;
            }
            let mut noetig = false;
            let mut falsch = |v: &mut Self, feld, liste: &str, odoo: String, hinweis: &str| {
                v.melde(Art::Falsch, PRODUCTS, &p.name, &p.id, feld, liste, odoo, hinweis);
                noetig = true;
            };
            if sauber(&t(s, "name")) != p.name {
                falsch(self, "Name", &p.name, t(s, "name"), "");
            }
            let kat = kategorie_von(s);
            if kat != p.kategorie {
                falsch(self, "Product Category", &p.kategorie, kat, "");
            }
            let tags_odoo: IndexSet<String> = m2m(s, "product_tag_ids").into_iter().map(|i| ist.tags.name(i)).filter(|n| !n.is_empty()).collect();
            let mut tags = tags_odoo.clone();
            tags.extend(tagliste(&feld(&p.zeile, 11)));
            let tags_neu = tags.len() > tags_odoo.len();
            if tags_neu {
                let fehlt: Vec<&str> = tags.iter().skip(tags_odoo.len()).map(String::as_str).collect();
                falsch(self, "Tags", &feld(&p.zeile, 11), tags_odoo.iter().cloned().collect::<Vec<_>>().join(","), &format!("Fehlt: {}", fehlt.join(", ")));
            }
            if opt.einstellungen {
                let (soll_preis, preis) = (p.zeile[3].clone(), s.get("list_price").and_then(Value::as_f64).unwrap_or(0.0));
                if matches!(soll_preis, Data::Float(x) if (x - preis).abs() > 0.004) {
                    falsch(self, "Sales Price", &text(&soll_preis), preis.to_string(), "");
                }
                for (sp, f, titel) in [(9, "is_published", "is published"), (10, "is_storable", "track inventory")] {
                    let l = feld(&p.zeile, sp);
                    let w = ["WAHR", "TRUE", "1.0"].contains(&l.to_uppercase().as_str());
                    if s.contains_key(f) && !l.is_empty() && w != ja(s, f) {
                        falsch(self, titel, &l, if ja(s, f) { "WAHR" } else { "FALSCH" }.into(), "");
                    }
                }
            }
            // ---- Attribut und Varianten
            let mut vorhanden = linien.get(&satz).cloned().unwrap_or_default();
            vorhanden.retain(|l| m2o(&ist.linien.saetze[l], "attribute_id").and_then(|a| ist.attribute.saetze.get(&a)).is_none_or(aktiv));
            if p.ohne_varianten {
                vorhanden.clear();
            }
            let attribut = self.attribut_satz.get(&p.attribut).copied();
            let passend: Vec<i64> = vorhanden.iter().copied().filter(|l| attribut.is_some() && m2o(&ist.linien.saetze[l], "attribute_id") == attribut).collect();
            let namen = |v: &Self, l: &[String]| l.iter().map(|w| v.wertname(w)).collect::<Vec<_>>().join(", ");
            let mut linie = None;
            for l in vorhanden.iter().filter(|l| !passend.contains(l)) {
                let x = &ist.linien.saetze[l];
                let odoo = m2o(x, "attribute_id").map(|a| ist.attribute.name(a)).unwrap_or_default();
                let hinweis = if p.attribut.is_empty() { "In deiner Liste hat das Produkt keine Varianten" } else { "Odoo kann das Attribut einer vorhandenen Zeile nicht tauschen. Bitte dort die Zeile entfernen" };
                self.melde(Art::VonHand, PRODUCTS, &p.name, &p.id, "Product Attributes / Attribute", &p.attribut, odoo, hinweis);
            }
            if passend.len() > 1 {
                self.melde(Art::VonHand, PRODUCTS, &p.name, &p.id, "Product Attributes / Attribute", &p.attribut, format!("{}× dasselbe Attribut", passend.len()), "Doppelte Attributzeile, erzeugt falsche Kombinationen. Bitte in Odoo eine Zeile löschen");
            } else if let Some(l) = passend.first() {
                let odoo_werte = m2m(&ist.linien.saetze[l], "value_ids");
                let fehlt: Vec<String> = p.werte.iter().filter(|w| self.wert_satz.get(*w).is_none_or(|i| !odoo_werte.contains(i))).cloned().collect();
                let zuviel: Vec<i64> = odoo_werte.iter().copied().filter(|i| ist.werte.saetze.get(i).is_none_or(aktiv) && !p.werte.iter().any(|w| self.wert_satz.get(w) == Some(i))).collect();
                let alt: Option<Vec<String>> = odoo_werte.iter().map(|i| ist.werte.ext(*i).map(str::to_owned)).collect();
                if !zuviel.is_empty() {
                    let zuviel = zuviel.iter().map(|i| ist.werte.name(*i)).collect::<Vec<_>>().join(", ");
                    self.melde(Art::NurOdoo, PRODUCTS, &p.name, &p.id, "Product Attributes / Values", "", zuviel, "Diese Varianten stehen nicht in deiner Liste. Beim Import bleiben sie erhalten");
                }
                if let (Some(alt), true) = (&alt, stimmt) {
                    let alle: IndexSet<String> = alt.iter().cloned().chain(werte.iter().cloned()).collect();
                    linie = Some((Some(*l), alle.into_iter().collect::<Vec<_>>()));
                }
                if fehlt.is_empty() {
                    linie = None;
                } else {
                    if linie.is_some() {
                        self.melde(Art::Falsch, PRODUCTS, &p.name, &p.id, "Product Attributes / Values", namen(self, &p.werte), odoo_werte.iter().map(|i| ist.werte.name(*i)).collect::<Vec<_>>().join(", "), format!("Fehlt: {}", namen(self, &fehlt)));
                    } else {
                        self.melde(Art::VonHand, PRODUCTS, &p.name, &p.id, "Product Attributes / Values", namen(self, &fehlt), "", "Fehlende Varianten, die sich wegen unklarer External IDs nicht importieren lassen");
                    }
                }
            } else if !p.attribut.is_empty() {
                if stimmt && !werte.is_empty() && vorhanden.is_empty() {
                    linie = Some((None, werte.clone()));
                    self.melde(Art::Falsch, PRODUCTS, &p.name, &p.id, "Product Attributes / Attribute", &p.attribut, "", format!("Das Produkt hat in Odoo keine Varianten. Es kommen dazu: {}", namen(self, &p.werte)));
                } else if vorhanden.is_empty() {
                    self.melde(Art::VonHand, PRODUCTS, &p.name, &p.id, "Product Attributes / Attribute", &p.attribut, "", "Das Attribut oder seine Varianten stehen nicht sauber im Blatt Attributes & Variants");
                }
            }
            if noetig || linie.is_some() {
                // Beim Import zaehlt der Name, unter dem Odoo das Attribut kennt. Umbenannte sind dann schon richtig.
                let attributname = attribut.filter(|_| self.attribut_unklar.contains(&p.attribut)).map_or_else(|| p.attribut.clone(), |a| ist.attribute.name(a));
                geaendert.push(Aenderung { zeile: p.zeile.clone(), korrektur: noetig, attribut: attributname, linie, tags: tags.into_iter().collect(), tags_neu });
            }
        }
        for (i, s) in ist.produkte.saetze.iter().filter(|(_, s)| aktiv(s)) {
            if let Some(e) = ist.produkte.ext(*i).filter(|e| ids_unserer(e, re!(r"^productid\d+$")) && !anzahl.contains_key(e)) {
                self.melde(Art::NurOdoo, PRODUCTS, &t(s, "name"), e, "Name", "", t(s, "name"), "Steht nicht in deiner Liste");
            }
        }
        (neu, geaendert)
    }
    fn wertname(&self, id: &str) -> String {
        self.soll.attribute.values().flat_map(|a| &a.werte).find(|w| w.id == id).map_or_else(|| id.to_owned(), |w| w.name.clone())
    }
}
struct Aenderung {
    zeile: Zeile,
    /// Name, Kategorie, Tags oder Einstellungen stimmen nicht
    korrektur: bool,
    attribut: String,
    /// Attributzeile in Odoo (None = neu) und alle Varianten-IDs
    linie: Option<(Option<i64>, Vec<String>)>,
    tags: Vec<String>,
    tags_neu: bool,
}
pub(crate) fn tagliste(t: &str) -> Vec<String> {
    t.split(',').map(|t| t.trim().to_owned()).filter(|t| !t.is_empty()).collect()
}

/// Hoechste Nummer je Praefix in Odoo
fn hoechste_ids(ist: &Ist) -> std::collections::BTreeMap<String, u64> {
    let mut aus = std::collections::BTreeMap::new();
    for e in [&ist.produkte, &ist.attribute, &ist.werte, &ist.kategorien].into_iter().flat_map(|t| t.nach_ext.keys()) {
        let Some(m) = re!(r"^(productid|attributeID|variantID|katergorieid)(\d+)$").captures(e) else { continue };
        let n: u64 = m[2].parse().unwrap_or(0);
        let alt = aus.entry(m[1].to_owned()).or_insert(0);
        *alt = n.max(*alt);
    }
    aus
}

pub fn vergleiche(mut soll: Soll, ist: &Ist, opt: Optionen) -> OdooErgebnis {
    soll.gleiche_ids(ist);
    let nummern = Nummern { odoo: hoechste_ids(ist), ..soll.nummern() };
    let archiviert = soll.ohne_archivierte(ist);
    let soll = &soll;
    let mut v = Vergleich { soll, ist, a: vec![], wert_id: HashMap::new(), wert_satz: HashMap::new(), attribut_satz: HashMap::new(), attribut_unklar: HashSet::new() };
    let (kategorien, ecommerce, tags) = (v.kategorien(), v.ecommerce(), v.tags());
    let attribute = v.attribute();
    let (produkte, geaendert) = v.produkte(opt);
    // Nur Spalten, die wirklich gebraucht werden: alles andere in Odoo bleibt unberuehrt
    let k = &soll.koepfe[PRODUCTS];
    let titel = |i: usize| k.get(i).cloned().unwrap_or_default();
    let mit_tags = geaendert.iter().any(|g| g.tags_neu);
    let ergaenzung_kopf = vec![titel(0), titel(1), "Product Attributes / Database ID".into(), titel(12), titel(13)];
    let mut korrektur_kopf = vec![titel(0), titel(1), titel(2)];
    if mit_tags {
        korrektur_kopf.push(titel(11));
    }
    if opt.einstellungen {
        korrektur_kopf.extend([titel(3), titel(9), titel(10)]);
    }
    let (mut korrekturen, mut ergaenzungen) = (vec![], vec![]);
    for g in geaendert {
        if g.korrektur {
            let mut z = g.zeile[..3].to_vec();
            if mit_tags {
                z.push(leer_oder(&g.tags.join(",")));
            }
            if opt.einstellungen {
                z.extend([3, 9, 10].map(|i| g.zeile[i].clone()));
            }
            korrekturen.push(z);
        }
        if let Some((l, w)) = g.linie {
            ergaenzungen.push([g.zeile[..2].to_vec(), vec![l.map_or(Data::Empty, |l| Data::String(l.to_string())), Data::String(g.attribut), Data::String(w.join(","))]].concat());
        }
    }
    let mut warnungen = vec![];
    if ist.ecommerce.is_none() && !soll.ecommerce.is_empty() {
        warnungen.push("Die eCommerce-Kategorien sind in Odoo nicht lesbar (App nicht installiert oder kein Recht) und wurden nicht verglichen.".to_owned());
    }
    let kategorie_satz = ist.kategorien.saetze.iter().rev().map(|(i, s)| (ohne_all(&t(s, "complete_name")).to_owned(), *i)).collect();
    // auch unter dem Namen in Odoo, falls der abweicht
    let mut attribut_satz = v.attribut_satz.clone();
    for i in v.attribut_satz.values() {
        attribut_satz.entry(ist.attribute.name(*i)).or_insert(*i);
    }
    let mut abweichungen = v.a;
    abweichungen.sort_by_key(|a| a.art);
    OdooErgebnis {
        kategorie_satz, attribut_satz, abweichungen, kategorien, ecommerce, tags, attribute, produkte, korrektur_kopf, korrekturen, ergaenzung_kopf, ergaenzungen, koepfe: soll.koepfe.clone(), warnungen,
        version: ist.version.clone(), sprache: ist.sprache.clone(), produkte_liste: soll.produkte.len(), produkte_odoo: ist.produkte.saetze.values().filter(|s| aktiv(s)).count(), mit_spielabgleich: soll.mit_spielabgleich, nummern, archiviert,
    }
}

impl OdooErgebnis {
    pub fn anzahl(&self, art: Art) -> usize {
        self.abweichungen.iter().filter(|a| a.art == art).count()
    }
    pub fn hinweise(&self) -> Vec<(String, Option<usize>)> {
        let z = |t: &str, n: usize| (t.to_owned(), Some(n));
        let t = |t: &str| (t.to_owned(), None);
        let mut h = vec![t("Abgleich der Liste mit Odoo"), t("")];
        h.extend(Art::ALLE.map(|a| z(a.name(), self.anzahl(a))));
        h.extend([z("Produkte in der Liste", self.produkte_liste), z("Produkte in Odoo", self.produkte_odoo), z("In Odoo archiviert, nicht verglichen", self.archiviert), t("")]);
        if self.mit_spielabgleich {
            h.push(t("Verglichen wurde deine Liste samt den neuen Einträgen aus dem Vergleich mit dem Spiel."));
        }
        h.extend([
            t("Das Blatt Abweichungen nennt jeden Unterschied mit dem Wert aus der Liste und aus Odoo."),
            t(""),
            t("Import-Reihenfolge in Odoo (es gibt nur Blätter, in denen etwas steht)"),
            t("1. Kategorien, Ecommerce Kategorien und Tags"),
            t("2. Attributes & Variants"),
            t("3. Products (fehlende Produkte)"),
            t("4. Products Korrektur (Name, Kategorie, Tags vorhandener Produkte)"),
            t("5. Products Ergänzung (Varianten vorhandener Produkte). Schalte dafür in Odoo vorher den Entwicklermodus ein, sonst fehlt das Feld „Product Attributes / Database ID“. Ohne diese Zuordnung legt Odoo doppelte Attributzeilen an."),
            t(""),
            t("Prüfe beim Import immer, ob alle Spalten zugeordnet sind, vor allem jede External ID. Ist Odoo auf Deutsch gestellt, erkennt es „External ID“ nicht von selbst und würde alles doppelt anlegen."),
            t("Mach vor dem ersten Import eine Sicherung und probiere ihn mit wenigen Zeilen aus."),
            t("„Von Hand klären“ und „Nur in Odoo“ stehen nur im Blatt Abweichungen. Der Import ändert daran nichts."),
            t("Varianten und Tags, die es nur in Odoo gibt, bleiben beim Import erhalten."),
        ]);
        h.push((format!("Namen gelten in der Sprache deines Odoo-Benutzers ({}). Importiere mit demselben Benutzer.", self.sprache), None));
        if !self.warnungen.is_empty() {
            h.push(t(""));
            h.extend(self.warnungen.iter().map(|w| t(w)));
        }
        h
    }
    pub fn speichere(&self, ziel: &Path) -> Result<()> {
        let normal = Format::new().set_font_name("Calibri").set_font_size(12);
        let kopf = Format::new().set_font_name("Arial").set_font_size(12).set_bold();
        let umbruch = normal.clone().set_text_wrap().set_align(FormatAlign::Top);
        let mut wb = Workbook::new();
        let blatt = wb.add_worksheet().set_name("Hinweise")?;
        blatt.set_column_width(0, 90)?.set_column_width(1, 12)?;
        for (i, (t, n)) in self.hinweise().iter().enumerate() {
            let f = if i == 0 { normal.clone().set_font_size(16).set_bold() } else if t.starts_with("Import-Reihenfolge") { umbruch.clone().set_bold() } else { umbruch.clone() };
            if !t.is_empty() {
                blatt.write_with_format(i as u32, 0, t, &f)?;
            }
            if let Some(n) = n {
                blatt.write_with_format(i as u32, 1, *n as u32, &normal)?;
            }
        }
        let blatt = wb.add_worksheet().set_name("Abweichungen")?;
        let titel = ["Art", "Bereich", "Name", "External ID", "Feld", "In deiner Liste", "In Odoo", "Hinweis"].map(str::to_owned);
        kopfzeile(blatt, &titel, &[18.0, 24.0, 50.0, 20.0, 32.0, 45.0, 45.0, 80.0], &kopf)?;
        let farbe = |a: Art| match a {
            Art::Fehlt => 0xFFF2CC,
            Art::Falsch => 0xF8CBAD,
            Art::VonHand => 0xDDEBF7,
            Art::NurOdoo => 0xEDEDED,
        };
        for (i, a) in self.abweichungen.iter().enumerate() {
            let z = i as u32 + 1;
            blatt.write_with_format(z, 0, a.art.name(), &normal.clone().set_background_color(Color::RGB(farbe(a.art))))?;
            for (j, t) in [a.bereich, &a.name, &a.id, a.feld, &a.liste, &a.odoo, &a.hinweis].into_iter().enumerate().filter(|(_, t)| !t.is_empty()) {
                blatt.write_with_format(z, j as u16 + 1, t, &normal)?;
            }
        }
        if !self.abweichungen.is_empty() {
            blatt.autofilter(0, 0, self.abweichungen.len() as u32, 7)?;
        }
        let klein: &[f64] = &[20.0, 24.0, 42.0, 14.0, 24.0];
        let breit: &[f64] = &[55.6, 16.3, 40.5, 14.1, 19.1, 19.0, 40.5, 26.5, 19.3, 12.8, 17.8, 30.5, 37.3, 60.0];
        for (name, k, zeilen, breiten) in [
            (KATEGORIEN, &self.koepfe[KATEGORIEN], &self.kategorien, klein),
            (ECOMMERCE, &self.koepfe[ECOMMERCE], &self.ecommerce, klein),
            (TAGS, &self.koepfe[TAGS], &self.tags, klein),
            (ATTRIBUTE, &self.koepfe[ATTRIBUTE], &self.attribute, &[45.0, 20.0, 22.0, 18.0, 13.0, 11.0, 40.0, 20.0, 25.0, 32.0]),
            (PRODUCTS, &self.koepfe[PRODUCTS], &self.produkte, breit),
            ("Products Korrektur", &self.korrektur_kopf, &self.korrekturen, &[55.6, 16.3, 40.5, 30.5, 14.1, 12.8, 17.8]),
            ("Products Ergänzung", &self.ergaenzung_kopf, &self.ergaenzungen, &[55.6, 16.3, 34.0, 37.3, 60.0]),
        ] {
            if zeilen.is_empty() {
                continue;
            }
            let blatt = wb.add_worksheet().set_name(name)?;
            kopfzeile(blatt, k, &breiten[..breiten.len().min(k.len())], &kopf)?;
            for (i, z) in zeilen.iter().enumerate() {
                for (j, d) in z.iter().enumerate() {
                    schreibe(blatt, i as u32 + 1, j as u16, d, &normal)?;
                }
            }
        }
        wb.save(ziel).with_context(|| format!("{} lässt sich nicht speichern. Ist die Datei noch in Excel geöffnet?", ziel.display()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tabelle(saetze: Value) -> Tabelle {
        let mut tab = Tabelle::default();
        for s in saetze.as_array().unwrap() {
            let id = s["id"].as_i64().unwrap();
            if let Some(e) = s["ext"].as_str() {
                tab.ext.insert(id, vec![e.into()]);
                tab.nach_ext.insert(e.into(), id);
            }
            tab.saetze.insert(id, s.as_object().unwrap().clone());
        }
        tab
    }
    /// Odoo mit einem Helm in den Varianten Default und Handarbeit
    fn ist() -> Ist {
        let auswahl = EINSTELLUNGEN.map(|f| (f, HashMap::from([("x".to_owned(), "Instantly".to_owned())]))).into();
        Ist {
            produkte: tabelle(json!([{ "id": 1, "ext": "productid000001", "name": "Calva Helmet", "active": true, "categ_id": [5, ""], "product_tag_ids": [] }, { "id": 2, "ext": "productid000002", "name": "Fremdes Produkt", "active": true, "categ_id": [5, ""] }])),
            attribute: tabelle(json!([{ "id": 10, "ext": "attributeID0000001", "name": "Calva Helmet", "create_variant": "x" }])),
            werte: tabelle(json!([{ "id": 20, "ext": "variantID0000001", "name": "Default", "attribute_id": [10, ""] }, { "id": 21, "ext": "__export__.wert_21", "name": "Handarbeit", "attribute_id": [10, ""] }])),
            linien: tabelle(json!([{ "id": 30, "product_tmpl_id": [1, ""], "attribute_id": [10, ""], "value_ids": [20, 21] }])),
            kategorien: tabelle(json!([{ "id": 5, "name": "Helmet", "complete_name": "All / Armor / Helmet" }])),
            ecommerce: None,
            tags: Tabelle::default(),
            auswahl,
            version: "19.0".into(),
            sprache: "de_DE".into(),
        }
    }
    fn produkt(name: &str, id: &str, attribut: &str, werte: &[&str], neu: bool) -> SollProdukt {
        let mut zeile = vec![Data::Empty; 14];
        for (i, t) in [(0, name), (1, id), (2, "Armor / Helmet"), (12, attribut)] {
            zeile[i] = leer_oder(t);
        }
        SollProdukt { name: name.into(), id: id.into(), kategorie: "Armor / Helmet".into(), neu, attribut: attribut.into(), werte: werte.iter().map(|w| w.to_string()).collect(), ohne_varianten: false, zeile }
    }
    fn soll(produkte: Vec<SollProdukt>, werte: &[(&str, &str, bool)]) -> Soll {
        let werte = werte.iter().map(|(n, i, neu)| SollWert { name: n.to_string(), id: i.to_string(), neu: *neu, rest: vec![] }).collect();
        let a = SollAttribut { id: "attributeID0000001".into(), neu: false, einstellungen: vec![Data::Empty; 4], werte };
        let koepfe = [PRODUCTS, ATTRIBUTE, KATEGORIEN, ECOMMERCE, TAGS].map(|n| (n, vec![])).into();
        Soll { produkte, attribute: [("Calva Helmet".to_owned(), a)].into_iter().collect(), kategorien: vec![], ecommerce: vec![], tags: vec![], koepfe, mit_spielabgleich: false }
    }
    #[test]
    fn fehlende_variante_behaelt_was_in_odoo_steht() {
        let p = produkt("Calva Helmet", "productid000001", "Calva Helmet", &["variantID0000001", "variantID0000002"], false);
        let e = vergleiche(soll(vec![p], &[("Default", "variantID0000001", false), ("Tan", "variantID0000002", false)]), &ist(), Optionen::default());
        assert_eq!((e.anzahl(Art::Fehlt), e.anzahl(Art::Falsch), e.anzahl(Art::VonHand)), (1, 1, 0));
        assert_eq!(e.attribute.len(), 1);
        let z: Vec<String> = e.ergaenzungen[0].iter().map(text).collect();
        assert_eq!(z[1..], ["productid000001", "30", "Calva Helmet", "variantID0000001,__export__.wert_21,variantID0000002"]);
        assert!(e.korrekturen.is_empty() && e.produkte.is_empty());
    }
    #[test]
    fn schreibauftrag_nimmt_voraussetzungen_mit() {
        // neues Produkt mit neuer Variante eines vorhandenen Attributs, daneben ein vorhandenes mit derselben Luecke
        let p = [produkt("Calva Helmet", "productid000001", "Calva Helmet", &["variantID0000001", "variantID0000002"], false), produkt("Nova Helmet", "productid000009", "Calva Helmet", &["variantID0000002"], false)];
        let e = vergleiche(soll(p.into(), &[("Default", "variantID0000001", false), ("Tan", "variantID0000002", false), ("Red", "variantID0000003", false)]), &ist(), Optionen::default());
        let nova = e.abweichungen.iter().position(|a| a.name == "Nova Helmet").unwrap();
        let schritte = e.auftrag(&[nova].into());
        assert_eq!(schritte.iter().map(|s| (s.modell, s.saetze.len())).collect::<Vec<_>>(), [("product.attribute.value", 1), ("product.template", 1)]);
        let wert = |i: usize, f: &str| schritte[i].saetze[0].werte.iter().find(|w| w.0 == f).map(|w| w.1.clone());
        assert_eq!((wert(0, "id"), wert(0, "attribute_id/.id")), (Some("variantID0000002".into()), Some("10".into())));
        assert_eq!((wert(1, "categ_id/.id"), wert(1, "attribute_line_ids/attribute_id/.id")), (Some("5".into()), Some("10".into())));
        // leere Felder wuerden in Odoo etwas loeschen
        let alle: std::collections::BTreeSet<usize> = (0..e.abweichungen.len()).collect();
        assert!(e.auftrag(&alle).iter().flat_map(|s| &s.saetze).flat_map(|s| &s.werte).all(|w| !w.1.is_empty()));
        // vorhandene Produkte behalten, was nur in Odoo steht
        let linien = e.auftrag(&alle).pop().unwrap();
        assert!(linien.saetze[0].werte.contains(&("attribute_line_ids/value_ids/id", "variantID0000001,__export__.wert_21,variantID0000002".into())));
        assert_eq!(e.schreibbare().iter().zip(&e.abweichungen).filter(|(s, a)| **s && matches!(a.art, Art::VonHand | Art::NurOdoo)).count(), 0);
    }
    #[test]
    fn archivierte_werden_uebergangen() {
        let p = || vec![produkt("Calva anders", "productid000001", "Calva Helmet", &["variantID0000001", "variantID0000002"], false)];
        let werte = [("Default", "variantID0000001", false), ("Tan", "variantID0000002", false)];
        let archiviere = |tab: &mut Tabelle, id: i64| {
            tab.saetze.get_mut(&id).unwrap().insert("active".into(), json!(false));
        };
        let fertig = |i: &Ist| vergleiche(soll(p(), &werte), i, Optionen::default());
        assert_eq!(fertig(&ist()).anzahl(Art::Falsch), 2);
        // Produkt archiviert: Name und Varianten egal. Die fehlende Variante im Attribut bleibt
        let mut i = ist();
        archiviere(&mut i.produkte, 1);
        let e = fertig(&i);
        assert_eq!((e.abweichungen.iter().filter(|a| a.name.starts_with("Calva anders")).count(), e.anzahl(Art::Fehlt), e.archiviert), (0, 1, 1), "{:?}", e.abweichungen);
        // Attribut archiviert: weder Attribut noch Varianten, der Produktname schon
        let mut i = ist();
        archiviere(&mut i.attribute, 10);
        let e = fertig(&i);
        assert_eq!(e.abweichungen.iter().filter(|a| a.art != Art::NurOdoo).map(|a| (a.bereich, a.feld)).collect::<Vec<_>>(), [(PRODUCTS, "Name")]);
        // Variante archiviert: wird weder angemahnt noch an der Attributzeile gestrichen
        let mut i = ist();
        archiviere(&mut i.werte, 20);
        archiviere(&mut i.werte, 21);
        let e = fertig(&i);
        assert!(e.abweichungen.iter().all(|a| !a.name.contains("Default") && !a.odoo.contains("Handarbeit") || a.feld == "Product Attributes / Values"), "{:?}", e.abweichungen);
        assert!(text(&e.ergaenzungen[0][4]).starts_with("variantID0000001,__export__.wert_21"));
        // daneben gibt es ein sichtbares Produkt mit demselben Namen
        let mut i = ist();
        archiviere(&mut i.produkte, 1);
        i.produkte.saetze.insert(3, json!({ "id": 3, "name": "Calva anders", "active": true, "categ_id": [5, ""] }).as_object().unwrap().clone());
        let e = fertig(&i);
        assert_eq!(e.abweichungen.iter().filter(|a| a.name == "Calva anders").map(|a| (a.art, a.feld)).collect::<Vec<_>>(), [(Art::VonHand, "External ID")]);
    }
    #[test]
    fn archivierte_zaehlen_nicht_mit() {
        let p = || vec![produkt("Calva Helmet", "productid000001", "Calva Helmet", &["variantID0000001"], false)];
        let werte = [("Default", "variantID0000001", false)];
        let mit = |id: i64, ext: &str, aktiv: bool, ist: &mut Ist| {
            let s = json!({ "id": id, "name": "Calva Helmet", "create_variant": "x", "active": aktiv });
            ist.attribute.saetze.insert(id, s.as_object().unwrap().clone());
            if !ext.is_empty() {
                ist.attribute.ext.insert(id, vec![ext.into()]);
                ist.attribute.nach_ext.insert(ext.into(), id);
            }
        };
        // archivierter Namensvetter: kein Thema
        let mut i = ist();
        mit(11, "", false, &mut i);
        assert_eq!(vergleiche(soll(p(), &werte), &i, Optionen::default()).anzahl(Art::VonHand), 0);
        // zweimal sichtbar: melden
        mit(11, "", true, &mut i);
        let e = vergleiche(soll(p(), &werte), &i, Optionen::default());
        assert_eq!(e.anzahl(Art::VonHand), 1);
        assert!(e.abweichungen.iter().any(|a| a.odoo.contains("10, 11")));
        // unsere ID haengt am archivierten, sichtbar ist ein anderes
        let mut i = ist();
        i.attribute = Tabelle::default();
        mit(10, "", true, &mut i);
        mit(11, "attributeID0000001", false, &mut i);
        let e = vergleiche(soll(p(), &werte), &i, Optionen::default());
        assert_eq!((e.anzahl(Art::VonHand), e.anzahl(Art::Fehlt), e.anzahl(Art::Falsch)), (1, 0, 0), "{:?}", e.abweichungen);
        assert!(e.abweichungen[0].odoo.is_empty());
        assert!(e.attribute.is_empty());
    }
    #[test]
    fn falscher_name_wird_ohne_attributspalten_korrigiert() {
        let p = produkt("Calva Racing Helmet", "productid000001", "Calva Helmet", &["variantID0000001"], false);
        let e = vergleiche(soll(vec![p], &[("Default", "variantID0000001", false)]), &ist(), Optionen::default());
        assert_eq!((e.korrekturen.len(), e.ergaenzungen.len()), (1, 0));
        assert_eq!(e.korrekturen[0].len(), 3);
    }
    #[test]
    fn neue_eintraege_ueberschreiben_nichts_in_odoo() {
        // vorlaeufige IDs, die in Odoo schon etwas anderem gehoeren oder dort anders lauten
        let p = [produkt("Calva Helmet", "productid000001", "Calva Helmet", &["variantID0000001", "variantID0000007"], false), produkt("Nova Helmet", "productid000002", "", &[], true)];
        let e = vergleiche(soll(p.into(), &[("Default", "variantID0000001", false), ("Handarbeit", "variantID0000007", true)]), &ist(), Optionen::default());
        assert_eq!((e.anzahl(Art::Falsch), e.anzahl(Art::VonHand)), (0, 0), "{:?}", e.abweichungen);
        assert_eq!(e.produkte.iter().map(|z| text(&z[1])).collect::<Vec<_>>(), ["productid000003"]);
        assert_eq!(e.nummern.werte.values().collect::<Vec<_>>(), ["__export__.wert_21"]);
        assert_eq!(e.nummern.produkte.values().collect::<Vec<_>>(), ["productid000003"]);
    }
}
