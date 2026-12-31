//! Star-Citizen-Abgleich: findet Items, die in einer Odoo-Artikelliste noch fehlen.
pub mod abgleich;
pub mod ausgabe;
pub mod daten;
pub mod entscheidung;
pub mod google;
pub mod ids;
pub mod liste;
pub mod namen;
pub mod nummern;
pub mod odoo;
pub mod odoo_abgleich;
pub mod odoo_schreiben;
pub mod plan;
pub mod regeln;
pub mod schluessel;
pub mod sheet;

use std::path::{Path, PathBuf};

/// Woher die eigene Liste kommt
#[derive(Clone, Debug, PartialEq)]
pub enum Herkunft {
    /// Link zu einem Google Sheet, wird bei jedem Lauf frisch geladen
    Google(String),
    Datei(PathBuf),
}

/// Kompletter Lauf: Liste und Spieldaten lesen, vergleichen, gespeicherte Entscheidungen anwenden.
pub fn vergleiche(liste: &Herkunft, daten: &Path, neu_laden: bool, melde: &dyn Fn(String)) -> anyhow::Result<entscheidung::Arbeitsstand> {
    let liste = lese_liste(liste, daten, melde)?;
    let quelle = daten::Quelle::oeffne(daten, neu_laden, melde)?;
    melde("Vergleiche …".into());
    let abgleich = abgleich::Abgleich::rechne(&liste, quelle.items, &quelle.schiffe);
    let mut stand = entscheidung::Arbeitsstand::neu(liste, abgleich, quelle.rohzahl, quelle.stand);
    stand.lade_entscheidungen(daten);
    stand.nummern = nummern::Nummern::lade(daten);
    Ok(stand)
}

/// Laedt die Liste bei Bedarf aus Google Sheets und liest sie ein.
pub fn lese_liste(liste: &Herkunft, ordner: &Path, melde: &dyn Fn(String)) -> anyhow::Result<liste::Liste> {
    let pfad = match liste {
        Herkunft::Google(link) => {
            melde("Lade deine Liste aus Google Sheets …".into());
            google::lade(link, ordner)?
        }
        Herkunft::Datei(p) => p.clone(),
    };
    melde("Lese deine Liste …".into());
    liste::Liste::lese(&pfad)
}
