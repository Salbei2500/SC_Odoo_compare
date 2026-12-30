//! Ergebnis in Odoo-Zeilen umsetzen und als Excel im Schema der Liste schreiben.
use crate::abgleich::{kategorienamen, Zaehler};
use crate::daten::Item;
use crate::entscheidung::{sauber, Arbeitsstand, Eintrag, Entscheidung, Herkunft};
use crate::liste::*;
use crate::namen::{glatt, re};
use crate::nummern::{self, Nummern};
use crate::regeln::*;
use anyhow::{Context, Result};
use calamine::Data;
use indexmap::{IndexMap, IndexSet};
use rust_xlsxwriter::{Color, Format, FormatAlign, Workbook, Worksheet};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::Path;

/// Eine Unsicher-Zeile: Name im Spiel, vermutlich vorhanden als, External ID, Kategorie, Grund
pub type PruefZeile = [String; 5];

/// Fertige Tabellen fuer die Excel-Datei, aus den Entscheidungen berechnet
pub struct Ergebnis<'a> {
    liste: &'a Liste,
    pub produkte: Vec<Zeile>,
    pub ergaenzungen: Vec<Zeile>,
    pub attribute: Vec<Zeile>,
    pub pruefen: Vec<PruefZeile>,
    /// Vorhanden, nur anders geschrieben
    pub erkannt: Vec<PruefZeile>,
    /// Name, External ID und Kategorie umbenannter Produkte, fertig zum Import
    pub korrekturen: Vec<Zeile>,
    /// Alle Namensaenderungen: Blatt, External ID, bisheriger Name, neuer Name, Name im Spiel
    pub umbenannt: Vec<[String; 5]>,
    /// Neue Zeilen fuer das Blatt "Ignore"
    pub ignore: Vec<[String; 3]>,
    /// Neue Zeilen fuer das Blatt "Kategorien"
    pub kategorie_zeilen: Vec<Zeile>,
    /// Anzahl der ueber das Blatt "Ignore" zugeordneten Items
    pub ignoriert: usize,
    pub warnungen: Vec<String>,
    /// variantID -> Wert, nur neu vergebene
    pub neue_werte: HashMap<String, String>,
    pub neue_kategorien: Vec<String>,
    pub fehlende_varianten: usize,
    pub items: usize,
    pub vorhanden: usize,
    pub rohzahl: usize,
    pub stand: String,
    /// alle neu vergebenen External IDs
    pub nummern: Nummern,
}

const AUFFAELLIG: &str = "Auffällig in deiner Liste";

/// Vergibt External IDs: dieselbe wie beim letzten Mal oder die naechste freie
struct Zaehlwerk<'a> {
    praefix: &'static str,
    breite: usize,
    hoechste: u64,
    /// in der Liste schon benutzt
    belegt: HashSet<&'a str>,
    fest: &'a BTreeMap<String, String>,
    vergeben: BTreeMap<String, String>,
}
impl<'a> Zaehlwerk<'a> {
    fn neu(praefix: &'static str, breite: usize, belegt: HashSet<&'a str>, fest: &'a BTreeMap<String, String>, nummern: &Nummern) -> Self {
        Self { praefix, breite, hoechste: max_id(belegt.iter().copied()).max(nummern.hoechste(praefix)), belegt, fest, vergeben: BTreeMap::new() }
    }
    fn id(&mut self, schluessel: String) -> String {
        let id = self.fest.get(&schluessel).filter(|i| !self.belegt.contains(i.as_str())).cloned().unwrap_or_else(|| {
            self.hoechste += 1;
            format!("{}{:0b$}", self.praefix, self.hoechste, b = self.breite)
        });
        self.vergeben.insert(schluessel, id.clone());
        id
    }
}
struct Wert {
    name: String,
    id: String,
    tag: Option<String>,
}
/// Attribut-ID -> (Name, Werte). Mehrere Produkte duerfen sich ein Attribut teilen.
#[derive(Default)]
struct Bloecke(IndexMap<String, (String, IndexMap<String, Wert>)>);
impl Bloecke {
    fn ergaenze(&mut self, ids: &mut Zaehlwerk, name: &str, attribut: &str, varianten: &[(String, Option<&Item>)]) -> Vec<String> {
        let werte = &mut self.0.entry(attribut.into()).or_insert_with(|| (name.into(), IndexMap::new())).1;
        varianten
            .iter()
            .map(|(v, x)| {
                let neu = || Wert {
                    name: v.clone(),
                    id: ids.id(nummern::wert(name, v)),
                    tag: x.filter(|x| x.subtyp == "Barrel").and_then(|x| x.groesse.as_ref()).filter(|g| *g != "0").map(|g| format!("Size {g}")),
                };
                werte.entry(glatt(v)).or_insert_with(neu).id.clone()
            })
            .collect()
    }
}

