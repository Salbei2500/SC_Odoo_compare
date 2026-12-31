//! Bereich "Abgleich mit Odoo": Zugang, Optionen und Tabelle der Abweichungen.
use super::{mit_einfuegen, suchworte};
use eframe::egui::{self, Align, Layout, RichText};
use egui_extras::{Column, TableBuilder};
use sc_abgleich::namen::glatt;
use sc_abgleich::odoo::{adresse, Zugang};
use sc_abgleich::odoo_abgleich::{Abweichung, Art, OdooErgebnis, Optionen, Soll};
use sc_abgleich::odoo_schreiben::Bericht;
use sc_abgleich::schluessel;
use serde_json::{json, Value};
use std::collections::BTreeSet;
use std::path::Path;

pub struct OdooAnsicht {
    pub zugang: Zugang,
    pub merken: bool,
    pub mit_spiel: bool,
    /// von den neuen Eintraegen nur die, die der Benutzer bestaetigt hat
    pub nur_bestaetigte: bool,
    pub optionen: Optionen,
    pub ergebnis: Option<OdooErgebnis>,
    /// Womit verglichen wurde, zum Schreiben und erneuten Vergleichen
    pub soll: Option<Soll>,
    schreibbar: Vec<bool>,
    auswahl: BTreeSet<usize>,
    /// Auswahl samt Voraussetzungen, solange die Rueckfrage offen ist
    bestaetigen: Option<usize>,
    bericht: Option<Bericht>,
    suchtext: Vec<String>,
    art: Option<Art>,
    suche: String,
}
const DATEI: &str = "odoo.json";

