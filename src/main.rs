#![windows_subsystem = "windows"]

mod gui {
    pub mod entscheiden;
    pub mod odoo;
    pub mod sheet;
    use eframe::egui;

    pub const SCHMAL: f32 = 6.0;
    pub fn fehlertext(ui: &mut egui::Ui, f: &Option<String>) {
        if let Some(f) = f {
            ui.colored_label(ui.visuals().error_fg_color, f);
        }
    }
    /// Eingabefeld um "Einfuegen" im Rechtsklick-Menue ergaenzen, Strg+V geht ohnehin
    pub fn mit_einfuegen(r: egui::Response) -> egui::Response {
        r.context_menu(|ui| {
            if ui.button("Einfügen").clicked() {
                r.request_focus();
                ui.ctx().send_viewport_cmd(egui::ViewportCommand::RequestPaste);
                ui.close();
            }
        });
        r
    }
    pub fn suchworte(t: &str) -> Vec<String> {
        sc_abgleich::namen::glatt(t).split_whitespace().map(str::to_owned).collect()
    }
}

use eframe::egui::{self, Color32, RichText};
use gui::{entscheiden::Ansicht, fehlertext, mit_einfuegen, odoo::OdooAnsicht, sheet::{Aktion, SheetAnsicht}};
use sc_abgleich::entscheidung::Art::Offen;
use sc_abgleich::nummern::Nummern;
use sc_abgleich::odoo::Odoo;
use sc_abgleich::odoo_abgleich::{self, Abweichung, Ist, OdooErgebnis, Soll};
use sc_abgleich::odoo_schreiben::{self, Bericht};
use sc_abgleich::{ausgabe::Ergebnis, daten, google, Herkunft};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{channel, Receiver};
use std::sync::Arc;

fn main() -> eframe::Result {
    let optionen = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default().with_inner_size([1120.0, 760.0]).with_min_inner_size([760.0, 480.0]).with_drag_and_drop(true),
        ..Default::default()
    };
    // Die Liste darf auch auf das Programmsymbol gezogen werden
    let start = std::env::args_os().nth(1).map(PathBuf::from);
    eframe::run_native("Star-Citizen-Abgleich", optionen, Box::new(|cc| Ok(Box::new(App::neu(cc, start)))))
}

type Verglichen = (Box<OdooErgebnis>, Box<Soll>, Option<Bericht>);
enum Nachricht {
    Status(String),
    Fertig(Result<Box<Ansicht>, String>),
    /// Vergleich, womit verglichen wurde und nach dem Schreiben der Bericht
    Odoo(Result<Verglichen, String>),
    Verbunden(Result<String, String>),
    /// geaenderte Zellen, neue Zeilen
    Geschrieben(Result<(u64, u64, Box<Nummern>), String>),
}
#[derive(Clone, Copy, PartialEq)]
enum Bereich {
    Spiel,
    Sheet,
    Odoo,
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
    bereich: Bereich,
    odoo: OdooAnsicht,
    sheet: SheetAnsicht,
    /// Gesetzt, waehrend in Odoo geschrieben wird: haelt nach dem laufenden Schritt an
    stopp: Option<Arc<AtomicBool>>,
}

