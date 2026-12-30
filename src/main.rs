#![windows_subsystem = "windows"]

use calamine::Data;
use eframe::egui::{self, Align, Color32, Layout, RichText};
use egui_extras::{Column, TableBuilder};
use sc_abgleich::{ausgabe::Ergebnis, daten, google, liste::text, namen::glatt, Herkunft};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{channel, Receiver};

fn main() -> eframe::Result {
    let optionen = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default().with_inner_size([1100.0, 720.0]).with_min_inner_size([760.0, 480.0]).with_drag_and_drop(true),
        ..Default::default()
    };
    // Die Liste darf auch auf das Programmsymbol gezogen werden
    let start = std::env::args_os().nth(1).map(PathBuf::from);
    eframe::run_native("Star-Citizen-Abgleich", optionen, Box::new(|cc| Ok(Box::new(App::neu(cc, start)))))
}

enum Nachricht {
    Status(String),
    Fertig(Result<Box<Ansicht>, String>),
}
#[derive(Clone, Copy, PartialEq)]
enum Reiter {
    Neu,
    Varianten,
    Pruefen,
    Erkannt,
}
/// Ergebnis samt vorbereiteter Tabellenzeilen
struct Ansicht {
    ergebnis: Ergebnis,
    tabellen: [Vec<Tabellenzeile>; 4],
}
struct Tabellenzeile {
    spalten: Vec<String>,
    suche: String,
}
impl Tabellenzeile {
    fn neu(spalten: Vec<String>) -> Self {
        Self { suche: glatt(&spalten.join(" ")), spalten }
    }
}
struct App {
    /// true: Google Sheet, false: Excel-Datei
    aus_google: bool,
    link: String,
    datei: Option<PathBuf>,
    ordner: PathBuf,
    neu_laden: bool,
    laeuft: Option<Receiver<Nachricht>>,
    status: String,
    fehler: Option<String>,
    ansicht: Option<Box<Ansicht>>,
    gespeichert: Option<PathBuf>,
    reiter: Reiter,
    filter: String,
}

impl Ansicht {
    fn neu(e: Ergebnis) -> Self {
        let varianten = |z: &[Data], trenner: &str| -> (usize, String) {
            let v: Vec<_> = text(&z[13]).split(',').filter_map(|id| e.neue_werte.get(id).cloned()).collect();
            (v.len(), v.join(trenner))
        };
        let neu = e.produkte.iter().map(|z| {
            let (_, v) = varianten(z, ", ");
            let v = if text(&z[12]) == "Quality" { "Qualitätsstufen wie bisher".into() } else { v };
            Tabellenzeile::neu(vec![text(&z[0]), text(&z[2]), text(&z[1]), v])
        });
        let ergaenzt = e.ergaenzungen.iter().map(|z| {
            let (_, v) = varianten(z, ", ");
            Tabellenzeile::neu(vec![text(&z[0]).replace("\\n", ""), text(&z[2]), text(&z[1]), v])
        });
        let pruefen = e.pruefen.iter().map(|z| Tabellenzeile::neu(vec![z[0].clone(), z[1].clone(), z[2].clone(), z[4].clone()]));
        let erkannt = e.erkannt.iter().map(|z| Tabellenzeile::neu(vec![z[0].clone(), z[1].clone(), z[2].clone(), z[3].clone()]));
        let tabellen = [neu.collect(), ergaenzt.collect(), pruefen.collect(), erkannt.collect()];
        Self { ergebnis: e, tabellen }
    }
}

