//! Ergebnis in Odoo-Zeilen umsetzen und als Excel im Schema der Liste schreiben.
use crate::abgleich::{kategorienamen, Abgleich, Fund, Unsicher, Zaehler};
use crate::daten::Item;
use crate::liste::*;
use crate::namen::{glatt, re, zitat};
use crate::regeln::*;
use anyhow::{Context, Result};
use calamine::Data;
use indexmap::{IndexMap, IndexSet};
use rust_xlsxwriter::{Color, Format, FormatAlign, Workbook, Worksheet};
use std::collections::HashMap;
use std::path::Path;

/// Eine Unsicher-Zeile: Name im Spiel, vermutlich vorhanden als, External ID, Kategorie, Grund
pub type PruefZeile = [String; 5];

pub struct Ergebnis {
    liste: Liste,
    pub produkte: Vec<Zeile>,
    pub ergaenzungen: Vec<Zeile>,
    pub attribute: Vec<Zeile>,
    pub pruefen: Vec<PruefZeile>,
    /// Vorhanden, nur anders geschrieben
    pub erkannt: Vec<PruefZeile>,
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
}

const AUFFAELLIG: &str = "Auffällig in deiner Liste";

struct Ids {
    produkt: u64,
    attribut: u64,
    variante: u64,
}
impl Ids {
    fn produkt(&mut self) -> String {
        self.produkt += 1;
        format!("productid{:06}", self.produkt)
    }
    fn attribut(&mut self) -> String {
        self.attribut += 1;
        format!("attributeID{:07}", self.attribut)
    }
    fn variante(&mut self) -> String {
        self.variante += 1;
        format!("variantID{:07}", self.variante)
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
    fn ergaenze(&mut self, ids: &mut Ids, name: &str, attribut: &str, varianten: &[(String, Option<&Item>)]) -> Vec<String> {
        let werte = &mut self.0.entry(attribut.into()).or_insert_with(|| (name.into(), IndexMap::new())).1;
        varianten
            .iter()
            .map(|(v, x)| {
                let neu = || Wert {
                    name: v.clone(),
                    id: ids.variante(),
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
/// Einzelnes Kleidungsstueck oder Livery mit Variantenmerkmal: "Odyssey Helmet" + "Tan"
fn echte_variante((v, f): &(Option<String>, Fund)) -> bool {
    (ist_tragbar(&f.item.typ) || f.item.typ == "Paints" || zitat(&f.item.name).is_some()) && v.as_deref().is_some_and(|v| !v.is_empty() && v != "Default")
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

impl Ergebnis {
    pub fn baue(liste: Liste, mut a: Abgleich, rohzahl: usize, stand: String) -> Self {
        let mut ids = Ids {
            produkt: max_id(liste.produkte.iter().map(|p| p.id.as_str())),
            attribut: max_id(liste.attribute.values().map(|a| a.id.as_str())),
            variante: max_id(liste.attribute.values().flat_map(|a| a.werte.iter().map(|w| w.1.as_str()))),
        };
        let mut published: HashMap<&str, Zaehler<String>> = HashMap::new();
        for p in &liste.produkte {
            let wert = text(&p.zeile[9]);
            published.entry(&p.kategorie).or_default().plus(wert.clone());
            published.entry(p.oberkategorie()).or_default().plus(wert);
        }
        let ordnung: IndexSet<&str> = liste.produkte.iter().map(|p| p.kategorie.as_str()).collect();
        let mut belegt: std::collections::HashSet<String> = liste.attribute.keys().map(|a| glatt(a)).collect();
        let mut bloecke = Bloecke::default();
        // ---- neue Produkte
        a.neue.sort_by_cached_key(|g| (ordnung.get_index_of(g.kategorie.as_str()).unwrap_or(usize::MAX), g.kategorie.clone(), glatt(&g.produkt)));
        let mut produkte = vec![];
        for g in &mut a.neue {
            let kat = g.kategorie.as_str();
            g.varianten.sort_by_cached_key(|(v, _)| reihenfolge(v.as_deref().unwrap_or("")));
            let rohstoff = kat.starts_with("Commodities");
            let qualitaet = liste.attribute.get("Quality").filter(|_| rohstoff);
            let mut name = g.produkt.clone();
            let id = ids.produkt();
            let (mut attribut, mut werte, mut tag) = (None, None, None);
            if let Some(q) = qualitaet {
                // alle Rohstoffe teilen sich das vorhandene Attribut "Quality"
                attribut = Some("Quality".to_owned());
                werte = Some(q.werte.iter().map(|w| w.1.clone()).collect::<Vec<_>>().join(","));
            } else {
                let vs: Vec<(String, Option<&Item>)> = if rohstoff {
                    QUALITAET.iter().map(|q| (q.to_string(), None)).collect()
                } else if g.varianten.len() > 1 || echte_variante(&g.varianten[0]) {
                    g.varianten.iter().map(|(v, f)| (v.clone().unwrap_or_else(|| "Default".into()), Some(&f.item))).collect()
                } else {
                    // Einzelstueck ohne erkennbare Variante: kein Attribut, wie in der Liste
                    let x = &g.varianten[0].1.item;
                    name = x.name.clone();
                    tag = tags(x);
                    vec![]
                };
                if !vs.is_empty() {
                    let n = if belegt.contains(&glatt(&name)) { format!("{name} ({})", kat.rsplit(" / ").next().unwrap()) } else { name.clone() };
                    belegt.insert(glatt(&n));
                    let aid = ids.attribut();
                    werte = Some(bloecke.ergaenze(&mut ids, &n, &aid, &vs).join(","));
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
        let fehlende_varianten = a.ergaenzungen.values().map(Vec::len).sum();
        a.ergaenzungen.sort_by(|i, _, j, _| liste.produkte[*i].id.cmp(&liste.produkte[*j].id));
        let mut ergaenzungen = vec![];
        for (i, vs) in &mut a.ergaenzungen {
            let p = &liste.produkte[*i];
            vs.sort_by_cached_key(|(v, _)| reihenfolge(v));
            let mut neu: Vec<(String, Option<&Item>)> = vs.iter().map(|(v, x)| (v.clone(), Some(x))).collect();
            let (name, aid) = if liste.varianten(p).is_empty() {
                if neu[0].0 != "Default" {
                    neu.insert(0, ("Default".into(), None)); // der bisherige Artikel wird zur Variante "Default"
                }
                (p.name.replace("\\n", "").trim().to_owned(), ids.attribut())
            } else {
                (p.attribut.clone(), liste.attribute[&p.attribut].id.clone())
            };
            let neue_ids = bloecke.ergaenze(&mut ids, &name, &aid, &neu);
            let bisher = text(&p.zeile[13]);
            let alle: IndexSet<String> = re!(r"variantID\d+").find_iter(&bisher).map(|m| m.as_str().to_owned()).chain(neue_ids).collect();
            let mut z = p.zeile[..14].to_vec();
            z[12] = s(name);
            z[13] = s(alle.into_iter().collect::<Vec<_>>().join(","));
            ergaenzungen.push(z);
        }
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
        let bekannt = kategorienamen(&liste);
        let mut neue_kategorien: Vec<String> = produkte.iter().map(|z| text(&z[2])).filter(|k| !bekannt.contains(k)).collect::<IndexSet<_>>().into_iter().collect();
        neue_kategorien.sort();
        let zeilen = |l: Vec<Unsicher>| {
            let mut z: Vec<PruefZeile> = l
                .into_iter()
                .map(|u| {
                    let p = &liste.produkte[u.produkt];
                    [u.name, u.vermutlich.replace("\\n", ""), p.id.clone(), p.kategorie.clone(), u.grund.into()]
                })
                .collect();
            z.sort_by_cached_key(|z| (z[3].clone(), glatt(&z[0])));
            z
        };
        let (pruefen, erkannt) = (zeilen(a.unsicher), zeilen(a.erkannt));
        Self { liste, produkte, ergaenzungen, attribute, pruefen, erkannt, ignoriert: a.ignoriert, warnungen: a.warnungen, neue_werte, neue_kategorien, fehlende_varianten, items: a.items, vorhanden: a.vorhanden, rohzahl, stand }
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
            z("Verglichene Spiel-Items (nach Name, ohne interne Objekte)", self.items),
            z("Davon schon in deiner Liste", self.vorhanden),
            z("  darunter anders geschrieben (Blatt Andere Schreibweise, nichts zu tun)", self.erkannt.len()),
            z("  darunter über dein Blatt Ignore zugeordnet", self.ignoriert),
            t(""),
            t("Import-Reihenfolge in Odoo"),
            t("1. Kategorien (neue Zeilen sind gelb)"),
            t("2. Attributes & Variants"),
            t("3. Products"),
            t("4. Products Ergänzung: gleiche External ID wie bei dir, Varianten-Spalte enthält alte und neue IDs. Bitte zuerst mit einem Produkt testen: Odoo kann beim Import eine zweite Attributzeile anlegen, statt die vorhandene zu erweitern."),
            t(""),
            t("Stimmt ein Eintrag unter Prüfen oder Andere Schreibweise, kopiere die ersten drei Spalten in dein Blatt Ignore. Dann erscheint er nicht mehr."),
            t("Gelbe Kategorie = gab es in deiner Liste noch nicht."),
            t("Tags enthalten Size, Grade und Klasse. „Buyable ingame“ steht nicht in den Spieldaten und fehlt deshalb."),
            t("Hatte ein vorhandenes Produkt noch keine Varianten, steht bei Products Ergänzung zusätzlich „Default“ für den bisherigen Artikel."),
            t("„Default“ steht für das Grundprodukt ohne weiteren Namen: „TrueDef-Pro Arms“ im Spiel ist „TruDef-Pro Arms“ mit „Default“ bei dir."),
            t("Items mit identischem Namen im Spiel zählen einmal."),
            (format!("Quelle: github.com/StarCitizenWiki/scunpacked-data{stand}"), None),
        ];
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
            kopfzeile(blatt, &self.kopf(PRODUCTS), &BREIT, &kopf)?;
            for (i, z) in zeilen.iter().enumerate() {
                for (j, d) in z.iter().enumerate() {
                    let neu = j == 2 && self.neue_kategorien.contains(&text(d));
                    schreibe(blatt, i as u32 + 1, j as u16, d, if neu { &gelb } else { &normal })?;
                }
            }
        }
        let blatt = wb.add_worksheet().set_name(ATTRIBUTE)?;
        kopfzeile(blatt, &self.kopf(ATTRIBUTE), &[45.0, 20.0, 22.0, 18.0, 13.0, 11.0, 40.0, 20.0, 25.0, 32.0], &kopf)?;
        for (i, z) in self.attribute.iter().enumerate() {
            for (j, d) in z.iter().enumerate() {
                schreibe(blatt, i as u32 + 1, j as u16, d, &normal)?;
            }
        }
        for name in [KATEGORIEN, WEITERE[0], WEITERE[1]] {
            let Some(r) = self.liste.blaetter.get(name) else { continue };
            let blatt = wb.add_worksheet().set_name(name)?;
            kopfzeile(blatt, &self.kopf(name), &[20.0, 22.0, 42.0, 14.0, 24.0], &kopf)?;
            let mut n = 0;
            for z in zeilen(r, 1) {
                n += 1;
                for (j, d) in z.iter().enumerate() {
                    schreibe(blatt, n, j as u16, d, &normal)?;
                }
            }
            if name == KATEGORIEN {
                let ids: Vec<String> = zeilen(r, 1).iter().map(|z| text(&z[0])).collect();
                let max = max_id(ids.iter().map(String::as_str));
                for (i, k) in self.neue_kategorien.iter().enumerate() {
                    let (o, u) = k.split_once(" / ").unwrap_or(("", k));
                    for (j, t) in [format!("katergorieid{:05}", max + 1 + i as u64), o.into(), u.into()].iter().enumerate() {
                        blatt.write_with_format(n + 1 + i as u32, j as u16, t, &gelb)?;
                    }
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
    fn kopf(&self, blatt: &str) -> Vec<String> {
        let mut k: Vec<String> = self.liste.blaetter[blatt].headers_text();
        while k.last().is_some_and(String::is_empty) {
            k.pop();
        }
        k
    }
}
trait Kopf {
    fn headers_text(&self) -> Vec<String>;
}
impl Kopf for calamine::Range<Data> {
    fn headers_text(&self) -> Vec<String> {
        let b = self.end().map_or(0, |e| e.1);
        (0..=b).map(|j| self.get_value((0, j)).map(text).unwrap_or_default()).collect()
    }
}
fn kopfzeile(b: &mut Worksheet, k: &[String], breiten: &[f64], f: &Format) -> Result<()> {
    for (j, t) in k.iter().enumerate() {
        b.write_with_format(0, j as u16, t, f)?;
    }
    for (j, w) in breiten.iter().enumerate() {
        b.set_column_width(j as u16, *w)?;
    }
    b.set_freeze_panes(1, 0)?;
    Ok(())
}
fn schreibe(b: &mut Worksheet, z: u32, sp: u16, d: &Data, f: &Format) -> Result<()> {
    match d {
        Data::Empty => {}
        Data::Float(x) => drop(b.write_with_format(z, sp, *x, f)?),
        Data::Int(x) => drop(b.write_with_format(z, sp, *x as f64, f)?),
        d => drop(b.write_with_format(z, sp, text(d), f)?),
    }
    Ok(())
}
