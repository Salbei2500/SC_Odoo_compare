//! Bereich "Google Sheet": einmalige Einrichtung, Pruefung der IDs, Vorschau und Schreiben.
use super::{entscheiden::Ansicht, fehlertext, mit_einfuegen, SCHMAL};
use eframe::egui::{self, Align, Layout, RichText};
use egui_extras::{Column, TableBuilder};
use sc_abgleich::ids::{self, Problem, Sorte};
use sc_abgleich::plan::{Arten, Schreibplan};
use sc_abgleich::sheet::{pruefe_adresse, skript, Zugang};
use std::path::Path;

#[derive(Clone, Copy, PartialEq)]
enum Umfang {
    Markiert,
    Geaendert,
    Alle,
}
pub enum Aktion {
    Probe(Zugang),
    Schreiben(Zugang, Box<Schreibplan>),
}
pub struct SheetAnsicht {
    zugang: Zugang,
    dauerhaft: bool,
    kopiert: bool,
    probleme: Vec<Problem>,
    anpassen: bool,
    arten: Arten,
    umfang: Umfang,
    plan: Option<Schreibplan>,
    vorschau: Vec<[String; 5]>,
    fehler: Option<String>,
    bestaetigen: bool,
    veraltet: bool,
    pub meldung: Option<String>,
}
impl SheetAnsicht {
    pub fn neu() -> Self {
        Self {
            zugang: Zugang::default(), dauerhaft: true, kopiert: false, probleme: vec![], anpassen: true, arten: Arten::default(), umfang: Umfang::Alle,
            plan: None, vorschau: vec![], fehler: None, bestaetigen: false, veraltet: true, meldung: None,
        }
    }
    /// Beim Wechsel in diesen Bereich und nach einem neuen Abgleich
    pub fn oeffne(&mut self, ansicht: Option<&Ansicht>, tabelle: Option<&str>, ordner: &Path) {
        if let Some(t) = tabelle.filter(|t| *t != self.zugang.tabelle) {
            self.zugang = Zugang::lade(ordner, t);
            self.kopiert = false;
        }
        self.probleme = ansicht.map(|a| ids::pruefe(&a.stand.liste)).unwrap_or_default();
        if let Some(a) = ansicht {
            self.umfang = match (a.markiert().len(), a.stand.eintraege.iter().any(|e| e.geaendert())) {
                (1.., _) => Umfang::Markiert,
                (_, true) => Umfang::Geaendert,
                _ => Umfang::Alle,
            };
        }
        self.veraltet = true;
        self.bestaetigen = false;
    }
    fn plane(&mut self, a: &Ansicht) {
        self.veraltet = false;
        self.bestaetigen = false;
        let nur = |i: usize| match self.umfang {
            Umfang::Markiert => a.markiert().contains(&i),
            Umfang::Geaendert => a.stand.eintraege[i].geaendert(),
            Umfang::Alle => true,
        };
        match Schreibplan::baue(&a.stand, nur, self.arten, self.anpassen.then_some(&self.probleme[..])) {
            Ok(p) => {
                self.vorschau = p.vorschau();
                self.plan = Some(p);
                self.fehler = None;
            }
            Err(e) => {
                self.plan = None;
                self.vorschau.clear();
                self.fehler = Some(format!("{e:#}"));
            }
        }
    }

