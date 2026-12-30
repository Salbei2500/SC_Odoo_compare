//! Star-Citizen-Abgleich: findet Items, die in einer Odoo-Artikelliste noch fehlen.
pub mod abgleich;
pub mod ausgabe;
pub mod daten;
pub mod google;
pub mod liste;
pub mod namen;
pub mod regeln;

use std::path::{Path, PathBuf};

/// Woher die eigene Liste kommt
#[derive(Clone, Debug, PartialEq)]
pub enum Herkunft {
    /// Link zu einem Google Sheet, wird bei jedem Lauf frisch geladen
    Google(String),
    Datei(PathBuf),
}

/// Kompletter Lauf: Liste und Spieldaten lesen, vergleichen, Ergebnis zusammenstellen.
pub fn vergleiche(liste: &Herkunft, daten: &Path, neu_laden: bool, melde: &dyn Fn(String)) -> anyhow::Result<ausgabe::Ergebnis> {
    let pfad = match liste {
        Herkunft::Google(link) => {
            melde("Lade deine Liste aus Google Sheets …".into());
            google::lade(link, daten)?
        }
        Herkunft::Datei(p) => p.clone(),
    };
    melde("Lese deine Liste …".into());
    let liste = liste::Liste::lese(&pfad)?;
    let quelle = daten::Quelle::oeffne(daten, neu_laden, melde)?;
    melde("Vergleiche …".into());
    let abgleich = abgleich::Abgleich::rechne(&liste, quelle.items, &quelle.schiffe);
    Ok(ausgabe::Ergebnis::baue(liste, abgleich, quelle.rohzahl, quelle.stand))
}