fn s(t: impl Into<String>) -> Data {
    Data::String(t.into())
}
fn opt(t: Option<String>) -> Data {
    t.map_or(Data::Empty, Data::String)
}
struct Gruppe<'a> {
    name: &'a str,
    kategorie: &'a str,
    varianten: Vec<(&'a str, &'a Item)>,
}
fn reihenfolge(v: &str) -> (bool, String) {
    (v != "Default", glatt(v))
}
fn tags(x: &Item) -> Option<String> {
    komponente(&x.typ)?;
    let mut t = vec![];
    t.extend(x.groesse.as_ref().map(|g| format!("Size {g}")));
    t.extend(re!(r"Grade: *([A-D])\b").captures(&x.beschreibung).map(|m| format!("Grade {}", &m[1])));
    t.extend(re!(r"Class: *(\w+)").captures(&x.beschreibung).map(|m| m[1].to_owned()).filter(|k| KLASSEN.contains(&k.as_str())));
    (!t.is_empty()).then(|| t.join(","))
}

impl<'a> Ergebnis<'a> {
    pub fn baue(a: &'a Arbeitsstand) -> Self {
        Self::baue_mit(a, &a.nummern, |_| true)
    }
    /// Nur bestimmte Eintraege (Index in a.eintraege)
    pub fn baue_mit(a: &'a Arbeitsstand, nummern: &Nummern, nur: impl Fn(usize) -> bool) -> Self {
        let liste = &a.liste;
        let mut gruppen: IndexMap<(String, &str), Gruppe> = IndexMap::new();
        let mut ergaenzt: IndexMap<usize, Vec<(&str, &Item)>> = IndexMap::new();
        let mut ignore = vec![];
        let mut neue_namen: IndexMap<usize, &str> = IndexMap::new();
        let mut umbenannt: Vec<[String; 5]> = vec![];
        let mut wertnamen: Vec<(usize, &str, &str)> = vec![];
        for (_, e) in a.eintraege.iter().enumerate().filter(|(i, _)| nur(*i)) {
            match &e.entscheidung {
                Entscheidung::Produkt { name, variante, kategorie } => {
                    let g = gruppen.entry((glatt(name), kategorie)).or_insert_with(|| Gruppe { name, kategorie, varianten: vec![] });
                    g.varianten.push((variante, &e.item));
                }
                Entscheidung::Variante { produkt, variante } => ergaenzt.entry(*produkt).or_default().push((variante, &e.item)),
                Entscheidung::Umbenennen { produkt, wert_id, name, variante } => {
                    let p = &liste.produkte[*produkt];
                    if sauber(&p.name) != *name && neue_namen.insert(*produkt, name).is_none() {
                        umbenannt.push([PRODUCTS.into(), p.id.clone(), sauber(&p.name), name.clone(), e.item.name.clone()]);
                    }
                    if let Some((alt, _)) = liste.varianten(p).iter().find(|w| w.1 == *wert_id && w.0 != *variante) {
                        umbenannt.push([ATTRIBUTE.into(), wert_id.clone(), alt.clone(), variante.clone(), e.item.name.clone()]);
                        wertnamen.push((*produkt, wert_id, variante));
                    }
                }
                Entscheidung::Ignore { odoo, id } => ignore.push([e.item.name.clone(), odoo.clone(), id.clone()]),
                Entscheidung::Offen => {}
            }
        }
        let mut neue: Vec<Gruppe> = gruppen.into_values().collect();
        let kategorie_ids: Vec<String> = liste.blaetter.get(KATEGORIEN).map(|r| zeilen(r, 1)).unwrap_or_default().iter().map(|z| text(&z[0])).collect();
        let mut produkt_ids = Zaehlwerk::neu("productid", 6, liste.produkte.iter().map(|p| p.id.as_str()).collect(), &nummern.produkte, nummern);
        let mut attribut_ids = Zaehlwerk::neu("attributeID", 7, liste.attribute.values().map(|a| a.id.as_str()).collect(), &nummern.attribute, nummern);
        let mut wert_ids = Zaehlwerk::neu("variantID", 7, liste.attribute.values().flat_map(|a| a.werte.iter().map(|w| w.1.as_str())).collect(), &nummern.werte, nummern);
        let mut kategorie_zaehler = Zaehlwerk::neu("katergorieid", 5, kategorie_ids.iter().map(String::as_str).collect(), &nummern.kategorien, nummern);
        let mut published: HashMap<&str, Zaehler<String>> = HashMap::new();
        for p in &liste.produkte {
            let wert = text(&p.zeile[9]);
            published.entry(&p.kategorie).or_default().plus(wert.clone());
            published.entry(p.oberkategorie()).or_default().plus(wert);
        }
        let ordnung: IndexSet<&str> = liste.produkte.iter().map(|p| p.kategorie.as_str()).collect();
        let mut belegt: HashSet<String> = liste.attribute.keys().map(|a| glatt(a)).collect();
        let mut bloecke = Bloecke::default();
        // ---- neue Produkte
        neue.sort_by_cached_key(|g| (ordnung.get_index_of(g.kategorie).unwrap_or(usize::MAX), g.kategorie, glatt(g.name)));
        let mut produkte = vec![];
        for g in &mut neue {
            let kat = g.kategorie;
            g.varianten.sort_by_cached_key(|(v, _)| reihenfolge(v));
            let rohstoff = kat.starts_with("Commodities");
            let qualitaet = liste.attribute.get("Quality").filter(|_| rohstoff);
            let name = g.name.to_owned();
            let id = produkt_ids.id(nummern::produkt(&name, kat));
            let (mut attribut, mut werte, mut tag) = (None, None, None);
            if let Some(q) = qualitaet {
                // alle Rohstoffe teilen sich das vorhandene Attribut "Quality"
                attribut = Some("Quality".to_owned());
                werte = Some(q.werte.iter().map(|w| w.1.clone()).collect::<Vec<_>>().join(","));
            } else {
                let vs: Vec<(String, Option<&Item>)> = if rohstoff {
                    QUALITAET.iter().map(|q| (q.to_string(), None)).collect()
                } else if g.varianten.len() > 1 || !matches!(g.varianten[0].0, "" | "Default") {
                    g.varianten.iter().map(|(v, x)| (if v.is_empty() { "Default" } else { v }.to_owned(), Some(*x))).collect()
                } else {
                    // Einzelstueck ohne Variante: kein Attribut, wie in der Liste
                    tag = tags(g.varianten[0].1);
                    vec![]
                };
                if !vs.is_empty() {
                    let n = if belegt.contains(&glatt(&name)) { format!("{name} ({})", kat.rsplit(" / ").next().unwrap()) } else { name.clone() };
                    belegt.insert(glatt(&n));
                    let aid = attribut_ids.id(n.clone());
                    werte = Some(bloecke.ergaenze(&mut wert_ids, &n, &aid, &vs).join(","));
                    attribut = Some(n);
                }
            }
            let veroeffentlicht = published.get(kat).or_else(|| published.get(ober(kat))).and_then(|z| z.haeufigster()).cloned().unwrap_or_else(|| "FALSCH".into());
            produkte.push(vec![
                s(name), s(id), s(kat), Data::Float(0.0), s("Orga Abgaben Einkauf"), s("Orga Abgaben Verkauf"), Data::Empty, Data::Empty, Data::Empty,
                s(veroeffentlicht), s("WAHR"), opt(tag), opt(attribut), opt(werte),
            ]);
        }
        // ---- fehlende Varianten vorhandener Produkte
        let fehlende_varianten = ergaenzt.values().map(Vec::len).sum();
        ergaenzt.sort_by(|i, _, j, _| liste.produkte[*i].id.cmp(&liste.produkte[*j].id));
        let mut ergaenzungen = vec![];
        for (i, vs) in &mut ergaenzt {
            let p = &liste.produkte[*i];
            vs.sort_by_cached_key(|(v, _)| reihenfolge(v));
            let mut neu: Vec<(String, Option<&Item>)> = vs.iter().map(|(v, x)| (v.to_string(), Some(*x))).collect();
            let (name, aid) = if liste.varianten(p).is_empty() {
                if neu[0].0 != "Default" {
                    neu.insert(0, ("Default".into(), None)); // der bisherige Artikel wird zur Variante "Default"
                }
                (sauber(&p.name), attribut_ids.id(sauber(&p.name)))
            } else {
                (p.attribut.clone(), liste.attribute[&p.attribut].id.clone())
            };
            let neue_ids = bloecke.ergaenze(&mut wert_ids, &name, &aid, &neu);
            let bisher = text(&p.zeile[13]);
            let alle: IndexSet<String> = re!(r"variantID\d+").find_iter(&bisher).map(|m| m.as_str().to_owned()).chain(neue_ids).collect();
            let mut z = p.zeile[..14].to_vec();
            if let Some(n) = neue_namen.get(i) {
                z[0] = s(*n);
            }
            z[12] = s(name);
            z[13] = s(alle.into_iter().collect::<Vec<_>>().join(","));
            ergaenzungen.push(z);
        }
        for (i, id, name) in wertnamen {
            let p = &liste.produkte[i];
            let block = bloecke.0.entry(liste.attribute[&p.attribut].id.clone()).or_insert_with(|| (p.attribut.clone(), IndexMap::new()));
            block.1.insert(glatt(name), Wert { name: name.into(), id: id.into(), tag: None });
        }
        let korrekturen = neue_namen.iter().map(|(i, n)| vec![s(*n), s(&liste.produkte[*i].id), s(&liste.produkte[*i].kategorie)]).collect();
        // ---- Attribute und Varianten
        let mut attribute = vec![];
        let mut neue_werte = HashMap::new();
        for (aid, (name, werte)) in bloecke.0 {
            for (i, w) in werte.into_values().enumerate() {
                let mut z = if i == 0 { vec![s(&name), s(&aid), s("Instantly"), s("Visible"), s("Image"), s("Visible")] } else { vec![Data::Empty; 6] };
                z.extend([s(&w.name), s(&w.id), Data::Float(0.0), opt(w.tag)]);
                attribute.push(z);
                neue_werte.insert(w.id, w.name);
            }
        }
        let bekannt = kategorienamen(liste);
        let mut neue_kategorien: Vec<String> = produkte.iter().map(|z| text(&z[2])).filter(|k| !bekannt.contains(k)).collect::<IndexSet<_>>().into_iter().collect();
        neue_kategorien.sort();
        let kategorie_zeilen = (neue_kategorien.iter())
            .map(|k| {
                let (o, u) = k.split_once(" / ").unwrap_or(("", k));
                vec![s(kategorie_zaehler.id(k.clone())), if o.is_empty() { Data::Empty } else { s(o) }, s(u)]
            })
            .collect();
        let offene = |schreibweise: bool| {
            let zeile = |e: &Eintrag| match &e.vermutlich {
                Some((n, i)) => [e.item.name.clone(), n.clone(), liste.produkte[*i].id.clone(), liste.produkte[*i].kategorie.clone(), e.grund.clone()],
                None => [e.item.name.clone(), String::new(), String::new(), e.kategorie.clone(), "Von dir offen gelassen".into()],
            };
            let passt = |e: &&Eintrag| e.entscheidung == Entscheidung::Offen && (e.herkunft == Herkunft::AndereSchreibweise) == schreibweise;
            let mut z: Vec<PruefZeile> = a.eintraege.iter().filter(passt).map(zeile).collect();
            z.sort_by_cached_key(|z| (z[3].clone(), glatt(&z[0])));
            z
        };
        let (pruefen, erkannt) = (offene(false), offene(true));
        let nummern = Nummern { produkte: produkt_ids.vergeben, attribute: attribut_ids.vergeben, werte: wert_ids.vergeben, kategorien: kategorie_zaehler.vergeben, odoo: BTreeMap::new() };
        Self {
            korrekturen, umbenannt, nummern, liste, produkte, ergaenzungen, attribute, pruefen, erkannt, ignore, kategorie_zeilen, neue_werte, neue_kategorien, fehlende_varianten,
            ignoriert: a.ignoriert, warnungen: a.warnungen.clone(), items: a.items, vorhanden: a.vorhanden, rohzahl: a.rohzahl, stand: a.stand.clone(),
        }
    }