impl App {
    fn neu(cc: &eframe::CreationContext<'_>, start: Option<PathBuf>) -> Self {
        cc.egui_ctx.set_zoom_factor(1.1);
        cc.egui_ctx.all_styles_mut(|s| {
            s.visuals.weak_text_color = Some(Color32::from_gray(if s.visuals.dark_mode { 165 } else { 90 }));
            s.visuals.widgets.noninteractive.fg_stroke.color = Color32::from_gray(if s.visuals.dark_mode { 215 } else { 40 });
        });
        let ordner = daten::standardordner();
        let odoo = OdooAnsicht::neu(&ordner);
        let mut app = Self {
            aus_google: true, link: google::letzter_link(&ordner), datei: None, neu_laden: false, ordner, laeuft: None, status: String::new(), fehler: None,
            ansicht: None, gespeichert: None, bereich: Bereich::Spiel, odoo, sheet: SheetAnsicht::neu(), stopp: None,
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
        self.odoo.ergebnis = None;
        self.gespeichert = None;
        self.fehler = None;
    }
    fn oeffne_sheet(&mut self) {
        let tabelle = google::kennung(&self.link).ok().filter(|_| self.aus_google);
        self.sheet.oeffne(self.ansicht.as_deref(), tabelle, &self.ordner);
    }
    fn herkunft(&mut self) -> Option<Herkunft> {
        if !self.aus_google {
            return self.datei.clone().map(Herkunft::Datei);
        }
        if let Err(e) = google::kennung(&self.link) {
            self.fehler = Some(format!("{e:#}."));
            return None;
        }
        google::merke_link(&self.ordner, &self.link);
        Some(Herkunft::Google(self.link.clone()))
    }
    fn im_hintergrund(&mut self, ctx: &egui::Context, arbeit: impl FnOnce(&dyn Fn(String)) -> Nachricht + Send + 'static) {
        let (tx, rx) = channel();
        let ctx = ctx.clone();
        self.laeuft = Some(rx);
        self.fehler = None;
        self.gespeichert = None;
        self.status = "Starte …".into();
        std::thread::spawn(move || {
            let melde = |t: String| {
                let _ = tx.send(Nachricht::Status(t));
                ctx.request_repaint();
            };
            let n = arbeit(&melde);
            let _ = tx.send(n);
            drop(tx);
            ctx.request_repaint();
        });
    }
    fn starte(&mut self, ctx: &egui::Context) {
        let Some(herkunft) = self.herkunft() else { return };
        let (ordner, neu) = (self.ordner.clone(), self.neu_laden);
        self.verwerfe();
        self.im_hintergrund(ctx, move |melde| {
            let r = sc_abgleich::vergleiche(&herkunft, &ordner, neu, melde);
            Nachricht::Fertig(r.map(|e| Box::new(Ansicht::neu(e))).map_err(|e| format!("{e:#}")))
        });
    }
    fn starte_odoo(&mut self, ctx: &egui::Context) {
        let Some(herkunft) = self.herkunft() else { return };
        self.odoo.ergebnis = None;
        // Mit den neuen Eintraegen gilt die Liste, mit der sie berechnet wurden
        let fertig = self.ansicht.as_ref().filter(|_| self.odoo.mit_spiel).map(|a| {
            // IDs aus dem Gesamtergebnis, damit sie nicht davon abhaengen, was gerade bestaetigt ist
            let mut nummern = a.stand.nummern.clone();
            nummern.ergaenze(&Ergebnis::baue(&a.stand).nummern);
            let nur = self.odoo.nur_bestaetigte;
            Soll::neu(&a.stand.liste, Some(&Ergebnis::baue_mit(&a.stand, &nummern, |i| !nur || a.stand.eintraege[i].bestaetigt)))
        });
        let (ordner, zugang, opt) = (self.ordner.clone(), self.odoo.zugang.clone(), self.odoo.optionen);
        self.im_hintergrund(ctx, move |melde| {
            let lauf = || -> anyhow::Result<_> {
                melde("Verbinde mit Odoo …".into());
                let odoo = Odoo::verbinde(&zugang)?;
                let soll = match fertig {
                    Some(s) => s,
                    None => Soll::neu(&sc_abgleich::lese_liste(&herkunft, &ordner, melde)?, None),
                };
                let e = odoo_abgleich::vergleiche(soll.clone(), &Ist::lies(&odoo, melde)?, opt);
                Ok((Box::new(e), Box::new(soll), None))
            };
            Nachricht::Odoo(lauf().map_err(|e| format!("{e:#}")))
        });
    }
    fn schreibe_odoo(&mut self, ctx: &egui::Context, auswahl: Vec<Abweichung>) {
        let Some(soll) = self.odoo.soll.clone() else { return };
        let (zugang, opt) = (self.odoo.zugang.clone(), self.odoo.optionen);
        let stopp = Arc::new(AtomicBool::new(false));
        self.stopp = Some(stopp.clone());
        self.im_hintergrund(ctx, move |melde| {
            let lauf = || -> anyhow::Result<_> {
                melde("Verbinde mit Odoo …".into());
                let odoo = Odoo::verbinde(&zugang)?;
                let (b, e) = odoo_schreiben::schreibe(&odoo, &soll, opt, &auswahl, &stopp, melde)?;
                Ok((Box::new(e), Box::new(soll), Some(b)))
            };
            Nachricht::Odoo(lauf().map_err(|e| format!("{e:#}")))
        });
    }
    fn empfange(&mut self, ctx: &egui::Context) {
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
                            self.oeffne_sheet();
                        }
                        Err(e) => self.fehler = Some(e),
                    }
                    return;
                }
                Ok(Nachricht::Verbunden(r)) => {
                    self.laeuft = None;
                    match r {
                        Ok(name) => self.sheet.meldung = Some(format!("Die Verbindung zu „{name}“ steht.")),
                        Err(e) => self.fehler = Some(e),
                    }
                    return;
                }
                Ok(Nachricht::Geschrieben(r)) => {
                    self.laeuft = None;
                    match r {
                        Ok((zellen, zeilen, n)) => {
                            let gemerkt = n.merke(&self.ordner);
                            // Mit dem neuen Stand weiterarbeiten, der alte passt nicht mehr zum Sheet
                            self.starte(ctx);
                            self.sheet.meldung = Some(format!("Geschrieben: {zellen} geänderte Zellen, {zeilen} neue Zeilen. Die Liste wurde danach neu geladen und verglichen."));
                            if let Err(e) = gemerkt {
                                self.fehler = Some(format!("{e:#}"));
                            }
                        }
                        Err(e) => self.fehler = Some(e),
                    }
                    return;
                }
                Ok(Nachricht::Odoo(r)) => {
                    self.laeuft = None;
                    self.stopp = None;
                    match r {
                        Ok((e, soll, bericht)) => {
                            // IDs aus Odoo gelten ab jetzt auch fuer die Excel mit den fehlenden Items
                            if let Some(a) = &mut self.ansicht {
                                a.stand.nummern.ergaenze(&e.nummern);
                            }
                            self.fehler = e.nummern.merke(&self.ordner).err().map(|e| format!("{e:#}"));
                            self.odoo.setze(*e, *soll, bericht);
                            self.odoo.merke(&self.ordner);
                        }
                        Err(e) => {
                            // Nach einem Abbruch ist unklar, was noch stimmt: neu vergleichen
                            self.odoo.ergebnis = None;
                            self.fehler = Some(e);
                        }
                    }
                    return;
                }
                Err(std::sync::mpsc::TryRecvError::Empty) => return,
                Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                    self.laeuft = None;
                    self.stopp = None;
                    self.fehler = Some("Der Abgleich ist unerwartet abgebrochen.".into());
                    return;
                }
            }
        }
    }
    fn speichere(&mut self) {
        let name = if self.bereich == Bereich::Spiel { "Fehlende_Items.xlsx" } else { "Odoo_Abweichungen.xlsx" };
        let mut dialog = rfd::FileDialog::new().add_filter("Excel", &["xlsx"]).set_file_name(name);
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
        let r = match (self.bereich, &mut self.ansicht, &self.odoo.ergebnis) {
            (Bereich::Spiel, Some(a), _) => {
                let e = Ergebnis::baue(&a.stand);
                let r = e.speichere(&ziel).and_then(|()| e.nummern.merke(&self.ordner));
                let n = e.nummern;
                a.stand.nummern.ergaenze(&n);
                r
            }
            (Bereich::Odoo, _, Some(e)) => e.speichere(&ziel),
            _ => return,
        };
        match r {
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
                ui.label("Deine Liste:");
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
                    if mit_einfuegen(ui.add(feld.desired_width(platz.max(200.0)))).changed() {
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
        ui.separator();
        ui.horizontal(|ui| {
            for (b, t) in [(Bereich::Spiel, "Fehlende Items"), (Bereich::Sheet, "Google Sheet"), (Bereich::Odoo, "Abgleich mit Odoo")] {
                if ui.selectable_label(self.bereich == b, RichText::new(t).size(16.0)).clicked() && self.bereich != b {
                    self.bereich = b;
                    if b == Bereich::Sheet {
                        self.oeffne_sheet();
                        self.sheet.meldung = None;
                    }
                    self.gespeichert = None;
                    if frei {
                        self.fehler = None;
                    }
                }
            }
        });
        ui.add_space(2.0);
        let da = match self.bereich {
            Bereich::Spiel => {
                self.spieldaten(ui, frei);
                self.ansicht.is_some()
            }
            Bereich::Sheet => false,
            Bereich::Odoo => {
                let neue = self.ansicht.as_ref().map(|a| (a.bestaetigt(), a.stand.eintraege.len() - a.stand.anzahl(Offen)));
                ui.add_enabled_ui(frei, |ui| self.odoo.eingabe(ui, neue));
                self.odoo.ergebnis.is_some()
            }
        };
        ui.horizontal(|ui| {
            let text = if self.bereich == Bereich::Spiel { "Abgleich starten" } else { "Mit Odoo vergleichen" };
            let knopf = egui::Button::new(RichText::new(text).strong());
            if self.bereich != Bereich::Sheet && ui.add_enabled(frei && (self.aus_google || self.datei.is_some()), knopf).clicked() {
                let ctx = ui.ctx().clone();
                match self.bereich {
                    Bereich::Spiel => self.starte(&ctx),
                    Bereich::Odoo => self.starte_odoo(&ctx),
                    Bereich::Sheet => {}
                }
            }
            if da && ui.button("Excel speichern …").clicked() {
                self.speichere();
            }
            if da && self.bereich == Bereich::Spiel && self.aus_google && ui.button("Ins Google Sheet …").clicked() {
                self.bereich = Bereich::Sheet;
                self.oeffne_sheet();
                self.sheet.meldung = None;
                self.gespeichert = None;
            }
            if !frei {
                ui.spinner();
                ui.label(&self.status);
                if let Some(s) = &self.stopp {
                    let angehalten = s.load(Ordering::Relaxed);
                    if ui.add_enabled(!angehalten, egui::Button::new(if angehalten { "Hält an …" } else { "Anhalten" })).clicked() {
                        s.store(true, Ordering::Relaxed);
                    }
                }
            } else if let Some(z) = &self.gespeichert {
                ui.label(format!("Gespeichert: {}", dateiname(z))).on_hover_text(z.display().to_string());
            }
        });
        fehlertext(ui, &self.fehler);
        ui.add_space(6.0);
    }
    fn spieldaten(&mut self, ui: &mut egui::Ui, frei: bool) {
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
    }
    fn inhalt(&mut self, ui: &mut egui::Ui) {
        let laeuft = self.laeuft.is_some();
        if self.bereich == Bereich::Odoo {
            let ctx = ui.ctx().clone();
            if let Some(auswahl) = self.odoo.zeige(ui, laeuft) {
                self.schreibe_odoo(&ctx, auswahl);
            }
            return;
        }
        if self.bereich == Bereich::Sheet {
            let link = google::kennung(&self.link).ok().filter(|_| self.aus_google).map(|id| format!("https://docs.google.com/spreadsheets/d/{id}/edit"));
            let ctx = ui.ctx().clone();
            match self.sheet.zeige(ui, self.ansicht.as_deref(), link.as_deref(), !laeuft, &self.ordner) {
                Some(Aktion::Probe(z)) => self.im_hintergrund(&ctx, move |melde| {
                    melde("Prüfe die Verbindung …".into());
                    Nachricht::Verbunden(z.probe().map_err(|e| format!("{e:#}")))
                }),
                Some(Aktion::Schreiben(z, p)) => self.im_hintergrund(&ctx, move |melde| {
                    melde("Schreibe ins Google Sheet. Das kann ein paar Minuten dauern …".into());
                    Nachricht::Geschrieben(z.schreibe(&p).map(|(a, b)| (a, b, Box::new(p.nummern))).map_err(|e| format!("{e:#}")))
                }),
                None => {}
            }
            return;
        }
        match &mut self.ansicht {
            Some(a) => {
                if a.zeige(ui, &self.ordner) {
                    self.odoo.ergebnis = None;
                    self.gespeichert = None;
                }
            }
            None => {
                ui.centered_and_justified(|ui| {
                    ui.weak(if laeuft { "Der Abgleich läuft." } else { "Hier erscheinen nach dem Abgleich die fehlenden Items." });
                });
            }
        }
    }
}

impl eframe::App for App {
    fn ui(&mut self, ui: &mut egui::Ui, _: &mut eframe::Frame) {
        self.empfange(&ui.ctx().clone());
        let (fallen, schwebt) = ui.input(|i| (i.raw.dropped_files.clone(), !i.raw.hovered_files.is_empty()));
        if self.laeuft.is_none() {
            if let Some(p) = fallen.first().map(|f| f.path().to_owned()) {
                self.waehle(p);
            }
        }
        egui::Panel::top("eingabe").show(ui, |ui| self.eingabe(ui));
        egui::CentralPanel::default().show(ui, |ui| self.inhalt(ui));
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
