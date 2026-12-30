//! Ergebnis des Spielvergleichs: Tabelle der Eintraege und Auswahl, was mit ihnen passiert.
use super::{fehlertext, mit_einfuegen, suchworte, SCHMAL};
use eframe::egui::{self, Align, Color32, Layout, RichText};
use egui_extras::{Column, TableBuilder};
use sc_abgleich::ausgabe::Ergebnis;
use sc_abgleich::entscheidung::{sauber, Arbeitsstand, Art, Entscheidung, Herkunft};
use sc_abgleich::namen::glatt;
use std::collections::BTreeSet;
use std::path::Path;

#[derive(Clone, Copy, PartialEq)]
enum Filter {
    Alle,
    Bestaetigt,
    Unbestaetigt,
    Geaendert,
    Art(Art),
}
/// Was unten im Entscheidungsbereich eingestellt ist
struct Formular {
    art: Art,
    name: String,
    variante: String,
    kategorie: String,
    produkt: Option<usize>,
    suche: String,
    odoo: String,
    id: String,
    /// Name anpassen: Produkt in der Liste, Variante, neuer Produkt- und Variantenname
    neu: Option<(usize, String, String, String)>,
}
struct Zahlen {
    umbenannt: usize,
    produkte: usize,
    ergaenzt: usize,
    varianten: usize,
}
pub struct Ansicht {
    pub stand: Arbeitsstand,
    zahlen: Zahlen,
    /// Suchtext je Eintrag und je Produkt der Liste
    suchtext: Vec<String>,
    produktsuche: Vec<String>,
    kategorien: Vec<String>,
    herkunft: Herkunft,
    filter: Filter,
    suche: String,
    auswahl: BTreeSet<usize>,
    /// letzte angeklickte Zeile, fuer die Auswahl mit Umschalt
    anker: Option<usize>,
    formular: Option<Formular>,
    fehler: Option<String>,
    zuruecksetzen: bool,
    veraendert: bool,
}

fn art_text(a: Art) -> &'static str {
    match a {
        Art::Produkt => "Neues Produkt",
        Art::Variante => "Variante",
        Art::Umbenennen => "Name anpassen",
        Art::Ignore => "Ignore",
        Art::Offen => "Offen",
    }
}
fn art_farbe(a: Art, dunkel: bool) -> Color32 {
    let [hell, dkl] = match a {
        Art::Produkt => [[0, 105, 60], [110, 215, 150]],
        Art::Variante => [[0, 85, 165], [130, 185, 255]],
        Art::Umbenennen => [[125, 50, 150], [215, 160, 240]],
        Art::Ignore => [[95, 95, 95], [175, 175, 175]],
        Art::Offen => [[165, 80, 0], [255, 185, 95]],
    };
    let [r, g, b] = if dunkel { dkl } else { hell };
    Color32::from_rgb(r, g, b)
}

