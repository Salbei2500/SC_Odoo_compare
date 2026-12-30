//! Bereich "Abgleich mit Odoo": Zugang, Optionen und Tabelle der Abweichungen.
use super::{mit_einfuegen, suchworte};
use eframe::egui::{self, Align, Layout, RichText};
use egui_extras::{Column, TableBuilder};
use sc_abgleich::namen::glatt;
use sc_abgleich::odoo::{adresse, Zugang};
use sc_abgleich::odoo_abgleich::{Art, OdooErgebnis, Optionen};
use sc_abgleich::schluessel;
use serde_json::{json, Value};
use std::path::Path;

pub struct OdooAnsicht {
    pub zugang: Zugang,
    pub merken: bool,
    pub mit_spiel: bool,
    pub optionen: Optionen,
    pub ergebnis: Option<OdooErgebnis>,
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
        Self { zugang, merken, mit_spiel: true, optionen: Optionen::default(), ergebnis: None, suchtext: vec![], art: None, suche: String::new() }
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
    pub fn setze(&mut self, e: OdooErgebnis) {
        self.suchtext = e.abweichungen.iter().map(|a| glatt(&format!("{} {} {} {} {}", a.name, a.id, a.bereich, a.liste, a.odoo))).collect();
        self.ergebnis = Some(e);
        self.art = None;
    }
    /// Eingabefelder
    pub fn eingabe(&mut self, ui: &mut egui::Ui, spiel_da: bool) {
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
            let e = ui.checkbox(&mut self.optionen.einstellungen, "Auch Preis, Veröffentlichung und Bestandsverfolgung");
            if e.on_hover_text("In deiner Liste steht überall Preis 0. Nur anhaken, wenn die Werte aus der Liste gelten sollen.").changed() {
                self.ergebnis = None;
            }
        });
        ui.weak("Den Schlüssel erzeugst du in Odoo in deinem Profil unter „Sicherheit“. Das Programm liest nur, es ändert nichts in Odoo.");
    }
    pub fn zeige(&mut self, ui: &mut egui::Ui, laeuft: bool) {
        let Some(e) = &self.ergebnis else {
            ui.centered_and_justified(|ui| {
                ui.weak(if laeuft { "Der Vergleich läuft." } else { "Hier erscheint, was in Odoo fehlt oder falsch ist." });
            });
            return;
        };
        ui.label(format!("Odoo {}: {} Produkte. Deine Liste{}: {} Produkte.", e.version, e.produkte_odoo, if e.mit_spielabgleich { " samt neuen Einträgen" } else { "" }, e.produkte_liste));
        for w in &e.warnungen {
            ui.colored_label(ui.visuals().warn_fg_color, w);
        }
        if e.abweichungen.is_empty() {
            ui.add_space(8.0);
            ui.strong("Keine Unterschiede. Odoo stimmt mit deiner Liste überein.");
            return;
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
            Some(Art::Fehlt) => "Steht in deiner Liste, aber nicht in Odoo. Die Zeilen stehen fertig zum Import in der Excel.",
            Some(Art::Falsch) => "Steht in Odoo anders als in deiner Liste. Der Import der Excel korrigiert es.",
            Some(Art::VonHand) => "Lässt sich nicht sicher importieren. Der Hinweis sagt, was zu tun ist.",
            Some(Art::NurOdoo) => "Steht in Odoo, aber nicht in deiner Liste. Der Import ändert daran nichts.",
        });
        let worte = suchworte(&self.suche);
        let zeilen: Vec<usize> = (0..e.abweichungen.len()).filter(|i| self.art.is_none_or(|a| e.abweichungen[*i].art == a) && worte.iter().all(|w| self.suchtext[*i].contains(w))).collect();
        if zeilen.is_empty() {
            ui.label("Keine Treffer.");
            return;
        }
        let breite = ui.available_width();
        TableBuilder::new(ui)
            .id_salt("abweichungen")
            .striped(true)
            .auto_shrink(false)
            .cell_layout(Layout::left_to_right(Align::Center))
            .column(Column::initial(110.0).at_least(70.0).clip(true).resizable(true))
            .column(Column::initial(breite * 0.24).at_least(100.0).clip(true).resizable(true))
            .column(Column::initial(breite * 0.10).at_least(70.0).clip(true).resizable(true))
            .column(Column::initial(breite * 0.15).at_least(70.0).clip(true).resizable(true))
            .column(Column::initial(breite * 0.15).at_least(70.0).clip(true).resizable(true))
            .column(Column::remainder().clip(true))
            .header(22.0, |mut h| {
                for k in ["Art", "Name", "Feld", "In deiner Liste", "In Odoo", "Hinweis"] {
                    h.col(|ui| {
                        ui.strong(k);
                    });
                }
            })
            .body(|b| {
                b.rows(20.0, zeilen.len(), |mut z| {
                    let a = &e.abweichungen[zeilen[z.index()]];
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
    }
}
