//! Ausgewaehlte Abweichungen direkt in Odoo schreiben, ueber dieselbe Funktion wie Odoos Import ("load").
//! Es wird nur angelegt und korrigiert, nie geloescht.
use crate::liste::*;
use crate::odoo::Odoo;
use crate::odoo_abgleich::{feld, tagliste, vergleiche, Abweichung, Art, Ist, OdooErgebnis, Optionen, Soll, ECOMMERCE, TAGS};
use crate::ids::werte_ids;
use anyhow::Result;
use std::collections::{BTreeSet, HashMap};
use std::sync::atomic::{AtomicBool, Ordering};

/// Ein Datensatz: Name fuer Meldungen und (Feld, Wert). Leere Werte kommen nie vor, Odoo wuerde sie als "loeschen" verstehen.
#[derive(Clone, Debug, PartialEq)]
pub struct Satz {
    pub name: String,
    pub werte: Vec<(&'static str, String)>,
}
#[derive(Clone, Debug)]
pub struct Schritt {
    pub titel: &'static str,
    pub modell: &'static str,
    /// so viele Datensaetze auf einmal
    buendel: usize,
    pub saetze: Vec<Satz>,
}
#[derive(Default, Debug)]
pub struct Bericht {
    pub geschrieben: usize,
    /// (Name, Meldung)
    pub fehler: Vec<(String, String)>,
    /// Hat sich in Odoo seit dem Vergleich geaendert oder ist schon erledigt
    pub uebersprungen: usize,
    pub abbruch: Option<String>,
}

const NEUES_ATTRIBUT: &str = "";
fn ja_nein(t: &str) -> String {
    if ["WAHR", "TRUE", "1", "1.0", "JA"].contains(&t.to_uppercase().as_str()) { "1" } else { "0" }.into()
}
/// Technische Felder zu den Spalten A bis N im Blatt Products
const PRODUKTFELDER: [&str; 14] = [
    "name", "id", "categ_id", "list_price", "taxes_id", "supplier_taxes_id", "public_categ_ids", "description_ecommerce", "description_sale",
    "is_published", "is_storable", "product_tag_ids", "attribute_line_ids/attribute_id", "attribute_line_ids/value_ids/id",
];

/// Wo steht was: schneller Zugriff auf die Zeilen, die auch in die Excel kaemen
struct Verzeichnis<'a> {
    e: &'a OdooErgebnis,
    produkte: HashMap<String, &'a Zeile>,
    korrekturen: HashMap<String, &'a Zeile>,
    ergaenzungen: HashMap<String, &'a Zeile>,
    kategorien: HashMap<String, &'a Zeile>,
    ecommerce: HashMap<String, &'a Zeile>,
    /// Varianten-ID -> (Attribut, Name, Aufpreis)
    werte: HashMap<String, (String, String, String)>,
    attribute: HashMap<String, &'a Zeile>,
    /// Pfad, Tag, Attribut oder Varianten-ID -> Abweichung, die es anlegt
    legt_an: HashMap<(&'static str, String), usize>,
}
fn pfad(z: &Zeile) -> String {
    let (o, n) = (feld(z, 1), feld(z, 2));
    if o.is_empty() { n } else { format!("{o} / {n}") }
}
impl<'a> Verzeichnis<'a> {
    fn neu(e: &'a OdooErgebnis) -> Self {
        let nach = |z: &'a [Zeile], s: usize| -> HashMap<String, &'a Zeile> { z.iter().map(|z| (feld(z, s), z)).collect() };
        let (mut werte, mut attribute, mut attribut) = (HashMap::new(), HashMap::new(), String::new());
        for z in &e.attribute {
            if !feld(z, 0).is_empty() {
                attribut = feld(z, 0);
                attribute.insert(feld(z, 1), z);
            }
            if !feld(z, 7).is_empty() {
                werte.insert(feld(z, 7), (attribut.clone(), feld(z, 6), feld(z, 8)));
            }
        }
        let mut legt_an = HashMap::new();
        for (i, a) in e.abweichungen.iter().enumerate().filter(|(_, a)| matches!(a.art, Art::Fehlt | Art::Falsch)) {
            match (a.bereich, a.feld) {
                (KATEGORIEN | TAGS, _) => {
                    legt_an.insert((a.bereich, a.name.clone()), i);
                }
                (ECOMMERCE, _) => {
                    legt_an.insert((ECOMMERCE, a.id.clone()), i);
                }
                (ATTRIBUTE, NEUES_ATTRIBUT) => {
                    legt_an.insert((ATTRIBUTE, a.name.clone()), i);
                    for (id, _) in werte.iter().filter(|(_, w)| w.0 == a.name) {
                        legt_an.insert(("Wert", id.clone()), i);
                    }
                }
                (ATTRIBUTE, "Values / Value") if a.art == Art::Fehlt => {
                    legt_an.insert(("Wert", a.id.clone()), i);
                }
                _ => {}
            }
        }
        Self {
            e, produkte: nach(&e.produkte, 1), korrekturen: nach(&e.korrekturen, 1), ergaenzungen: nach(&e.ergaenzungen, 1),
            kategorien: e.kategorien.iter().map(|z| (pfad(z), z)).collect(), ecommerce: nach(&e.ecommerce, 0), werte, attribute, legt_an,
        }
    }
    fn schreibbar(&self, a: &Abweichung) -> bool {
        if !matches!(a.art, Art::Fehlt | Art::Falsch) {
            return false;
        }
        match (a.bereich, a.feld) {
            (KATEGORIEN, _) => self.kategorien.contains_key(&a.name) && !a.id.is_empty(),
            (ECOMMERCE, _) => self.ecommerce.contains_key(&a.id) && !a.id.is_empty(),
            (TAGS, _) => true,
            (ATTRIBUTE, "Values / Value") => self.werte.contains_key(&a.id),
            (ATTRIBUTE, _) => self.attribute.contains_key(&a.id),
            (PRODUCTS, "") => self.produkte.contains_key(&a.id),
            (PRODUCTS, f) if f.starts_with("Product Attributes") => self.ergaenzungen.contains_key(&a.id),
            (PRODUCTS, _) => self.korrekturen.contains_key(&a.id),
            _ => false,
        }
    }
    /// Was in Odoo vorher da sein muss
    fn braucht(&self, a: &Abweichung) -> Vec<usize> {
        let mut aus = vec![];
        let mut brauche = |art: &'static str, name: String| aus.extend(self.legt_an.get(&(art, name)).copied());
        let mut attribut = |name: String, werte: String| {
            brauche(ATTRIBUTE, name);
            for w in werte_ids(&werte) {
                brauche("Wert", w);
            }
        };
        match (a.bereich, a.feld) {
            (KATEGORIEN, _) => {
                if let Some(z) = self.kategorien.get(&a.name) {
                    brauche(KATEGORIEN, feld(z, 1));
                }
            }
            (ECOMMERCE, _) => {
                if let Some(z) = self.ecommerce.get(&a.id) {
                    brauche(ECOMMERCE, feld(z, 1));
                }
            }
            (PRODUCTS, "") => {
                if let Some(z) = self.produkte.get(&a.id) {
                    attribut(feld(z, 12), feld(z, 13));
                    brauche(KATEGORIEN, feld(z, 2));
                    tagliste(&feld(z, 11)).into_iter().for_each(|t| brauche(TAGS, t));
                }
            }
            (PRODUCTS, "Product Category") => brauche(KATEGORIEN, a.liste.clone()),
            (PRODUCTS, "Tags") => tagliste(&a.liste).into_iter().for_each(|t| brauche(TAGS, t)),
            (PRODUCTS, f) if f.starts_with("Product Attributes") => {
                if let Some(z) = self.ergaenzungen.get(&a.id) {
                    attribut(feld(z, 3), feld(z, 4));
                }
            }
            _ => {}
        }
        aus
    }
    /// Bekannt ist der Datensatz ueber seine Nummer, gerade erst angelegt ueber die External ID.
    /// Sonst bleibt der Name: findet Odoo ihn nicht, gibt es eine Fehlermeldung statt einer stillen Luecke.
    fn kategorie(&self, feld_id: &'static str, feld_ext: &'static str, name: &str) -> Option<(&'static str, String)> {
        if name.is_empty() {
            return None;
        }
        match self.e.kategorie_satz.get(name) {
            Some(i) => Some((feld_id, i.to_string())),
            None => Some(self.kategorien.get(name).map_or_else(|| (feld_id.trim_end_matches("/.id"), name.to_owned()), |z| (feld_ext, feld(z, 0)))),
        }
    }
    fn attribut(&self, feld_id: &'static str, feld_ext: &'static str, name: &str) -> Option<(&'static str, String)> {
        match self.e.attribut_satz.get(name) {
            Some(i) => Some((feld_id, i.to_string())),
            None => Some(self.attribute.values().find(|z| feld(z, 0) == name).map_or_else(|| (feld_id.trim_end_matches("/.id"), name.to_owned()), |z| (feld_ext, feld(z, 1)))),
        }
    }
}
fn satz(name: &str, werte: Vec<(&'static str, String)>) -> Satz {
    Satz { name: name.into(), werte: werte.into_iter().filter(|(_, w)| !w.is_empty()).collect() }
}

impl OdooErgebnis {
    /// Welche Abweichungen das Programm selbst in Odoo beheben kann
    pub fn schreibbare(&self) -> Vec<bool> {
        let v = Verzeichnis::neu(self);
        self.abweichungen.iter().map(|a| v.schreibbar(a)).collect()
    }
    /// Auswahl samt allem, was dafuer noetig ist: ein Produkt braucht seine Kategorie, Tags, Attribut und Varianten
    pub fn mit_voraussetzungen(&self, auswahl: &BTreeSet<usize>) -> BTreeSet<usize> {
        let v = Verzeichnis::neu(self);
        let mut alle = BTreeSet::new();
        let mut offen: Vec<usize> = auswahl.iter().copied().collect();
        while let Some(i) = offen.pop() {
            if self.abweichungen.get(i).is_some_and(|a| v.schreibbar(a)) && alle.insert(i) {
                offen.extend(v.braucht(&self.abweichungen[i]));
            }
        }
        alle
    }
    /// Schreibauftrag in der noetigen Reihenfolge
    pub fn auftrag(&self, auswahl: &BTreeSet<usize>) -> Vec<Schritt> {
        let v = Verzeichnis::neu(self);
        let gewaehlt: Vec<&Abweichung> = self.mit_voraussetzungen(auswahl).into_iter().map(|i| &self.abweichungen[i]).collect();
        let (mut kat, mut ecom, mut tags, mut attr, mut werte, mut neu, mut linien) = (vec![], vec![], vec![], vec![], vec![], vec![], vec![]);
        let mut korrektur: indexmap::IndexMap<&str, Satz> = indexmap::IndexMap::new();
        let wert = |id: &str| {
            let (attribut, name, preis) = v.werte.get(id)?;
            let mut w = vec![("id", id.to_owned()), ("name", name.clone()), ("default_extra_price", preis.clone())];
            w.extend(v.attribut("attribute_id/.id", "attribute_id/id", attribut));
            Some(satz(&format!("{attribut}: {name}"), w))
        };
        for a in gewaehlt {
            match (a.bereich, a.feld) {
                (KATEGORIEN, _) => {
                    let z = v.kategorien[&a.name];
                    let mut w = vec![("id", feld(z, 0)), ("name", feld(z, 2))];
                    w.extend(v.kategorie("parent_id/.id", "parent_id/id", &feld(z, 1)));
                    kat.push(satz(&a.name, w));
                }
                (ECOMMERCE, _) => {
                    let z = v.ecommerce[&a.id];
                    ecom.push(satz(&a.name, vec![("id", feld(z, 0)), ("parent_id/id", feld(z, 1)), ("name", feld(z, 2)), ("sequence", feld(z, 3).trim_end_matches(".0").into())]));
                }
                (TAGS, _) => {
                    let z = self.tags.iter().find(|z| feld(z, 1) == a.name);
                    let f = |i| z.map(|z| feld(z, i)).unwrap_or_default();
                    let sichtbar = if f(2).is_empty() { String::new() } else { ja_nein(&f(2)) };
                    tags.push(satz(&a.name, vec![("id", f(0)), ("name", a.name.clone()), ("visible_to_customers", sichtbar), ("color", f(3))]));
                }
                (ATTRIBUTE, "Values / Value") if a.art == Art::Falsch => {
                    // nur umbenennen
                    let (attribut, name, _) = &v.werte[&a.id];
                    werte.push(satz(&format!("{attribut}: {name}"), vec![("id", a.id.clone()), ("name", name.clone())]));
                }
                (ATTRIBUTE, "Values / Value") => werte.extend(wert(&a.id)),
                (ATTRIBUTE, NEUES_ATTRIBUT) => {
                    let z = v.attribute[&a.id];
                    let e = |i| feld(z, i);
                    attr.push(satz(&a.name, vec![("id", a.id.clone()), ("name", a.name.clone()), ("create_variant", e(2)), ("preview_variants", e(3)), ("display_type", e(4)), ("visibility", e(5))]));
                    let start = self.attribute.iter().position(|x| std::ptr::eq(x, z)).unwrap_or(0);
                    let block = self.attribute[start..].iter().enumerate().take_while(|(i, z)| *i == 0 || feld(z, 0).is_empty());
                    werte.extend(block.filter_map(|(_, z)| wert(&feld(z, 7))));
                }
                (ATTRIBUTE, _) => attr.push(satz(&a.name, vec![("id", a.id.clone()), ("name", a.name.clone())])),
                (PRODUCTS, "") => {
                    let z = v.produkte[&a.id];
                    let mut w = vec![];
                    for (i, f) in PRODUKTFELDER.iter().enumerate() {
                        let t = feld(z, i);
                        match i {
                            2 => w.extend(v.kategorie("categ_id/.id", "categ_id/id", &t)),
                            9 | 10 if !t.is_empty() => w.push((*f, ja_nein(&t))),
                            12 if !t.is_empty() => w.extend(v.attribut("attribute_line_ids/attribute_id/.id", "attribute_line_ids/attribute_id/id", &t)),
                            _ => w.push((*f, t)),
                        }
                    }
                    neu.push(satz(&a.name, w));
                }
                (PRODUCTS, f) if f.starts_with("Product Attributes") => {
                    let z = v.ergaenzungen[&a.id];
                    let mut w = vec![("id", a.id.clone()), ("attribute_line_ids/.id", feld(z, 2)), ("attribute_line_ids/value_ids/id", feld(z, 4))];
                    w.extend(v.attribut("attribute_line_ids/attribute_id/.id", "attribute_line_ids/attribute_id/id", &feld(z, 3)));
                    linien.push(satz(&a.name, w));
                }
                (PRODUCTS, f) => {
                    let z = v.korrekturen[&a.id];
                    // Spalten der Korrektur: Name, ID, Kategorie, dann Tags und Einstellungen, soweit vorhanden
                    let spalte = |titel: usize| self.korrektur_kopf.iter().position(|k| *k == self.koepfe[PRODUCTS][titel]).map(|i| feld(z, i)).unwrap_or_default();
                    let w = match f {
                        "Name" => Some(("name", feld(z, 0))),
                        "Product Category" => v.kategorie("categ_id/.id", "categ_id/id", &feld(z, 2)),
                        "Tags" => Some(("product_tag_ids", spalte(11))),
                        "Sales Price" => Some(("list_price", spalte(3))),
                        "is published" => Some(("is_published", ja_nein(&spalte(9)))),
                        "track inventory" => Some(("is_storable", ja_nein(&spalte(10)))),
                        _ => None,
                    };
                    korrektur.entry(&a.id).or_insert_with(|| satz(&a.name, vec![("id", a.id.clone())])).werte.extend(w.filter(|w| !w.1.is_empty()));
                }
                _ => {}
            }
        }
        // Eltern vor Kindern
        kat.sort_by_key(|s: &Satz| s.name.matches(" / ").count());
        ecom.sort_by_key(|s: &Satz| s.name.matches(" / ").count());
        let schritt = |titel, modell, buendel, saetze| Schritt { titel, modell, buendel, saetze };
        let mut alle = vec![
            schritt("Kategorien", "product.category", 1, kat),
            schritt("eCommerce-Kategorien", "product.public.category", 1, ecom),
            schritt("Tags", "product.tag", 50, tags),
            schritt("Attribute", "product.attribute", 50, attr),
            schritt("Varianten", "product.attribute.value", 200, werte),
            schritt("Produkte", "product.template", 10, neu),
            schritt("Korrekturen an Produkten", "product.template", 50, korrektur.into_values().collect()),
            schritt("Varianten an Produkten", "product.template", 5, linien),
        ];
        alle.retain(|s| !s.saetze.is_empty());
        alle
    }
}

/// Zusammen schreiben, was dieselben Felder hat
fn buendel(s: &Schritt) -> Vec<Vec<&Satz>> {
    let mut gruppen: indexmap::IndexMap<Vec<&str>, Vec<&Satz>> = indexmap::IndexMap::new();
    for x in &s.saetze {
        gruppen.entry(x.werte.iter().map(|w| w.0).collect()).or_default().push(x);
    }
    gruppen.into_values().flat_map(|g| g.chunks(s.buendel).map(<[_]>::to_vec).collect::<Vec<_>>()).collect()
}
fn fuehre_aus(o: &Odoo, schritte: &[Schritt], stopp: &AtomicBool, melde: &dyn Fn(String)) -> Bericht {
    let mut b = Bericht::default();
    // Felder, die es in diesem Odoo nicht gibt (z. B. ohne eCommerce), weglassen
    let mut bekannt: HashMap<(&str, &str), bool> = HashMap::new();
    for s in schritte {
        let namen: BTreeSet<&str> = s.saetze.iter().flat_map(|x| x.werte.iter().map(|w| w.0.split('/').next().unwrap_or(""))).filter(|f| *f != "id").collect();
        match o.felder(s.modell, &namen.iter().copied().collect::<Vec<_>>()) {
            Ok(da) => bekannt.extend(namen.iter().map(|f| ((s.modell, *f), da.iter().any(|d| d == f)))),
            Err(e) => {
                b.abbruch = Some(format!("{e:#}"));
                return b;
            }
        }
    }
    let mut gleiche = 0;
    for s in schritte {
        let mut fertig = 0;
        for teil in buendel(s) {
            if stopp.load(Ordering::Relaxed) {
                b.abbruch = Some("Von dir angehalten".into());
                return b;
            }
            melde(format!("Schreibe in Odoo: {} {} von {} …", s.titel, fertig, s.saetze.len()));
            fertig += teil.len();
            let spalten: Vec<usize> = (0..teil[0].werte.len()).filter(|i| bekannt.get(&(s.modell, teil[0].werte[*i].0.split('/').next().unwrap_or(""))).copied().unwrap_or(true)).collect();
            let felder: Vec<&str> = spalten.iter().map(|i| teil[0].werte[*i].0).collect();
            let sende = |t: &[&Satz]| o.importiere(s.modell, &felder, &t.iter().map(|x| spalten.iter().map(|i| x.werte[*i].1.as_str()).collect()).collect::<Vec<Vec<&str>>>());
            // Ein Fehler verwirft das ganze Buendel: dann einzeln, damit nur der Schuldige liegen bleibt
            let mut offen: Vec<Vec<&Satz>> = vec![teil];
            while let Some(t) = offen.pop() {
                match sende(&t) {
                    Ok(None) => {
                        b.geschrieben += t.len();
                        gleiche = 0;
                    }
                    Ok(Some(_)) if t.len() > 1 => offen.extend(t.into_iter().rev().map(|x| vec![x])),
                    Ok(Some(f)) => {
                        gleiche = if b.fehler.last().is_some_and(|l| l.1 == f) { gleiche + 1 } else { 1 };
                        b.fehler.push((t[0].name.clone(), f));
                        if gleiche >= 10 {
                            b.abbruch = Some("Zehnmal hintereinander derselbe Fehler, deshalb angehalten".into());
                            return b;
                        }
                    }
                    Err(e) => {
                        b.abbruch = Some(format!("{e:#}"));
                        return b;
                    }
                }
            }
        }
    }
    b
}

/// Liest Odoo frisch, schreibt von der Auswahl nur, was noch genauso abweicht, und vergleicht danach neu.
pub fn schreibe(o: &Odoo, soll: &Soll, opt: Optionen, auswahl: &[Abweichung], stopp: &AtomicBool, melde: &dyn Fn(String)) -> Result<(Bericht, OdooErgebnis)> {
    let frisch = vergleiche(soll.clone(), &Ist::lies(o, melde)?, opt);
    let index: BTreeSet<usize> = frisch.abweichungen.iter().enumerate().filter(|(_, a)| auswahl.contains(a)).map(|(i, _)| i).collect();
    let mut b = fuehre_aus(o, &frisch.auftrag(&index), stopp, melde);
    b.uebersprungen = auswahl.len().saturating_sub(index.len());
    melde("Prüfe das Ergebnis …".into());
    match Ist::lies(o, melde) {
        Ok(ist) => Ok((b, vergleiche(soll.clone(), &ist, opt))),
        Err(e) => Err(e.context(format!("{} Datensätze wurden geschrieben, danach war Odoo nicht mehr lesbar", b.geschrieben))),
    }
}