impl Ansicht {
    pub fn neu(stand: Arbeitsstand) -> Self {
        let suchtext = stand.eintraege.iter().map(|e| glatt(&format!("{} {} {}", e.item.name, e.kategorie, e.aufteilung.0))).collect();
        let produktsuche = stand.liste.produkte.iter().map(|p| glatt(&format!("{} {} {}", p.name, p.kategorie, p.id))).collect();
        let kategorien = stand.kategorien();
        let mut a = Self {
            stand, zahlen: Zahlen { umbenannt: 0, produkte: 0, ergaenzt: 0, varianten: 0 }, suchtext, produktsuche, kategorien, herkunft: Herkunft::NeuesProdukt, filter: Filter::Alle,
            suche: String::new(), auswahl: BTreeSet::new(), anker: None, formular: None, fehler: None, zuruecksetzen: false, veraendert: false,
        };
        a.zaehle();
        a
    }
    pub fn markiert(&self) -> &BTreeSet<usize> {
        &self.auswahl
    }
    fn zaehle(&mut self) {
        let e = Ergebnis::baue(&self.stand);
        self.zahlen = Zahlen { umbenannt: e.umbenannt.len(), produkte: e.produkte.len(), ergaenzt: e.ergaenzungen.len(), varianten: e.fehlende_varianten };
    }
    fn ziel(&self, i: usize) -> String {
        match &self.stand.eintraege[i].entscheidung {
            Entscheidung::Produkt { name, variante, .. } if variante.is_empty() => name.clone(),
            Entscheidung::Produkt { name, variante, .. } => format!("{name}  +  {variante}"),
            Entscheidung::Variante { produkt, variante } => format!("{}  +  {variante}", sauber(&self.stand.liste.produkte[*produkt].name)),
            Entscheidung::Umbenennen { name, variante, .. } if variante.is_empty() => name.clone(),
            Entscheidung::Umbenennen { name, variante, .. } => format!("{name}  +  {variante}"),
            Entscheidung::Ignore { odoo, id } => [odoo.as_str(), id].iter().filter(|t| !t.is_empty()).copied().collect::<Vec<_>>().join(", "),
            Entscheidung::Offen => match &self.stand.eintraege[i].vermutlich {
                Some((n, _)) => format!("vermutlich {n}"),
                None => String::new(),
            },
        }
    }
    fn sichtbar(&self) -> Vec<usize> {
        let suche = suchworte(&self.suche);
        let passt = |i: &usize| {
            let e = &self.stand.eintraege[*i];
            let f = match self.filter {
                Filter::Alle => true,
                Filter::Bestaetigt => e.bestaetigt,
                Filter::Unbestaetigt => !e.bestaetigt,
                Filter::Geaendert => e.geaendert(),
                Filter::Art(a) => e.entscheidung.art() == a,
            };
            e.herkunft == self.herkunft && f && suche.iter().all(|s| self.suchtext[*i].contains(s))
        };
        (0..self.stand.eintraege.len()).filter(passt).collect()
    }
    /// Formular mit dem aktuellen Stand der Auswahl fuellen
    fn fuelle_formular(&mut self) {
        let mut f = Formular { art: Art::Offen, name: String::new(), variante: String::new(), kategorie: String::new(), produkt: None, suche: String::new(), odoo: String::new(), id: String::new(), neu: None };
        let Some(&i) = self.auswahl.first() else {
            self.formular = None;
            return;
        };
        let e = &self.stand.eintraege[i];
        f.art = e.entscheidung.art();
        f.produkt = e.vermutlich.as_ref().map(|v| v.1);
        f.suche = e.aufteilung.0.split_whitespace().next().unwrap_or("").to_owned();
        if self.auswahl.len() == 1 {
            (f.name, f.variante, f.kategorie) = (e.aufteilung.0.clone(), e.aufteilung.1.clone(), e.kategorie.clone());
            if let Entscheidung::Ignore { odoo, id } = e.als_ignore(&self.stand.liste) {
                (f.odoo, f.id) = (odoo, id);
            }
            let umbenennung = Some(e.entscheidung.clone()).filter(|e| e.art() == Art::Umbenennen).or_else(|| e.als_umbenennung(&self.stand.liste));
            if let Some(Entscheidung::Umbenennen { produkt, wert_id, name, variante }) = umbenennung {
                f.neu = Some((produkt, wert_id, name, variante));
            }
            match &e.entscheidung {
                Entscheidung::Produkt { name, variante, kategorie } => (f.name, f.variante, f.kategorie) = (name.clone(), variante.clone(), kategorie.clone()),
                Entscheidung::Variante { produkt, variante } => (f.produkt, f.variante) = (Some(*produkt), variante.clone()),
                Entscheidung::Ignore { odoo, id } => (f.odoo, f.id) = (odoo.clone(), id.clone()),
                Entscheidung::Umbenennen { .. } | Entscheidung::Offen => {}
            }
        } else if let Entscheidung::Variante { produkt, .. } = &e.entscheidung {
            f.produkt = Some(*produkt);
        }
        self.formular = Some(f);
        self.fehler = None;
    }
    fn uebernehmen(&mut self, ordner: &Path) {
        let Some(f) = &self.formular else { return };
        let einzeln = self.auswahl.len() == 1;
        let oder = |t: &str, sonst: &str| if t.trim().is_empty() { sonst.to_owned() } else { t.to_owned() };
        let mut neu = vec![];
        for &i in &self.auswahl {
            let e = &self.stand.eintraege[i];
            neu.push((i, match f.art {
                Art::Produkt if einzeln => Entscheidung::Produkt { name: f.name.clone(), variante: f.variante.clone(), kategorie: f.kategorie.clone() },
                Art::Produkt => {
                    let variante = if f.name.trim().is_empty() { e.aufteilung.1.clone() } else { e.variante_von(&f.name) };
                    Entscheidung::Produkt { name: oder(&f.name, &e.aufteilung.0), variante, kategorie: oder(&f.kategorie, &e.kategorie) }
                }
                Art::Variante => {
                    let Some(produkt) = f.produkt else {
                        self.fehler = Some("Bitte erst das Produkt aus deiner Liste wählen.".into());
                        return;
                    };
                    let variante = if einzeln { f.variante.clone() } else { e.variante_von(&self.stand.liste.produkte[produkt].name) };
                    Entscheidung::Variante { produkt, variante }
                }
                Art::Umbenennen => match (&f.neu, e.als_umbenennung(&self.stand.liste)) {
                    (Some((produkt, wert_id, name, variante)), _) => Entscheidung::Umbenennen { produkt: *produkt, wert_id: wert_id.clone(), name: name.clone(), variante: variante.clone() },
                    (None, Some(u)) => u,
                    (None, None) => continue,
                },
                Art::Ignore if einzeln => Entscheidung::Ignore { odoo: f.odoo.clone(), id: f.id.clone() },
                Art::Ignore => e.als_ignore(&self.stand.liste),
                Art::Offen => Entscheidung::Offen,
            }));
        }
        let mut fehler = vec![];
        let mut rest = BTreeSet::new();
        for (i, e) in neu {
            match self.stand.setze(i, e) {
                Ok(()) => self.stand.eintraege[i].bestaetigt = true,
                Err(e) => {
                    fehler.push(format!("{e:#}."));
                    rest.insert(i);
                }
            }
        }
        self.stand.ziehe_namen_mit();
        self.abschluss(ordner);
        if !fehler.is_empty() {
            // Was nicht geklappt hat, bleibt markiert
            let mehr = if fehler.len() > 1 { format!(" Bei {} weiteren Einträgen ging es auch nicht.", fehler.len() - 1) } else { String::new() };
            self.fehler = Some(format!("{}{mehr}", fehler[0]));
            self.auswahl = rest;
        } else {
            self.auswahl.clear();
            self.formular = None;
        }
    }
    fn vorschlag(&mut self, ordner: &Path) {
        for i in std::mem::take(&mut self.auswahl) {
            self.stand.eintraege[i].verwerfe();
        }
        self.formular = None;
        self.abschluss(ordner);
    }
    /// Eintraege so abhaken, wie sie gerade stehen
    fn bestaetige(&mut self, welche: &[usize], ja: bool, ordner: &Path) {
        for i in welche {
            self.stand.eintraege[*i].bestaetigt = ja;
        }
        self.abschluss(ordner);
    }
    /// Bestaetigte Eintraege, aus denen etwas folgt (Offene nicht)
    pub fn bestaetigt(&self) -> usize {
        self.stand.eintraege.iter().filter(|e| e.bestaetigt && e.entscheidung != Entscheidung::Offen).count()
    }
    fn abschluss(&mut self, ordner: &Path) {
        self.fehler = self.stand.speichere_entscheidungen(ordner).err().map(|e| format!("{e:#}"));
        self.zaehle();
        self.veraendert = true;
    }
    fn klick(&mut self, zeile: usize, sicht: &[usize], tasten: egui::Modifiers) {
        let i = sicht[zeile];
        match self.anker.and_then(|a| sicht.iter().position(|x| *x == a)).filter(|_| tasten.shift) {
            Some(a) => self.auswahl.extend(&sicht[a.min(zeile)..=a.max(zeile)]),
            None if tasten.command => {
                if !self.auswahl.remove(&i) {
                    self.auswahl.insert(i);
                }
            }
            None => self.auswahl = BTreeSet::from([i]),
        }
        if !tasten.shift {
            self.anker = Some(i);
        }
        self.fuelle_formular();
    }