    pub fn hinweise(&self) -> Vec<(String, Option<usize>)> {
        let z = |t: &str, n: usize| (t.to_owned(), Some(n));
        let t = |t: &str| (t.to_owned(), None);
        let stand = if self.stand.is_empty() { String::new() } else { format!(", Stand {}", self.stand) };
        let mut h = vec![
            t("Abgleich Star Citizen – fehlende Items"),
            t(""),
            z("Neue Produkte (Blatt Products)", self.produkte.len()),
            z("Vorhandene Produkte mit fehlenden Varianten (Blatt Products Ergänzung)", self.ergaenzungen.len()),
            z("Fehlende Varianten dieser vorhandenen Produkte", self.fehlende_varianten),
            z("Unsichere Treffer (Blatt Prüfen, nicht als fehlend gezählt)", self.pruefen.len()),
            z("Neue Einträge für die Ignore-Liste (Blatt Ignore)", self.ignore.len()),
            z("Verglichene Spiel-Items (nach Name, ohne interne Objekte)", self.items),
            z("Davon schon in deiner Liste", self.vorhanden),
            z("  darunter anders geschrieben (Blatt Andere Schreibweise, nichts zu tun)", self.erkannt.len()),
            z("  darunter über dein Blatt Ignore zugeordnet", self.ignoriert),
            t(""),
            t("Import-Reihenfolge in Odoo"),
            t("1. Kategorien (neue Zeilen sind gelb)"),
            t("2. Attributes & Variants"),
            t("3. Products"),
            t("4. Products Ergänzung: NICHT direkt importieren. Odoo legt dabei eine zweite Attributzeile an und erzeugt falsche Kombinationen. Nimm dafür die Datei aus dem Odoo-Abgleich, sie enthält die nötige interne ID."),
            t(""),
            t("Gelbe Zeilen im Blatt Ignore sind neu. Kopiere sie in dein Blatt Ignore, dann gelten diese Items beim nächsten Vergleich als vorhanden."),
            t("Gelbe Kategorie = gab es in deiner Liste noch nicht."),
            t("Tags enthalten Size, Grade und Klasse. „Buyable ingame“ steht nicht in den Spieldaten und fehlt deshalb."),
            t("Hatte ein vorhandenes Produkt noch keine Varianten, steht bei Products Ergänzung zusätzlich „Default“ für den bisherigen Artikel."),
            t("„Default“ steht für das Grundprodukt ohne weiteren Namen: „TrueDef-Pro Arms“ im Spiel ist „TruDef-Pro Arms“ mit „Default“ bei dir."),
            t("Items mit identischem Namen im Spiel zählen einmal."),
            (format!("Quelle: github.com/StarCitizenWiki/scunpacked-data{stand}"), None),
        ];
        if !self.umbenannt.is_empty() {
            h.extend([
                t(""),
                z("Geänderte Namen (Blatt Umbenennungen)", self.umbenannt.len()),
                t("Trag die neuen Namen auch in deine Liste ein, sonst erscheinen die Items wieder unter Prüfen."),
                t("In Odoo ändert sie der Import: Produkte über das Blatt Products Korrektur, Varianten über Attributes & Variants."),
            ]);
        }
        if !self.warnungen.is_empty() {
            h.extend([t(""), t(AUFFAELLIG)]);
            h.extend(self.warnungen.iter().map(|w| t(w)));
        }
        h
    }

