//! Aus den Entscheidungen wird ein Schreibplan fuers Google Sheet: geaenderte Zellen, eingefuegte und angehaengte Zeilen.
use crate::ausgabe::Ergebnis;
use crate::entscheidung::{sauber, Arbeitsstand, Art};
use crate::ids::{self, Korrektur, Problem, Zelle};
use crate::liste::*;
use crate::nummern::Nummern;
use anyhow::{bail, Result};
use calamine::Data;
use std::collections::{BTreeMap, HashSet};

/// Neue Zeilen, die in einen vorhandenen Block gehoeren
#[derive(Clone, Debug)]
pub struct Einschub {
    pub blatt: &'static str,
    /// Zeile (ab 1), hinter die eingefuegt wird
    pub nach: u32,
    /// Spalte und Inhalt dieser Zeile zur Kontrolle, dass das Sheet noch so aussieht
    pub spalte: u32,
    pub alt: String,
    pub zeilen: Vec<Zeile>,
    pub grund: String,
}
#[derive(Clone, Debug)]
pub struct Anhang {
    pub blatt: &'static str,
    pub zeilen: Vec<Zeile>,
}
#[derive(Clone, Default)]
pub struct Schreibplan {
    pub zellen: Vec<Zelle>,
    pub einschuebe: Vec<Einschub>,
    pub anhaenge: Vec<Anhang>,
    pub neue_ids: Vec<String>,
    /// zum Merken nach dem Schreiben
    pub nummern: Nummern,
}
/// Was geschrieben werden soll
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Arten {
    pub produkte: bool,
    pub varianten: bool,
    pub namen: bool,
    pub ignore: bool,
}
impl Default for Arten {
    fn default() -> Self {
        Self { produkte: true, varianten: true, namen: true, ignore: true }
    }
}
impl Arten {
    fn gilt(&self, a: Art) -> bool {
        match a {
            Art::Produkt => self.produkte,
            Art::Variante => self.varianten,
            Art::Umbenennen => self.namen,
            Art::Ignore => self.ignore,
            Art::Offen => false,
        }
    }
}