impl OdooAnsicht {
    pub fn neu(ordner: &Path) -> Self {
        let v: Value = std::fs::read_to_string(ordner.join(DATEI)).ok().and_then(|t| serde_json::from_str(&t).ok()).unwrap_or_default();
        let t = |k: &str| v[k].as_str().unwrap_or("").to_owned();
        let mut zugang = Zugang { url: t("adresse"), datenbank: t("datenbank"), benutzer: t("benutzer"), schluessel: String::new() };
        let gemerkt = adresse(&zugang.url).ok().and_then(|u| schluessel::lies(&u));
        let merken = gemerkt.is_some();
        zugang.schluessel = gemerkt.unwrap_or_default();
        Self { zugang, merken, mit_spiel: true, nur_bestaetigte: true, optionen: Optionen::default(), ergebnis: None, soll: None, schreibbar: vec![], auswahl: BTreeSet::new(), bestaetigen: None, bericht: None, suchtext: vec![], art: None, suche: String::new() }
    }
    /// Adresse, Datenbank und Benutzer merken. Der Schluessel kommt nie in diese Datei.
    pub fn merke(&self, ordner: &Path) {
        let z = &self.zugang;
        let _ = std::fs::create_dir_all(ordner);
        let _ = std::fs::write(ordner.join(DATEI), json!({ "adresse": z.url, "datenbank": z.datenbank, "benutzer": z.benutzer }).to_string());
        if let Ok(u) = adresse(&z.url) {
            if self.merken {
                schluessel::merke(&u, z.schluessel.trim());
            } else {
                schluessel::vergiss(&u);
            }
        }
    }
    pub fn setze(&mut self, e: OdooErgebnis, soll: Soll, bericht: Option<Bericht>) {
        self.schreibbar = e.schreibbare();
        self.auswahl.clear();
        self.bestaetigen = None;
        self.soll = Some(soll);
        self.bericht = bericht;
        self.suchtext = e.abweichungen.iter().map(|a| glatt(&format!("{} {} {} {} {}", a.name, a.id, a.bereich, a.liste, a.odoo))).collect();
        self.ergebnis = Some(e);
        self.art = None;
    }
    /// Eingabefelder
    /// neue: (bestaetigte, alle) neuen Eintraege aus dem Spielvergleich, None ohne Vergleich
    pub fn eingabe(&mut self, ui: &mut egui::Ui, neue: Option<(usize, usize)>) {
        let spiel_da = neue.is_some();
        let mut neu = false;
        egui::Grid::new("zugang").num_columns(4).show(ui, |ui| {
            let mut feld = |ui: &mut egui::Ui, name: &str, text: &mut String, hinweis: &str, geheim: bool| {
                ui.label(name);
                let hoehe = ui.spacing().interact_size.y;
                neu |= mit_einfuegen(ui.add_sized([290.0, hoehe], egui::TextEdit::singleline(text).hint_text(hinweis).password(geheim))).changed();
            };
            feld(ui, "Odoo-Adresse", &mut self.zugang.url, "https://firma.odoo.com", false);
            feld(ui, "API-Schlüssel", &mut self.zugang.schluessel, "", true);
            ui.end_row();
            feld(ui, "Datenbank", &mut self.zugang.datenbank, "meist leer lassen", false);
            feld(ui, "Benutzer", &mut self.zugang.benutzer, "nur bis Odoo 18", false);
            ui.end_row();
        });
        if neu {
            self.ergebnis = None;
        }
        ui.horizontal_wrapped(|ui| {
            if schluessel::MOEGLICH {
                ui.checkbox(&mut self.merken, "API-Schlüssel merken").on_hover_text("Er liegt dann geschützt in der Windows-Anmeldeinformationsverwaltung.");
            }
            let mut mit = self.mit_spiel && spiel_da;
            let k = ui.add_enabled(spiel_da, egui::Checkbox::new(&mut mit, "Neue Einträge aus „Fehlende Items“ mit prüfen"));
            if k.on_disabled_hover_text("Erst unter „Fehlende Items“ den Abgleich starten").changed() {
                self.mit_spiel = mit;
                self.ergebnis = None;
            }
            if let Some((n, von)) = neue.filter(|_| self.mit_spiel) {
                if ui.checkbox(&mut self.nur_bestaetigte, format!("davon nur bestätigte ({n} von {von})")).changed() {
                    self.ergebnis = None;
                }
            }
            let e = ui.checkbox(&mut self.optionen.einstellungen, "Auch Preis, Veröffentlichung und Bestandsverfolgung");
            if e.on_hover_text("In deiner Liste steht überall Preis 0. Nur anhaken, wenn die Werte aus der Liste gelten sollen.").changed() {
                self.ergebnis = None;
            }
        });
        ui.weak("Den Schlüssel erzeugst du in Odoo in deinem Profil unter „Sicherheit“. Der Vergleich liest nur. Geschrieben wird erst, wenn du es unten bestätigst.");
    }
    /// Rueckgabe: diese Abweichungen in Odoo schreiben
    pub fn zeige(&mut self, ui: &mut egui::Ui, laeuft: bool) -> Option<Vec<Abweichung>> {
        let mut auftrag = None;
        let Some(e) = &self.ergebnis else {
            ui.centered_and_justified(|ui| {
                ui.weak(if laeuft { "Der Vergleich läuft." } else { "Hier erscheint, was in Odoo fehlt oder falsch ist." });
            });
            return None;
        };
        ui.label(format!("Odoo {}: {} Produkte. Deine Liste{}: {} Produkte.", e.version, e.produkte_odoo, if e.mit_spielabgleich { " samt neuen Einträgen" } else { "" }, e.produkte_liste));
        if e.archiviert > 0 {
            ui.weak(format!("{} Einträge deiner Liste sind in Odoo archiviert und werden übergangen.", e.archiviert));
        }
        for w in &e.warnungen {
            ui.colored_label(ui.visuals().warn_fg_color, w);
        }
        if let Some(b) = &self.bericht {
            zeige_bericht(ui, b);
        }
        if e.abweichungen.is_empty() {
            ui.add_space(8.0);
            ui.strong("Keine Unterschiede. Odoo stimmt mit deiner Liste überein.");
            return None;
        }
        ui.add_space(4.0);
        ui.horizontal(|ui| {
            ui.selectable_value(&mut self.art, None, format!("Alle ({})", e.abweichungen.len()));
            for a in Art::ALLE {
                ui.selectable_value(&mut self.art, Some(a), format!("{} ({})", a.name(), e.anzahl(a)));
            }
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                ui.add(egui::TextEdit::singleline(&mut self.suche).hint_text("Suchen").desired_width(200.0));
            });
        });
        ui.weak(match self.art {
            None => "Die Excel enthält nur diese Abweichungen.",
            Some(Art::Fehlt) => "Steht in deiner Liste, aber nicht in Odoo. Ankreuzen und in Odoo schreiben oder die Excel importieren.",
            Some(Art::Falsch) => "Steht in Odoo anders als in deiner Liste. Ankreuzen und in Odoo schreiben oder die Excel importieren.",
            Some(Art::VonHand) => "Lässt sich nicht sicher automatisch beheben. Der Hinweis sagt, was zu tun ist.",
            Some(Art::NurOdoo) => "Steht in Odoo, aber nicht in deiner Liste. Das Programm ändert daran nichts.",
        });
        let worte = suchworte(&self.suche);
        let zeilen: Vec<usize> = (0..e.abweichungen.len()).filter(|i| self.art.is_none_or(|a| e.abweichungen[*i].art == a) && worte.iter().all(|w| self.suchtext[*i].contains(w))).collect();
        if zeilen.is_empty() {
            ui.label("Keine Treffer.");
            return None;
        }
        ui.horizontal(|ui| {
            let moeglich: Vec<usize> = zeilen.iter().copied().filter(|i| self.schreibbar[*i]).collect();
            if ui.add_enabled(!laeuft && !moeglich.is_empty(), egui::Button::new(format!("Alle {} ankreuzen", moeglich.len()))).clicked() {
                self.auswahl.extend(moeglich);
                self.bestaetigen = None;
            }
            if self.auswahl.is_empty() {
                ui.weak("Kreuze an, was in Odoo geschrieben werden soll.");
            } else if let Some(alle) = self.bestaetigen {
                let dazu = alle.saturating_sub(self.auswahl.len());
                let dazu = if dazu > 0 { format!(" (und {dazu} dafür nötige)") } else { String::new() };
                ui.strong(format!("{} Änderungen{dazu} in {} schreiben?", self.auswahl.len(), adresse(&self.zugang.url).unwrap_or_default().trim_start_matches("https://")));
                if ui.add_enabled(!laeuft, egui::Button::new("Ja, in Odoo schreiben")).on_hover_text("Lässt sich nicht automatisch rückgängig machen").clicked() {
                    auftrag = Some(self.auswahl.iter().map(|i| e.abweichungen[*i].clone()).collect());
                    self.bestaetigen = None;
                }
                if ui.button("Abbrechen").clicked() {
                    self.bestaetigen = None;
                }
            } else {
                if ui.button("Auswahl leeren").clicked() {
                    self.auswahl.clear();
                }
                if ui.add_enabled(!laeuft, egui::Button::new(RichText::new(format!("In Odoo schreiben ({}) …", self.auswahl.len())).strong())).clicked() {
                    self.bestaetigen = Some(e.mit_voraussetzungen(&self.auswahl).len());
                }
            }
        });
        ui.add_space(2.0);
        let breite = ui.available_width();
        TableBuilder::new(ui)
            .id_salt("abweichungen")
            .striped(true)
            .auto_shrink(false)
            .cell_layout(Layout::left_to_right(Align::Center))
            .column(Column::exact(24.0))
            .column(Column::initial(110.0).at_least(70.0).clip(true).resizable(true))
            .column(Column::initial(breite * 0.22).at_least(100.0).clip(true).resizable(true))
            .column(Column::initial(breite * 0.10).at_least(70.0).clip(true).resizable(true))
            .column(Column::initial(breite * 0.15).at_least(70.0).clip(true).resizable(true))
            .column(Column::initial(breite * 0.15).at_least(70.0).clip(true).resizable(true))
            .column(Column::remainder().clip(true))
            .header(22.0, |mut h| {
                for k in ["", "Art", "Name", "Feld", "In deiner Liste", "In Odoo", "Hinweis"] {
                    h.col(|ui| {
                        ui.strong(k);
                    });
                }
            })
            .body(|b| {
                b.rows(20.0, zeilen.len(), |mut z| {
                    let nr = zeilen[z.index()];
                    let a = &e.abweichungen[nr];
                    z.col(|ui| {
                        if self.schreibbar[nr] {
                            let mut an = self.auswahl.contains(&nr);
                            if ui.add_enabled(!laeuft, egui::Checkbox::new(&mut an, "")).changed() {
                                self.bestaetigen = None;
                                if an {
                                    self.auswahl.insert(nr);
                                } else {
                                    self.auswahl.remove(&nr);
                                }
                            }
                        }
                    });
                    let feld = a.feld.rsplit(" / ").next().unwrap_or("");
                    let feld = if feld.is_empty() { a.bereich } else { feld };
                    for (i, t) in [a.art.name(), &a.name, feld, &a.liste, &a.odoo, &a.hinweis].into_iter().enumerate() {
                        z.col(|ui| {
                            // truncate zeigt den vollen Text beim Darueberfahren
                            let r = ui.add(egui::Label::new(RichText::new(t.replace('\n', " "))).truncate());
                            if i == 1 && !a.id.is_empty() {
                                r.on_hover_text(&a.id);
                            }
                        });
                    }
                });
            });
        auftrag
    }
}
fn zeige_bericht(ui: &mut egui::Ui, b: &Bericht) {
    let mut t = format!("In Odoo geschrieben: {} Datensätze.", b.geschrieben);
    if b.uebersprungen > 0 {
        t += &format!(" {} übersprungen, weil sich Odoo inzwischen geändert hat.", b.uebersprungen);
    }
    ui.strong(t);
    if let Some(a) = &b.abbruch {
        ui.colored_label(ui.visuals().error_fg_color, format!("Vorzeitig beendet: {a}. Die Tabelle zeigt, was noch fehlt."));
    }
    if !b.fehler.is_empty() {
        let titel = RichText::new(format!("Nicht geschrieben ({})", b.fehler.len())).color(ui.visuals().error_fg_color);
        egui::CollapsingHeader::new(titel).id_salt("schreibfehler").default_open(true).show(ui, |ui| {
            egui::ScrollArea::vertical().max_height(90.0).id_salt("schreibfehler-liste").auto_shrink([false, true]).show(ui, |ui| {
                for (n, f) in &b.fehler {
                    ui.label(format!("{n}: {f}"));
                }
            });
        });
    }
}