impl App {
    fn neu(cc: &eframe::CreationContext<'_>, start: Option<PathBuf>) -> Self {
        cc.egui_ctx.set_zoom_factor(1.1);
        cc.egui_ctx.all_styles_mut(|s| {
            s.visuals.weak_text_color = Some(Color32::from_gray(if s.visuals.dark_mode { 165 } else { 90 }));
            s.visuals.widgets.noninteractive.fg_stroke.color = Color32::from_gray(if s.visuals.dark_mode { 215 } else { 40 });
        });
        let ordner = daten::standardordner();
        let mut app = Self {
            aus_google: true, link: google::letzter_link(&ordner), datei: None, neu_laden: false, ordner, laeuft: None, status: String::new(), fehler: None,
            ansicht: None, gespeichert: None, reiter: Reiter::Neu, filter: String::new(),
        };
        if let Some(p) = start {
            app.waehle(p);
        }
        app
    }
    fn waehle(&mut self, p: PathBuf) {
        let ok = p.extension().is_some_and(|e| ["xlsx", "xlsm", "ods"].iter().any(|x| e.eq_ignore_ascii_case(x)));
        self.fehler = (!ok).then(|| format!("{} ist keine Excel-Datei (.xlsx).", dateiname(&p)));
        if ok {
            self.datei = Some(p);
            self.aus_google = false;
            self.verwerfe();
        }
    }
    /// Andere Liste gewaehlt: das alte Ergebnis gilt nicht mehr
    fn verwerfe(&mut self) {
        self.ansicht = None;
        self.gespeichert = None;
        self.fehler = None;
    }
    fn starte(&mut self, ctx: &egui::Context) {
        let herkunft = if self.aus_google {
            if let Err(e) = google::kennung(&self.link) {
                self.fehler = Some(format!("{e:#}."));
                return;
            }
            google::merke_link(&self.ordner, &self.link);
            Herkunft::Google(self.link.clone())
        } else {
            let Some(p) = self.datei.clone() else { return };
            Herkunft::Datei(p)
        };
        let (tx, rx) = channel();
        let (ordner, neu, ctx) = (self.ordner.clone(), self.neu_laden, ctx.clone());
        self.laeuft = Some(rx);
        self.verwerfe();
        self.status = "Starte …".into();
        std::thread::spawn(move || {
            let melde = |t: String| {
                let _ = tx.send(Nachricht::Status(t));
                ctx.request_repaint();
            };
            let r = sc_abgleich::vergleiche(&herkunft, &ordner, neu, &melde);
            let _ = tx.send(Nachricht::Fertig(r.map(|e| Box::new(Ansicht::neu(e))).map_err(|e| format!("{e:#}"))));
            ctx.request_repaint();
        });
    }
    fn empfange(&mut self) {
        let Some(rx) = &self.laeuft else { return };
        loop {
            match rx.try_recv() {
                Ok(Nachricht::Status(t)) => self.status = t,
                Ok(Nachricht::Fertig(r)) => {
                    self.laeuft = None;
                    match r {
                        Ok(a) => {
                            self.ansicht = Some(a);
                            self.neu_laden = false;
                        }
                        Err(e) => self.fehler = Some(e),
                    }
                    return;
                }
                Err(std::sync::mpsc::TryRecvError::Empty) => return,
                Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                    self.laeuft = None;
                    self.fehler = Some("Der Abgleich ist unerwartet abgebrochen.".into());
                    return;
                }
            }
        }
    }
    fn speichere(&mut self) {
        let Some(a) = &self.ansicht else { return };
        let mut dialog = rfd::FileDialog::new().add_filter("Excel", &["xlsx"]).set_file_name("Fehlende_Items.xlsx");
        if let Some(o) = self.datei.as_deref().filter(|_| !self.aus_google).and_then(Path::parent) {
            dialog = dialog.set_directory(o);
        }
        let Some(mut ziel) = dialog.save_file() else { return };
        if ziel.extension().is_none() {
            ziel.set_extension("xlsx");
        }
        if self.datei.as_ref() == Some(&ziel) {
            self.fehler = Some("Das ist deine Ausgangsliste. Bitte einen anderen Namen wählen, damit sie nicht überschrieben wird.".into());
            return;
        }
        match a.ergebnis.speichere(&ziel) {
            Ok(()) => {
                self.gespeichert = Some(ziel);
                self.fehler = None;
            }
            Err(e) => self.fehler = Some(format!("{e:#}")),
        }
    }

    fn eingabe(&mut self, ui: &mut egui::Ui) {
        let frei = self.laeuft.is_none();
        ui.add_space(8.0);
        ui.add_enabled_ui(frei, |ui| {
            ui.horizontal(|ui| {
                ui.label("Vergleichen mit:");
                let mut geaendert = ui.radio_value(&mut self.aus_google, true, "Google Sheet").changed();
                geaendert |= ui.radio_value(&mut self.aus_google, false, "Excel-Datei").changed();
                if geaendert {
                    self.verwerfe();
                }
            });
            ui.horizontal(|ui| {
                if self.aus_google {
                    let feld = egui::TextEdit::singleline(&mut self.link).hint_text("Link zum Google Sheet");
                    let platz = ui.available_width() - 260.0;
                    if ui.add(feld.desired_width(platz.max(200.0))).changed() {
                        self.verwerfe();
                    }
                    if ui.button("Im Browser öffnen").clicked() {
                        match google::kennung(&self.link) {
                            Ok(id) => ui.ctx().open_url(egui::OpenUrl::new_tab(format!("https://docs.google.com/spreadsheets/d/{id}/edit"))),
                            Err(e) => self.fehler = Some(format!("{e:#}.")),
                        }
                    }
                    if !google::STANDARD.is_empty() && self.link != google::STANDARD && ui.button("Zurücksetzen").on_hover_text("Wieder die voreingestellte Liste nehmen").clicked() {
                        self.link = google::STANDARD.into();
                        self.verwerfe();
                    }
                } else {
                    if ui.button("Datei wählen …").clicked() {
                        if let Some(p) = rfd::FileDialog::new().add_filter("Excel", &["xlsx", "xlsm", "ods"]).pick_file() {
                            self.waehle(p);
                        }
                    }
                    match &self.datei {
                        Some(p) => ui.label(RichText::new(dateiname(p)).strong()).on_hover_text(p.display().to_string()),
                        None => ui.label("Odoo-Liste als .xlsx wählen oder ins Fenster ziehen"),
                    };
                }
            });
        });
        ui.horizontal(|ui| {
            let da = daten::vorhanden(&self.ordner);
            ui.add_enabled_ui(frei && da, |ui| {
                ui.checkbox(&mut self.neu_laden, "Spieldaten neu laden").on_hover_text("Nach einem Patch anhaken. Lädt rund 125 MB.");
            });
            let stand = daten::stand(&self.ordner);
            ui.weak(match (da, stand.is_empty()) {
                (false, _) => "Beim ersten Start werden rund 125 MB Spieldaten geladen.".into(),
                (true, true) => "Spieldaten sind vorhanden.".into(),
                (true, false) => format!("Vorhandener Stand: {stand}"),
            });
        });
        ui.horizontal(|ui| {
            let knopf = egui::Button::new(RichText::new("Abgleich starten").strong());
            if ui.add_enabled(frei && (self.aus_google || self.datei.is_some()), knopf).clicked() {
                self.starte(&ui.ctx().clone());
            }
            if self.ansicht.is_some() && ui.button("Excel speichern …").clicked() {
                self.speichere();
            }
            if !frei {
                ui.spinner();
                ui.label(&self.status);
            } else if let Some(z) = &self.gespeichert {
                ui.label(format!("Gespeichert: {}", dateiname(z))).on_hover_text(z.display().to_string());
            }
        });
        if let Some(f) = &self.fehler {
            ui.colored_label(ui.visuals().error_fg_color, f);
        }
        ui.add_space(6.0);
    }

    fn tabelle(&mut self, ui: &mut egui::Ui) {
        let Some(a) = &self.ansicht else {
            ui.centered_and_justified(|ui| {
                ui.weak(if self.laeuft.is_some() { "Der Abgleich läuft." } else { "Hier erscheinen nach dem Abgleich die fehlenden Items." });
            });
            return;
        };
        let e = &a.ergebnis;
        ui.label(format!("{} Spiel-Items verglichen, {} davon stehen schon in deiner Liste.", e.items, e.vorhanden));
        if e.ignoriert > 0 {
            ui.label(format!("{} davon sind über dein Blatt „Ignore“ zugeordnet.", e.ignoriert));
        }
        if !e.warnungen.is_empty() {
            let titel = RichText::new(format!("Auffällig in deiner Liste ({})", e.warnungen.len())).color(ui.visuals().warn_fg_color);
            egui::CollapsingHeader::new(titel).id_salt("warnungen").default_open(e.warnungen.len() <= 3).show(ui, |ui| {
                egui::ScrollArea::vertical().max_height(110.0).show(ui, |ui| {
                    for w in &e.warnungen {
                        ui.label(w);
                    }
                });
            });
        }
        if !e.neue_kategorien.is_empty() {
            ui.label(format!("Neue Kategorien: {}", e.neue_kategorien.join(", ")));
        }
        ui.add_space(6.0);
        ui.horizontal(|ui| {
            for (r, t) in [
                (Reiter::Neu, format!("Neue Produkte ({})", e.produkte.len())),
                (Reiter::Varianten, format!("Fehlende Varianten ({})", e.fehlende_varianten)),
                (Reiter::Pruefen, format!("Prüfen ({})", e.pruefen.len())),
                (Reiter::Erkannt, format!("Andere Schreibweise ({})", e.erkannt.len())),
            ] {
                ui.selectable_value(&mut self.reiter, r, t);
            }
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                ui.add(egui::TextEdit::singleline(&mut self.filter).hint_text("Suchen").desired_width(220.0));
            });
        });
        let hinweis = match self.reiter {
            Reiter::Neu => "Diese Produkte gibt es in deiner Liste noch gar nicht.",
            Reiter::Varianten => "Diese Produkte hast du schon, es fehlen aber Varianten.",
            Reiter::Pruefen => "Hier ist unklar, ob du das Item schon unter anderem Namen hast. Es zählt nicht als fehlend. Bestätigte Fälle kannst du ins Blatt „Ignore“ eintragen.",
            Reiter::Erkannt => "Diese Items hast du schon, sie heißen im Spiel nur etwas anders. Mit einem Eintrag im Blatt „Ignore“ verschwinden sie hier.",
        };
        ui.weak(hinweis);
        ui.add_space(4.0);
        let suche: Vec<String> = glatt(&self.filter).split_whitespace().map(str::to_owned).collect();
        let zeilen: Vec<&Tabellenzeile> = a.tabellen[self.reiter as usize].iter().filter(|z| suche.iter().all(|s| z.suche.contains(s))).collect();
        if zeilen.is_empty() {
            ui.label("Keine Treffer.");
            return;
        }
        let kopf = match self.reiter {
            Reiter::Neu => ["Produkt", "Kategorie", "Neue External ID", "Varianten"],
            Reiter::Varianten => ["Produkt", "Kategorie", "Deine External ID", "Fehlende Varianten"],
            Reiter::Pruefen => ["Name im Spiel", "Vermutlich vorhanden als", "Deine External ID", "Grund"],
            Reiter::Erkannt => ["Name im Spiel", "Bei dir vorhanden als", "Deine External ID", "Kategorie"],
        };
        let breite = ui.available_width();
        TableBuilder::new(ui)
            .id_salt(self.reiter as usize)
            .striped(true)
            .auto_shrink(false)
            .cell_layout(Layout::left_to_right(Align::Center))
            .column(Column::initial(breite * 0.28).at_least(120.0).clip(true).resizable(true))
            .column(Column::initial(breite * 0.24).at_least(100.0).clip(true).resizable(true))
            .column(Column::initial(130.0).at_least(80.0).clip(true).resizable(true))
            .column(Column::remainder().clip(true))
            .header(22.0, |mut h| {
                for k in kopf {
                    h.col(|ui| {
                        ui.strong(k);
                    });
                }
            })
            .body(|b| {
                b.rows(20.0, zeilen.len(), |mut z| {
                    let i = z.index();
                    for t in &zeilen[i].spalten {
                        z.col(|ui| {
                            ui.add(egui::Label::new(t).truncate());
                        });
                    }
                });
            });
    }
}

impl eframe::App for App {
    fn ui(&mut self, ui: &mut egui::Ui, _: &mut eframe::Frame) {
        self.empfange();
        let (fallen, schwebt) = ui.input(|i| (i.raw.dropped_files.clone(), !i.raw.hovered_files.is_empty()));
        if self.laeuft.is_none() {
            if let Some(p) = fallen.first().map(|f| f.path().to_owned()) {
                self.waehle(p);
            }
        }
        egui::Panel::top("eingabe").show(ui, |ui| self.eingabe(ui));
        egui::CentralPanel::default().show(ui, |ui| self.tabelle(ui));
        if schwebt {
            let r = ui.ctx().content_rect();
            let p = ui.ctx().layer_painter(egui::LayerId::new(egui::Order::Foreground, egui::Id::unique("ablegen")));
            p.rect_filled(r, 0.0, Color32::from_black_alpha(190));
            p.text(r.center(), egui::Align2::CENTER_CENTER, "Liste hier ablegen", egui::FontId::proportional(26.0), Color32::WHITE);
        }
    }
}
fn dateiname(p: &Path) -> String {
    p.file_name().unwrap_or(p.as_os_str()).to_string_lossy().into_owned()
}