    /// Rueckgabe: Entscheidungen haben sich geaendert
    pub fn zeige(&mut self, ui: &mut egui::Ui, ordner: &Path) -> bool {
        self.kopf(ui, ordner);
        if self.formular.is_some() {
            egui::Panel::bottom("entscheidung").exact_size(190.0).show(ui, |ui| self.formular(ui, ordner));
        }
        egui::CentralPanel::default().show(ui, |ui| self.tabelle(ui, ordner));
        std::mem::take(&mut self.veraendert)
    }
    fn kopf(&mut self, ui: &mut egui::Ui, ordner: &Path) {
        let s = &self.stand;
        let ignoriert = if s.ignoriert > 0 { format!(", {} davon über dein Blatt „Ignore“", s.ignoriert) } else { String::new() };
        ui.label(format!("{} Spiel-Items verglichen, {} stehen schon in deiner Liste{ignoriert}. Bestätigt: {} von {} Einträgen.", s.items, s.vorhanden, s.eintraege.iter().filter(|e| e.bestaetigt).count(), s.eintraege.len()));
        let umbenannt = if self.zahlen.umbenannt > 0 { format!(" Geänderte Namen: {}.", self.zahlen.umbenannt) } else { String::new() };
        ui.label(format!(
            "In die Excel kommen {} neue Produkte, {} neue Varianten für {} vorhandene Produkte und {} neue Ignore-Einträge. Offen: {}.{umbenannt}",
            self.zahlen.produkte, self.zahlen.varianten, self.zahlen.ergaenzt, s.anzahl(Art::Ignore), s.anzahl(Art::Offen)
        ));
        if !s.warnungen.is_empty() {
            let titel = RichText::new(format!("Auffällig in deiner Liste ({})", s.warnungen.len())).color(ui.visuals().warn_fg_color);
            egui::CollapsingHeader::new(titel).id_salt("warnungen").show(ui, |ui| {
                egui::ScrollArea::vertical().max_height(110.0).show(ui, |ui| {
                    for w in &s.warnungen {
                        ui.label(w);
                    }
                });
            });
        }
        ui.add_space(4.0);
        let vorher = self.herkunft;
        ui.horizontal_wrapped(|ui| {
            for (h, t) in [
                (Herkunft::NeuesProdukt, "Neue Produkte"),
                (Herkunft::FehlendeVariante, "Fehlende Varianten"),
                (Herkunft::Unsicher, "Prüfen"),
                (Herkunft::AndereSchreibweise, "Andere Schreibweise"),
            ] {
                let n = self.stand.eintraege.iter().filter(|e| e.herkunft == h).count();
                ui.selectable_value(&mut self.herkunft, h, format!("{t} ({n})"));
            }
        });
        if vorher != self.herkunft {
            self.auswahl.clear();
            self.formular = None;
        }
        ui.weak(match self.herkunft {
            Herkunft::NeuesProdukt => "Diese Items hast du noch nicht. Vorschlag: als neues Produkt anlegen.",
            Herkunft::FehlendeVariante => "Das Produkt hast du schon, diese Variante fehlt. Vorschlag: Variante ergänzen.",
            Herkunft::Unsicher => "Unklar, ob du das Item schon unter anderem Namen hast. Bitte entscheide selbst.",
            Herkunft::AndereSchreibweise => "Diese Items hast du schon, sie heißen im Spiel nur etwas anders. Mit „Ignore“ verschwinden sie hier.",
        });
        ui.horizontal(|ui| {
            mit_einfuegen(ui.add(egui::TextEdit::singleline(&mut self.suche).hint_text("Suchen").desired_width(200.0)));
            let text = |f: Filter| match f {
                Filter::Alle => "Alle Entscheidungen",
                Filter::Bestaetigt => "Bestätigt",
                Filter::Unbestaetigt => "Noch nicht bestätigt",
                Filter::Geaendert => "Vom Vorschlag abweichend",
                Filter::Art(a) => art_text(a),
            };
            egui::ComboBox::from_id_salt("filter").selected_text(text(self.filter)).width(160.0).show_ui(ui, |ui| {
                for f in [Filter::Alle, Filter::Bestaetigt, Filter::Unbestaetigt, Filter::Geaendert, Filter::Art(Art::Produkt), Filter::Art(Art::Variante), Filter::Art(Art::Umbenennen), Filter::Art(Art::Ignore), Filter::Art(Art::Offen)] {
                    ui.selectable_value(&mut self.filter, f, text(f));
                }
            });
            let sicht = self.sichtbar();
            if ui.add_enabled(!sicht.is_empty(), egui::Button::new(format!("Alle {} markieren", sicht.len()))).clicked() {
                self.auswahl = sicht.into_iter().collect();
                self.fuelle_formular();
            }
            let geaendert = self.stand.eintraege.iter().filter(|e| e.bearbeitet()).count();
            if geaendert > 0 {
                if self.zuruecksetzen {
                    ui.label(format!("{geaendert} Entscheidungen verwerfen?"));
                    if ui.button("Ja, verwerfen").clicked() {
                        self.stand.setze_zurueck();
                        self.auswahl.clear();
                        self.formular = None;
                        self.zuruecksetzen = false;
                        self.abschluss(ordner);
                    }
                    if ui.button("Abbrechen").clicked() {
                        self.zuruecksetzen = false;
                    }
                } else if ui.button(format!("{geaendert} Entscheidungen zurücksetzen …")).clicked() {
                    self.zuruecksetzen = true;
                }
            }
        });
        if self.formular.is_none() {
            fehlertext(ui, &self.fehler);
        }
        ui.add_space(2.0);
    }
    fn tabelle(&mut self, ui: &mut egui::Ui, ordner: &Path) {
        let sicht = self.sichtbar();
        if sicht.is_empty() {
            ui.label("Keine Treffer.");
            return;
        }
        let breite = ui.available_width();
        let dunkel = ui.visuals().dark_mode;
        let (mut geklickt, mut abgehakt) = (None, None);
        let letzte = if matches!(self.herkunft, Herkunft::Unsicher) { "Grund" } else { "Kategorie" };
        TableBuilder::new(ui)
            .id_salt(self.herkunft as usize)
            .striped(true)
            .auto_shrink(false)
            .sense(egui::Sense::click())
            .cell_layout(Layout::left_to_right(Align::Center))
            .column(Column::exact(76.0))
            .column(Column::initial(breite * 0.28).at_least(120.0).clip(true).resizable(true))
            .column(Column::initial(115.0).at_least(80.0).clip(true).resizable(true))
            .column(Column::initial(breite * 0.33).at_least(100.0).clip(true).resizable(true))
            .column(Column::remainder().clip(true))
            .header(22.0, |mut h| {
                for k in ["Bestätigt", "Name im Spiel", "Entscheidung", "Produkt und Variante", letzte] {
                    h.col(|ui| {
                        ui.strong(k);
                    });
                }
            })
            .body(|b| {
                b.rows(20.0, sicht.len(), |mut z| {
                    let (zeile, i) = (z.index(), sicht[z.index()]);
                    let e = &self.stand.eintraege[i];
                    z.set_selected(self.auswahl.contains(&i));
                    let zelle = |ui: &mut egui::Ui, t: RichText| {
                        ui.add(egui::Label::new(t).truncate().selectable(false));
                    };
                    z.col(|ui| {
                        ui.add_space(24.0);
                        let mut haken = e.bestaetigt;
                        if haken {
                            let w = &mut ui.visuals_mut().widgets;
                            for v in [&mut w.inactive, &mut w.hovered, &mut w.active] {
                                v.bg_fill = Color32::from_rgb(25, 130, 70);
                                v.fg_stroke = egui::Stroke::new(2.0, Color32::WHITE);
                            }
                        }
                        if ui.checkbox(&mut haken, "").changed() {
                            abgehakt = Some((i, haken));
                        }
                    });
                    z.col(|ui| zelle(ui, RichText::new(&e.item.name)));
                    let art = e.entscheidung.art();
                    let t = RichText::new(format!("{}{}", art_text(art), if e.geaendert() { " *" } else { "" })).color(art_farbe(art, dunkel));
                    z.col(|ui| zelle(ui, if e.geaendert() { t.strong() } else { t }));
                    z.col(|ui| zelle(ui, RichText::new(self.ziel(i))));
                    let kategorie = match &e.entscheidung {
                        Entscheidung::Produkt { kategorie, .. } => kategorie,
                        Entscheidung::Variante { produkt, .. } => &self.stand.liste.produkte[*produkt].kategorie,
                        _ => &e.kategorie,
                    };
                    z.col(|ui| zelle(ui, RichText::new(if letzte == "Grund" { &e.grund } else { kategorie })));
                    if z.response().clicked() {
                        geklickt = Some(zeile);
                    }
                });
            });
        if let Some((i, haken)) = abgehakt {
            self.bestaetige(&[i], haken, ordner);
        } else if let Some(z) = geklickt {
            let tasten = ui.input(|i| i.modifiers);
            self.klick(z, &sicht, tasten);
        }
    }
    fn formular(&mut self, ui: &mut egui::Ui, ordner: &Path) {
        let (mut uebernehmen, mut vorschlag, mut schliessen, mut haken) = (false, false, false, false);
        let einzeln = self.auswahl.len() == 1;
        let geaendert = self.auswahl.iter().any(|i| self.stand.eintraege[*i].bearbeitet());
        let alle_bestaetigt = self.auswahl.iter().all(|i| self.stand.eintraege[*i].bestaetigt);
        let Some(f) = &mut self.formular else { return };
        ui.add_space(SCHMAL);
        ui.horizontal(|ui| {
            match self.auswahl.first().filter(|_| einzeln) {
                Some(&i) => ui.strong(&self.stand.eintraege[i].item.name),
                None => ui.strong(format!("{} Einträge markiert", self.auswahl.len())),
            };
            if einzeln {
                ui.weak("Mehrere markieren: Strg oder Umschalt halten");
            }
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                schliessen = ui.button("Schließen").clicked();
                vorschlag = geaendert && ui.button("Vorschlag wiederherstellen").clicked();
                let k = ui.button(if alle_bestaetigt { "Bestätigung aufheben" } else { "Nur bestätigen" });
                haken = k.on_hover_text("Lässt die Entscheidung in der Tabelle, wie sie ist, und setzt nur das Häkchen").clicked();
                uebernehmen = ui.button(RichText::new("Übernehmen").strong()).on_hover_text("Speichert die Auswahl hier unten und bestätigt sie").clicked();
            });
        });
        ui.horizontal(|ui| {
            let bekannt = self.auswahl.iter().all(|i| self.stand.eintraege[*i].vermutlich.is_some());
            for (a, t) in [(Art::Produkt, "Neues Produkt"), (Art::Variante, "Variante eines vorhandenen Produkts"), (Art::Umbenennen, "Name anpassen"), (Art::Ignore, "Auf die Ignore-Liste"), (Art::Offen, "Offen lassen")] {
                if a != Art::Umbenennen || bekannt {
                    ui.radio_value(&mut f.art, a, t);
                }
            }
        });
        if let Some(e) = self.auswahl.first().filter(|_| einzeln).map(|i| &self.stand.eintraege[*i]).filter(|e| !e.grund.is_empty()) {
            let v = e.vermutlich.as_ref().map(|v| format!("Vermutlich „{}“. ", v.0)).unwrap_or_default();
            ui.label(format!("{v}{}", e.grund));
        }
        ui.add_space(2.0);
        let zeile = |ui: &mut egui::Ui, name: &str, text: &mut String, hinweis: &str| {
            ui.label(name);
            let hoehe = ui.spacing().interact_size.y;
            mit_einfuegen(ui.add_sized([420.0, hoehe], egui::TextEdit::singleline(text).hint_text(hinweis)));
        };
        match f.art {
            Art::Produkt => {
                egui::Grid::new("produkt").num_columns(2).show(ui, |ui| {
                    zeile(ui, "Produktname", &mut f.name, "leer = Vorschlag je Eintrag");
                    ui.end_row();
                    if einzeln {
                        zeile(ui, "Variante", &mut f.variante, "leer = Produkt ohne Varianten");
                        ui.end_row();
                    }
                    ui.label("Kategorie");
                    ui.horizontal(|ui| {
                        mit_einfuegen(ui.add(egui::TextEdit::singleline(&mut f.kategorie).hint_text("leer = Vorschlag je Eintrag").desired_width(420.0)));
                        egui::ComboBox::from_id_salt("kategorie").selected_text("Auswählen").width(110.0).height(260.0).show_ui(ui, |ui| {
                            ui.set_min_width(300.0);
                            for k in &self.kategorien {
                                ui.selectable_value(&mut f.kategorie, k.clone(), k);
                            }
                        });
                    });
                    ui.end_row();
                });
                ui.weak("Gleicher Produktname und gleiche Kategorie ergeben ein gemeinsames Produkt mit mehreren Varianten.");
            }
            Art::Variante => {
                let mut gewaehlt = None;
                egui::Grid::new("variante").num_columns(2).show(ui, |ui| {
                    ui.label("Produkt");
                    ui.horizontal(|ui| match f.produkt {
                        Some(p) => {
                            let p = &self.stand.liste.produkte[p];
                            ui.strong(sauber(&p.name));
                            ui.weak(format!("{}, {}", p.kategorie, p.id));
                            if ui.button("Anderes wählen").clicked() {
                                f.produkt = None;
                            }
                        }
                        None => {
                            mit_einfuegen(ui.add(egui::TextEdit::singleline(&mut f.suche).hint_text("In deiner Liste suchen, z. B. odyssey helmet").desired_width(420.0)));
                        }
                    });
                    ui.end_row();
                    if einzeln && f.produkt.is_some() {
                        zeile(ui, "Variante", &mut f.variante, "z. B. Tan");
                        ui.end_row();
                    }
                });
                if f.produkt.is_none() {
                    let worte = suchworte(&f.suche);
                    let treffer: Vec<usize> = (0..self.produktsuche.len()).filter(|i| !worte.is_empty() && worte.iter().all(|w| self.produktsuche[*i].contains(w))).take(51).collect();
                    egui::ScrollArea::vertical().max_height(92.0).id_salt("treffer").auto_shrink([false, true]).show(ui, |ui| {
                        for i in treffer.iter().take(50) {
                            let p = &self.stand.liste.produkte[*i];
                            if ui.selectable_label(false, format!("{}   ({}, {})", sauber(&p.name), p.kategorie, p.id)).clicked() {
                                gewaehlt = Some(*i);
                            }
                        }
                        if treffer.len() > 50 {
                            ui.weak("Weitere Treffer, bitte genauer suchen.");
                        } else if treffer.is_empty() && !worte.is_empty() {
                            ui.weak("Kein Produkt gefunden.");
                        }
                    });
                } else if !einzeln {
                    ui.weak("Als Variante wird jeweils der Teil des Namens genommen, der nicht im Produktnamen steht.");
                }
                if let Some(p) = gewaehlt {
                    f.produkt = Some(p);
                    if let Some(i) = self.auswahl.first().filter(|_| einzeln) {
                        f.variante = self.stand.eintraege[*i].variante_von(&self.stand.liste.produkte[p].name);
                    }
                }
            }
            Art::Umbenennen => {
                if let (Some((p, wert_id, name, variante)), Some(&i)) = (&mut f.neu, self.auswahl.first()) {
                    let produkt = &self.stand.liste.produkte[*p];
                    let varianten = self.stand.liste.varianten(produkt);
                    egui::Grid::new("umbenennen").num_columns(3).show(ui, |ui| {
                        zeile(ui, "Produktname", name, "");
                        ui.weak(format!("bisher {}", sauber(&produkt.name)));
                        ui.end_row();
                        if let Some((alt, _)) = varianten.iter().find(|v| v.1 == *wert_id) {
                            zeile(ui, "Variante", variante, "");
                            let mut gewaehlt = None;
                            ui.horizontal(|ui| {
                                ui.weak("bisher");
                                egui::ComboBox::from_id_salt("bisher").selected_text(alt).width(200.0).height(220.0).show_ui(ui, |ui| {
                                    for (v, id) in varianten {
                                        if ui.selectable_label(id == wert_id, v).clicked() {
                                            gewaehlt = Some((v.clone(), id.clone()));
                                        }
                                    }
                                });
                            });
                            ui.end_row();
                            if let Some((v, id)) = gewaehlt {
                                if let Entscheidung::Umbenennen { name: n, variante: v, wert_id: w, .. } = self.stand.eintraege[i].umbenennung_fuer(*p, sauber(&produkt.name), v, id) {
                                    (*name, *variante, *wert_id) = (n, v, w);
                                }
                            }
                        }
                    });
                    ui.weak(if varianten.is_empty() { "Ändert den Namen des vorhandenen Eintrags, die External ID bleibt gleich." } else { "Die External IDs bleiben gleich. Ein neuer Produktname gilt für alle Varianten des Produkts." });
                } else {
                    ui.weak("Alle markierten Einträge bekommen den Namen aus dem Spiel. Die External IDs bleiben gleich.");
                }
            }
            Art::Ignore => {
                if einzeln {
                    egui::Grid::new("ignore").num_columns(2).show(ui, |ui| {
                        zeile(ui, "Name in Odoo", &mut f.odoo, "darf leer bleiben");
                        ui.end_row();
                        zeile(ui, "External ID", &mut f.id, "darf leer bleiben");
                        ui.end_row();
                    });
                }
                ui.weak("Der Eintrag steht gelb im Blatt „Ignore“ der Excel. Kopiere ihn in deine Liste, dann gilt er auch dort.");
            }
            Art::Offen => {
                ui.weak("Der Eintrag wird nicht zum Import ausgegeben und steht in der Excel zur Erinnerung unter „Prüfen“.");
            }
        }
        fehlertext(ui, &self.fehler);
        if uebernehmen {
            self.uebernehmen(ordner);
        } else if haken {
            let welche: Vec<usize> = self.auswahl.iter().copied().collect();
            self.bestaetige(&welche, !alle_bestaetigt, ordner);
            self.auswahl.clear();
            self.formular = None;
        } else if vorschlag {
            self.vorschlag(ordner);
        } else if schliessen {
            self.auswahl.clear();
            self.formular = None;
        }
    }
}