    pub fn speichere(&self, ziel: &Path) -> Result<()> {
        let normal = Format::new().set_font_name("Calibri").set_font_size(12);
        let gelb = normal.clone().set_background_color(Color::RGB(0xFFF2CC));
        let kopf = Format::new().set_font_name("Arial").set_font_size(12).set_bold();
        let mut wb = Workbook::new();

        let blatt = wb.add_worksheet().set_name("Hinweise")?;
        let links = normal.clone().set_text_wrap().set_align(FormatAlign::Top);
        let (titel, fett) = (normal.clone().set_font_size(16).set_bold(), links.clone().set_bold());
        blatt.set_column_width(0, 90)?.set_column_width(1, 12)?;
        for (i, (t, n)) in self.hinweise().iter().enumerate() {
            let f = if i == 0 { &titel } else if t.starts_with("Import-Reihenfolge") || t == AUFFAELLIG { &fett } else { &links };
            if !t.is_empty() {
                blatt.write_with_format(i as u32, 0, t, f)?;
            }
            if let Some(n) = n {
                blatt.write_with_format(i as u32, 1, *n as u32, &normal)?;
            }
        }
        const BREIT: [f64; 14] = [55.6, 16.3, 40.5, 14.1, 19.1, 19.0, 40.5, 26.5, 19.3, 12.8, 17.8, 30.5, 37.3, 60.0];
        for (name, zeilen) in [(PRODUCTS, &self.produkte), ("Products Ergänzung", &self.ergaenzungen)] {
            let blatt = wb.add_worksheet().set_name(name)?;
            kopfzeile(blatt, &self.liste.kopf(PRODUCTS), &BREIT, &kopf)?;
            for (i, z) in zeilen.iter().enumerate() {
                for (j, d) in z.iter().enumerate() {
                    let neu = j == 2 && self.neue_kategorien.contains(&text(d));
                    schreibe(blatt, i as u32 + 1, j as u16, d, if neu { &gelb } else { &normal })?;
                }
            }
        }
        if !self.korrekturen.is_empty() {
            let blatt = wb.add_worksheet().set_name("Products Korrektur")?;
            kopfzeile(blatt, &self.liste.kopf(PRODUCTS)[..3], &BREIT[..3], &kopf)?;
            for (i, z) in self.korrekturen.iter().enumerate() {
                for (j, d) in z.iter().enumerate() {
                    schreibe(blatt, i as u32 + 1, j as u16, d, &normal)?;
                }
            }
        }
        let blatt = wb.add_worksheet().set_name(ATTRIBUTE)?;
        kopfzeile(blatt, &self.liste.kopf(ATTRIBUTE), &[45.0, 20.0, 22.0, 18.0, 13.0, 11.0, 40.0, 20.0, 25.0, 32.0], &kopf)?;
        for (i, z) in self.attribute.iter().enumerate() {
            for (j, d) in z.iter().enumerate() {
                schreibe(blatt, i as u32 + 1, j as u16, d, &normal)?;
            }
        }
        for name in [KATEGORIEN, WEITERE[0], WEITERE[1]] {
            let Some(r) = self.liste.blaetter.get(name) else { continue };
            let blatt = wb.add_worksheet().set_name(name)?;
            kopfzeile(blatt, &self.liste.kopf(name), &[20.0, 22.0, 42.0, 14.0, 24.0], &kopf)?;
            let mut n = 0;
            for z in zeilen(r, 1) {
                n += 1;
                for (j, d) in z.iter().enumerate() {
                    schreibe(blatt, n, j as u16, d, &normal)?;
                }
            }
            if name == KATEGORIEN {
                for (i, z) in self.kategorie_zeilen.iter().enumerate() {
                    for (j, d) in z.iter().enumerate() {
                        schreibe(blatt, n + 1 + i as u32, j as u16, d, &gelb)?;
                    }
                }
            }
        }
        let blatt = wb.add_worksheet().set_name(IGNORE)?;
        kopfzeile(blatt, &["Name im Spiel", "Name Odoo", "External ID"].map(str::to_owned), &[55.0, 60.0, 20.0], &kopf)?;
        let alt = self.liste.ignoriert.iter().map(|z| ([&z.spiel, &z.odoo, &z.id], &normal));
        let neu = self.ignore.iter().map(|[a, b, c]| ([a, b, c], &gelb));
        for (i, (z, f)) in alt.chain(neu).enumerate() {
            for (j, t) in z.iter().enumerate().filter(|(_, t)| !t.is_empty()) {
                blatt.write_with_format(i as u32 + 1, j as u16, t.as_str(), f)?;
            }
        }
        if !self.umbenannt.is_empty() {
            let blatt = wb.add_worksheet().set_name("Umbenennungen")?;
            kopfzeile(blatt, &["Blatt", "External ID", "Bisheriger Name", "Neuer Name", "Name im Spiel"].map(str::to_owned), &[24.0, 20.0, 50.0, 50.0, 55.0], &kopf)?;
            for (i, z) in self.umbenannt.iter().enumerate() {
                for (j, t) in z.iter().enumerate() {
                    blatt.write_with_format(i as u32 + 1, j as u16, t, if j == 3 { &gelb } else { &normal })?;
                }
            }
        }
        for (name, zeilen, spalte, n) in [("Prüfen", &self.pruefen, "Vermutlich vorhanden als", 5), ("Andere Schreibweise", &self.erkannt, "Bei dir vorhanden als", 4)] {
            let blatt = wb.add_worksheet().set_name(name)?;
            let k = ["Name im Spiel", spalte, "Deine External ID", "Kategorie", "Grund"].map(str::to_owned);
            kopfzeile(blatt, &k[..n], &[55.0, 60.0, 20.0, 32.0, 62.0][..n], &kopf)?;
            for (i, z) in zeilen.iter().enumerate() {
                for (j, t) in z[..n].iter().enumerate() {
                    blatt.write_with_format(i as u32 + 1, j as u16, t, &normal)?;
                }
            }
        }
        wb.save(ziel).with_context(|| format!("{} lässt sich nicht speichern. Ist die Datei noch in Excel geöffnet?", ziel.display()))
    }
}
pub(crate) fn kopfzeile(b: &mut Worksheet, k: &[String], breiten: &[f64], f: &Format) -> Result<()> {
    for (j, t) in k.iter().enumerate() {
        b.write_with_format(0, j as u16, t, f)?;
    }
    for (j, w) in breiten.iter().enumerate() {
        b.set_column_width(j as u16, *w)?;
    }
    b.set_freeze_panes(1, 0)?;
    Ok(())
}
pub(crate) fn schreibe(b: &mut Worksheet, z: u32, sp: u16, d: &Data, f: &Format) -> Result<()> {
    match d {
        Data::Empty => {}
        Data::Float(x) => drop(b.write_with_format(z, sp, *x, f)?),
        Data::Int(x) => drop(b.write_with_format(z, sp, *x as f64, f)?),
        d => drop(b.write_with_format(z, sp, text(d), f)?),
    }
    Ok(())
}