    pub fn zeige(&mut self, ui: &mut egui::Ui, ansicht: Option<&Ansicht>, link: Option<&str>, frei: bool, ordner: &Path) -> Option<Aktion> {
        let Some(link) = link else {
            ui.label("Schreiben geht nur, wenn oben ein Google Sheet eingetragen ist, nicht mit einer Excel-Datei.");
            return None;
        };
        let mut aktion = None;
        let eingerichtet = pruefe_adresse(&self.zugang.adresse).is_ok() && !self.zugang.schluessel.is_empty();
        let titel = if eingerichtet { "Einrichtung" } else { "Einrichtung (einmalig nötig)" };
        egui::CollapsingHeader::new(titel).id_salt("einrichtung").default_open(!eingerichtet).show(ui, |ui| {
            ui.add_enabled_ui(frei, |ui| aktion = self.einrichtung(ui, link, ordner));
        });
        if let Some(m) = &self.meldung {
            ui.strong(m);
        }
        let Some(a) = ansicht else {
            ui.add_space(SCHMAL);
            ui.label("Starte zuerst unter „Fehlende Items“ den Abgleich. Danach siehst du hier, was ins Google Sheet geschrieben wird.");
            return aktion;
        };
        self.id_pruefung(ui);
        ui.add_space(2.0);
        ui.horizontal_wrapped(|ui| {
            ui.label("Einträge:");
            let geaendert = a.stand.eintraege.iter().filter(|e| e.geaendert()).count();
            for (u, t, n) in [(Umfang::Markiert, "nur markierte", a.markiert().len()), (Umfang::Geaendert, "nur von dir entschiedene", geaendert), (Umfang::Alle, "alle Vorschläge", a.stand.eintraege.len())] {
                self.veraltet |= ui.add_enabled_ui(n > 0, |ui| ui.radio_value(&mut self.umfang, u, format!("{t} ({n})")).changed()).inner;
            }
        });
        ui.horizontal_wrapped(|ui| {
            ui.label("Davon schreiben:");
            for (b, t) in [(&mut self.arten.produkte, "neue Produkte"), (&mut self.arten.varianten, "neue Varianten"), (&mut self.arten.namen, "angepasste Namen"), (&mut self.arten.ignore, "Ignore-Einträge")] {
                self.veraltet |= ui.checkbox(b, t).changed();
            }
        });
        if self.veraltet {
            self.plane(a);
        }
        fehlertext(ui, &self.fehler);
        if let Some(p) = &self.plan {
            let (zellen, zeilen) = p.anzahl();
            ui.horizontal(|ui| {
                if p.leer() {
                    ui.label("Mit dieser Auswahl gibt es nichts zu schreiben.");
                } else if self.bestaetigen {
                    ui.strong(format!("{zellen} Zellen ändern und {zeilen} Zeilen einfügen?"));
                    if ui.button("Ja, ins Google Sheet schreiben").clicked() {
                        aktion = Some(Aktion::Schreiben(self.zugang.clone(), Box::new(p.clone())));
                        self.bestaetigen = false;
                    }
                    if ui.button("Abbrechen").clicked() {
                        self.bestaetigen = false;
                    }
                } else {
                    let knopf = ui.add_enabled(frei && eingerichtet, egui::Button::new(RichText::new("Ins Google Sheet schreiben …").strong()));
                    if knopf.on_disabled_hover_text("Bitte erst die Einrichtung abschließen").clicked() {
                        self.bestaetigen = true;
                    }
                    ui.label(format!("{zellen} geänderte Zellen, {zeilen} neue Zeilen"));
                }
            });
        }
        ui.add_space(4.0);
        self.tabelle(ui);
        aktion
    }
    fn einrichtung(&mut self, ui: &mut egui::Ui, link: &str, ordner: &Path) -> Option<Aktion> {
        let mut aktion = None;
        ui.horizontal(|ui| {
            ui.label("1.");
            if ui.button("Skript kopieren").clicked() {
                match self.zugang.erzeuge_schluessel() {
                    Ok(d) => {
                        self.dauerhaft = d;
                        self.kopiert = true;
                        ui.ctx().copy_text(skript(&self.zugang.tabelle, &self.zugang.schluessel));
                    }
                    Err(e) => self.fehler = Some(format!("{e:#}")),
                }
            }
            if self.kopiert {
                ui.label("Kopiert.");
            }
            ui.label("Dann dein Sheet öffnen:");
            if ui.button("Google Sheet öffnen").clicked() {
                ui.ctx().open_url(egui::OpenUrl::new_tab(link));
            }
        });
        if !self.dauerhaft {
            ui.colored_label(ui.visuals().warn_fg_color, "Der Schlüssel lässt sich hier nicht speichern und gilt nur, bis du das Programm schließt.");
        }
        ui.label("2. Im Sheet: Erweiterungen > Apps Script. Den vorhandenen Text löschen, das Skript einfügen und speichern.");
        ui.label("3. Oben rechts: Bereitstellen > Neue Bereitstellung > Zahnrad > Web-App. Ausführen als „Ich“, Zugriff „Jeder“, dann „Bereitstellen“.");
        ui.label("4. Zugriff erlauben. Google warnt vor einer nicht überprüften App, das ist dein eigenes Skript: „Erweitert“ > „… öffnen“.");
        ui.horizontal(|ui| {
            ui.label("5. Web-App-URL hier einfügen:");
            let hoehe = ui.spacing().interact_size.y;
            let feld = egui::TextEdit::singleline(&mut self.zugang.adresse).hint_text("https://script.google.com/macros/s/…/exec");
            if mit_einfuegen(ui.add_sized([470.0, hoehe], feld)).changed() {
                self.zugang.merke_adresse(ordner);
                self.meldung = None;
            }
            if ui.button("Verbindung prüfen").clicked() {
                self.meldung = None;
                aktion = Some(Aktion::Probe(self.zugang.clone()));
            }
        });
        ui.weak("„Jeder“ heißt: Die Adresse ist ohne Anmeldung erreichbar. Das Skript nimmt aber nur Änderungen mit deinem geheimen Schlüssel an. Gib Skript und Adresse nicht weiter.");
        aktion
    }
    fn id_pruefung(&mut self, ui: &mut egui::Ui) {
        if self.probleme.is_empty() {
            ui.label("External IDs geprüft: keine doppelt, keine fehlt.");
            return;
        }
        let loesbar = self.probleme.iter().filter(|p| p.sorte != Sorte::Verweis).count();
        let titel = RichText::new(format!("External IDs: {} Auffälligkeiten", self.probleme.len())).color(ui.visuals().warn_fg_color);
        let mut neu = false;
        egui::CollapsingHeader::new(titel).id_salt("ids").default_open(true).show(ui, |ui| {
            egui::ScrollArea::vertical().max_height(130.0).id_salt("id-liste").auto_shrink([false, true]).show(ui, |ui| {
                for p in &mut self.probleme {
                    ui.horizontal_wrapped(|ui| {
                        if p.sorte == Sorte::Doppelt {
                            ui.label(format!("{} ist doppelt. Behalten darf sie:", p.id));
                            for (i, s) in p.stellen.iter().enumerate() {
                                neu |= ui.radio_value(&mut p.behaelt, i, format!("{} (Zeile {})", s.name, s.zeile)).changed();
                            }
                        } else {
                            let s = &p.stellen[0];
                            let selbst = if p.sorte == Sorte::Verweis { ". Bitte selbst klären" } else { "" };
                            ui.label(format!("{} ({}, Zeile {}){selbst}", p.text, s.blatt, s.zeile));
                        }
                    });
                }
            });
        });
        if loesbar > 0 {
            neu |= ui.checkbox(&mut self.anpassen, format!("IDs automatisch anpassen ({loesbar})")).on_hover_text("Doppelte und fehlende External IDs bekommen eine freie Nummer, Verweise darauf ziehen mit um.").changed();
        }
        self.veraltet |= neu;
    }
    fn tabelle(&self, ui: &mut egui::Ui) {
        if self.vorschau.is_empty() {
            return;
        }
        let breite = ui.available_width();
        TableBuilder::new(ui)
            .id_salt("vorschau")
            .striped(true)
            .auto_shrink(false)
            .cell_layout(Layout::left_to_right(Align::Center))
            .column(Column::initial(150.0).at_least(80.0).clip(true).resizable(true))
            .column(Column::initial(80.0).at_least(50.0).clip(true).resizable(true))
            .column(Column::initial(breite * 0.32).at_least(100.0).clip(true).resizable(true))
            .column(Column::initial(breite * 0.18).at_least(80.0).clip(true).resizable(true))
            .column(Column::remainder().clip(true))
            .header(22.0, |mut h| {
                for k in ["Blatt", "Zeile", "Änderung", "Bisher", "Neu"] {
                    h.col(|ui| {
                        ui.strong(k);
                    });
                }
            })
            .body(|b| {
                b.rows(20.0, self.vorschau.len(), |mut z| {
                    for t in &self.vorschau[z.index()] {
                        z.col(|ui| {
                            ui.add(egui::Label::new(t.replace('\n', " ")).truncate());
                        });
                    }
                });
            });
    }
}