impl Schreibplan {
    /// probleme: nur angeben, wenn die IDs automatisch angepasst werden sollen
    pub fn baue(stand: &Arbeitsstand, nur: impl Fn(usize) -> bool, arten: Arten, probleme: Option<&[Problem]>) -> Result<Self> {
        let liste = &stand.liste;
        // Die IDs kommen aus dem Gesamtergebnis, damit sie zur gespeicherten Excel passen
        let mut nummern = stand.nummern.clone();
        nummern.ergaenze(&Ergebnis::baue(stand).nummern);
        let e = Ergebnis::baue_mit(stand, &nummern, |i| nur(i) && arten.gilt(stand.eintraege[i].entscheidung.art()));
        let korrektur = probleme.map_or_else(Korrektur::default, |p| ids::korrigiere(liste, p, &[&nummern]));
        let zeile_von = ids::produktzeilen(liste);
        let mut zellen: BTreeMap<(&'static str, u32, u32), Zelle> = BTreeMap::new();
        let mut setze = |z: Zelle| {
            if z.alt != z.neu {
                zellen.insert((z.blatt, z.zeile, z.spalte), z);
            }
        };
        let mut neue_ids = korrektur.neue_ids.clone();
        for z in korrektur.zellen {
            setze(z);
        }
        // ---- Varianten vorhandener Produkte und Korrekturen in Spalte M und N
        let mut werte = korrektur.werte;
        let mut dazu: HashSet<usize> = HashSet::new();
        for z in &e.ergaenzungen {
            let id = text(&z[1]);
            let name = sauber(&text(&z[0]));
            let Some(i) = liste.produkte.iter().position(|p| {
                let alt = sauber(&p.name);
                p.id == id && (alt == name || e.umbenannt.iter().any(|u| u[1] == id && u[2] == alt && u[3] == name))
            }) else {
                bail!("Das Produkt {} ist in der Liste nicht zu finden", text(&z[0]));
            };
            let p = &liste.produkte[i];
            let alt = ids::werte_ids(&text(&p.zeile[13]));
            let w = werte.entry(i).or_insert_with(|| alt.clone());
            w.extend(ids::werte_ids(&text(&z[13])).into_iter().filter(|x| !alt.contains(x)));
            dazu.insert(i);
            if p.attribut != text(&z[12]) {
                setze(Zelle { blatt: PRODUCTS, zeile: zeile_von[i], spalte: 13, alt: text(&p.zeile[12]), neu: text(&z[12]), grund: format!("{}: bekommt Varianten", sauber(&p.name)) });
            }
        }
        for (i, w) in werte {
            let p = &liste.produkte[i];
            let grund = if dazu.contains(&i) { "neue Varianten" } else { "Varianten-IDs angepasst" };
            setze(Zelle { blatt: PRODUCTS, zeile: zeile_von[i], spalte: 14, alt: text(&p.zeile[13]), neu: w.join(","), grund: format!("{}: {grund}", sauber(&p.name)) });
        }
        // ---- Namen
        for [blatt, id, alt, neu, spiel] in &e.umbenannt {
            let (blatt, name, id_spalte) = if blatt == PRODUCTS { (PRODUCTS, 0, 1) } else { (ATTRIBUTE, 6, 7) };
            let treffer = (1..=ids::letzte_zeile(liste, blatt)).find(|z| ids::roh(liste, blatt, *z, id_spalte).trim() == id.trim() && sauber(&ids::roh(liste, blatt, *z, name)) == sauber(alt));
            let Some(z) = treffer else { bail!("„{alt}“ ist in der Liste nicht zu finden") };
            setze(Zelle { blatt, zeile: z + 1, spalte: name + 1, alt: ids::roh(liste, blatt, z, name), neu: neu.clone(), grund: format!("Name angepasst an „{spiel}“") });
        }
        // ---- Attribute: neue ans Ende, neue Werte ans Ende ihres Blocks
        let bekannt = ids::vergeben(liste);
        let mut einschuebe: Vec<Einschub> = vec![];
        let mut neue_attribute: Vec<Zeile> = vec![];
        let mut ziel: Option<Einschub> = None;
        for z in &e.attribute {
            if !text(&z[0]).is_empty() {
                einschuebe.extend(ziel.take());
                if bekannt.contains(&text(&z[1])) {
                    ziel = Some(blockende(liste, &text(&z[0]))?);
                } else {
                    neue_ids.push(text(&z[1]));
                }
            }
            let id = text(&z[7]);
            if bekannt.contains(&id) {
                continue; // nur umbenannt, steht schon bei den Zellen
            }
            neue_ids.push(id);
            match &mut ziel {
                Some(e) => e.zeilen.push([vec![Data::Empty; 6], z[6..].to_vec()].concat()),
                None => neue_attribute.push(z.clone()),
            }
        }
        einschuebe.extend(ziel);
        einschuebe.retain(|e| !e.zeilen.is_empty());
        einschuebe.sort_by_key(|e| e.nach);
        neue_ids.extend(e.produkte.iter().map(|z| text(&z[1])));
        neue_ids.extend(e.kategorie_zeilen.iter().map(|z| text(&z[0])));
        let ignore = e.ignore.iter().map(|z| z.iter().map(|t| if t.is_empty() { Data::Empty } else { Data::String(t.clone()) }).collect()).collect();
        let anhaenge = [(KATEGORIEN, e.kategorie_zeilen.clone()), (ATTRIBUTE, neue_attribute), (PRODUCTS, e.produkte.clone()), (IGNORE, ignore)];
        let anhaenge = anhaenge.into_iter().filter(|a| !a.1.is_empty()).map(|(blatt, zeilen)| Anhang { blatt, zeilen }).collect();
        // Letzte Sicherung: keine neue ID darf schon vergeben sein oder zweimal vorkommen
        let mut gesehen = HashSet::new();
        if let Some(d) = neue_ids.iter().find(|i| bekannt.contains(*i) || !gesehen.insert(i.as_str())) {
            bail!("Die neue External ID {d} ist schon vergeben. Es wurde nichts geschrieben");
        }
        Ok(Self { zellen: zellen.into_values().collect(), einschuebe, anhaenge, nummern: e.nummern, neue_ids })
    }
    pub fn leer(&self) -> bool {
        self.zellen.is_empty() && self.einschuebe.is_empty() && self.anhaenge.is_empty()
    }
    /// (geaenderte Zellen, neue Zeilen)
    pub fn anzahl(&self) -> (usize, usize) {
        (self.zellen.len(), self.einschuebe.iter().map(|e| e.zeilen.len()).sum::<usize>() + self.anhaenge.iter().map(|a| a.zeilen.len()).sum::<usize>())
    }
    /// Vorschau: Blatt, Zeile, was passiert, bisher, neu
    pub fn vorschau(&self) -> Vec<[String; 5]> {
        let kurz = |z: &Zeile| z.iter().map(text).filter(|t| !t.is_empty()).take(4).collect::<Vec<_>>().join(", ");
        let zellen = self.zellen.iter().map(|z| [z.blatt.into(), z.zeile.to_string(), z.grund.clone(), z.alt.clone(), z.neu.clone()]);
        let ein = self.einschuebe.iter().flat_map(|e| e.zeilen.iter().map(move |z| [e.blatt.into(), format!("nach {}", e.nach), e.grund.clone(), String::new(), kurz(z)]));
        let an = self.anhaenge.iter().flat_map(|a| a.zeilen.iter().map(move |z| [a.blatt.into(), "am Ende".into(), "neue Zeile".into(), String::new(), kurz(z)]));
        zellen.chain(ein).chain(an).collect()
    }
}
/// Letzte Zeile des Attributblocks. Steht ein Name zweimal in der Liste, zaehlt wie beim Einlesen der letzte.
fn blockende(liste: &Liste, attribut: &str) -> Result<Einschub> {
    let bis = ids::letzte_zeile(liste, ATTRIBUTE);
    let Some(start) = (1..=bis).rev().find(|z| ids::roh(liste, ATTRIBUTE, *z, 0).trim() == attribut) else { bail!("Das Attribut „{attribut}“ ist in der Liste nicht zu finden") };
    let gefuellt = |z: u32| [6, 7].iter().any(|s| !ids::roh(liste, ATTRIBUTE, z, *s).is_empty());
    let ende = (start + 1..=bis).take_while(|z| ids::roh(liste, ATTRIBUTE, *z, 0).is_empty()).filter(|z| gefuellt(*z)).last().unwrap_or(start);
    Ok(Einschub { blatt: ATTRIBUTE, nach: ende + 1, spalte: 7, alt: ids::roh(liste, ATTRIBUTE, ende, 6), zeilen: vec![], grund: format!("neue Variante bei {attribut}") })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::abgleich::{tests::item, Abgleich};
    use crate::ids::Sorte;
    use calamine::{Cell, Range};
    use std::collections::HashMap;

    const HELM: &str = "Armor / Helmet";
    /// Baut die Liste ueber eine echte Excel-Datei, damit Zeilennummern und Leerzeilen stimmen
    fn liste(produkte: &[[&str; 5]], attribute: &[[&str; 4]]) -> Liste {
        let mut p = vec![Cell::new((0, 0), Data::String("Name".into()))];
        for (z, [name, id, kat, attribut, werte]) in produkte.iter().enumerate() {
            for (s, t) in [(0, name), (1, id), (2, kat), (12, attribut), (13, werte)] {
                if !t.is_empty() {
                    p.push(Cell::new((z as u32 + 1, s), Data::String(t.to_string())));
                }
            }
        }
        let mut a = vec![Cell::new((0, 0), Data::String("Attribute".into()))];
        for (z, [name, id, wert, wid]) in attribute.iter().enumerate() {
            for (s, t) in [(0, name), (1, id), (6, wert), (7, wid)] {
                if !t.is_empty() {
                    a.push(Cell::new((z as u32 + 1, s), Data::String(t.to_string())));
                }
            }
        }
        let k = vec![Cell::new((0, 0), Data::String("External ID".into()))];
        let blaetter = HashMap::from([(PRODUCTS.to_owned(), Range::from_sparse(p).unwrap()), (ATTRIBUTE.to_owned(), Range::from_sparse(a).unwrap()), (KATEGORIEN.to_owned(), Range::from_sparse(k).unwrap())]);
        Liste::aus_blaettern(blaetter).unwrap()
    }
    fn stand(l: Liste, items: &[&str]) -> Arbeitsstand {
        let i = items.iter().map(|n| item(n, "Char_Armor_Helmet")).collect();
        let a = Abgleich::rechne(&l, i, &[]);
        Arbeitsstand::neu(l, a, 0, String::new())
    }
    fn beispiel() -> Liste {
        liste(
            &[["Calva Helmet", "productid000001", HELM, "Calva Helmet", "variantID0000001,\nvariantID0000002"], ["Nova Helmet", "productid000001", HELM, "Nova Helmet", "variantID0000002"]],
            &[["Calva Helmet", "attributeID0000001", "Default", "variantID0000001"], ["", "", "Red", "variantID0000002"], ["Nova Helmet", "attributeID0000002", "Default", "variantID0000002"], ["", "", "Gold", ""]],
        )
    }
    #[test]
    fn ids_werden_geprueft_und_angepasst() {
        let l = beispiel();
        let mut p = ids::pruefe(&l);
        let zaehle = |s: Sorte| p.iter().filter(|x| x.sorte == s).count();
        assert_eq!((zaehle(Sorte::Doppelt), zaehle(Sorte::Fehlt), zaehle(Sorte::Unsauber)), (2, 1, 1));
        // die zweite "productid000001" darf ihre ID behalten, die erste bekommt eine neue
        p.iter_mut().find(|x| x.id == "productid000001" && x.sorte == Sorte::Doppelt).unwrap().behaelt = 1;
        let plan = Schreibplan::baue(&stand(l, &[]), |_| true, Arten::default(), Some(&p)).unwrap();
        let z: Vec<_> = plan.zellen.iter().map(|z| (z.blatt, z.zeile, z.spalte, z.neu.as_str())).collect();
        assert_eq!(z, [
            (ATTRIBUTE, 4, 8, "variantID0000003"),
            (ATTRIBUTE, 5, 8, "variantID0000004"),
            (PRODUCTS, 2, 2, "productid000002"),
            (PRODUCTS, 2, 14, "variantID0000001,variantID0000002"),
            (PRODUCTS, 3, 14, "variantID0000003,variantID0000004"),
        ]);
    }
    #[test]
    fn neue_varianten_kommen_in_ihren_block() {
        let l = liste(
            &[["Calva Helmet", "productid000001", HELM, "Calva Helmet", "variantID0000001"], ["Nova Helmet", "productid000002", HELM, "Nova Helmet", "variantID0000002"]],
            &[["Calva Helmet", "attributeID0000001", "Default", "variantID0000001"], ["Nova Helmet", "attributeID0000002", "Default", "variantID0000002"]],
        );
        let s = stand(l, &["Calva Helmet", "Calva Helmet Red", "Nova Helmet", "Dusk Helmet Blue"]);
        let plan = Schreibplan::baue(&s, |_| true, Arten::default(), None).unwrap();
let [z] = &plan.zellen[..] else { panic!("{:?}", plan.zellen) };
        assert_eq!((z.zeile, z.spalte, z.neu.as_str()), (2, 14, "variantID0000001,variantID0000004"));
        assert_eq!(plan.einschuebe.iter().map(|e| (e.nach, e.alt.as_str(), e.zeilen.len())).collect::<Vec<_>>(), [(2, "Default", 1)]);
        assert_eq!(plan.anhaenge.iter().map(|a| (a.blatt, a.zeilen.len())).collect::<Vec<_>>(), [(KATEGORIEN, 1), (ATTRIBUTE, 1), (PRODUCTS, 1)]);
        // nur neue Produkte
        let nur = Schreibplan::baue(&s, |_| true, Arten { varianten: false, ..Arten::default() }, None).unwrap();
        assert!(nur.zellen.is_empty() && nur.einschuebe.is_empty() && !nur.anhaenge.is_empty());
        assert!(Schreibplan::baue(&s, |_| false, Arten::default(), None).unwrap().leer());
    }
}
