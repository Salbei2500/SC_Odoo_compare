//! Die Liste direkt aus Google Sheets laden (Excel-Export, ohne Anmeldung).
use anyhow::{bail, Context, Result};
use std::fs;
use std::path::{Path, PathBuf};
use std::time::Duration;

/// Voreingestellte Liste. Der Link steht nicht im Quellcode, sondern kommt beim Bauen aus der
/// Umgebungsvariable SC_ABGLEICH_LISTE. Ohne sie ist nichts voreingestellt.
pub const STANDARD: &str = match option_env!("SC_ABGLEICH_LISTE") {
    Some(link) => link,
    None => "",
};
const BASIS: &str = "https://docs.google.com";
const FREIGABE: &str = "Bitte im Google Sheet unter „Freigeben“ die Option „Jeder, der über den Link verfügt“ (Betrachter) einstellen";

/// Kennung des Sheets aus einem beliebigen Link (…/edit, …/edit?usp=sharing, …#gid=…)
pub fn kennung(link: &str) -> Result<&str> {
    let link = link.trim();
    let ohne = link.strip_prefix("https://").or_else(|| link.strip_prefix("http://")).unwrap_or(link);
    let Some(pfad) = ohne.strip_prefix("docs.google.com/") else {
        bail!("Das ist kein Google-Sheets-Link. Er beginnt mit https://docs.google.com/spreadsheets/");
    };
    let id = pfad.split_once("/d/").filter(|(a, _)| a.starts_with("spreadsheets")).map(|(_, r)| r.split(['/', '?', '#']).next().unwrap_or(""));
    match id {
        Some("e") => bail!("Das ist ein Link aus „Im Web veröffentlichen“. Bitte den normalen Link aus der Adresszeile nehmen"),
        Some(id) if id.len() >= 20 && id.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_') => Ok(id),
        _ => bail!("Im Link fehlt die Kennung des Sheets. Bitte die ganze Adresse kopieren"),
    }
}

/// Laedt die ganze Mappe frisch in den Ordner und gibt den Pfad zurueck
pub fn lade(link: &str, ordner: &Path) -> Result<PathBuf> {
    lade_von(BASIS, kennung(link)?, ordner)
}
fn lade_von(basis: &str, id: &str, ordner: &Path) -> Result<PathBuf> {
    let url = format!("{basis}/spreadsheets/d/{id}/export?format=xlsx");
    let antwort = ureq::get(&url).config().timeout_global(Some(Duration::from_secs(120))).build().header("User-Agent", "sc-abgleich").call();
    let antwort = match antwort {
        Ok(a) => a,
        Err(ureq::Error::StatusCode(401 | 403)) => bail!("Das Google Sheet ist nicht freigegeben. {FREIGABE}"),
        Err(ureq::Error::StatusCode(404 | 410)) => bail!("Unter diesem Link gibt es kein Google Sheet"),
        Err(ureq::Error::StatusCode(429)) => bail!("Google nimmt gerade keine weiteren Abrufe an. Bitte in ein paar Minuten noch einmal versuchen"),
        Err(e) => return Err(e).context("Das Google Sheet konnte nicht geladen werden. Internetverbindung prüfen"),
    };
    let daten = antwort.into_body().into_with_config().limit(200 << 20).read_to_vec().context("Der Download des Google Sheets ist abgebrochen")?;
    // Ohne Freigabe schickt Google statt der Datei die Anmeldeseite. Excel-Dateien beginnen immer mit "PK".
    if !daten.starts_with(b"PK") {
        bail!("Google hat statt der Liste eine Anmeldeseite geschickt. {FREIGABE}");
    }
    fs::create_dir_all(ordner).with_context(|| format!("Ordner {} lässt sich nicht anlegen", ordner.display()))?;
    let ziel = ordner.join("google-liste.xlsx");
    fs::write(&ziel, daten).with_context(|| format!("{} ist nicht beschreibbar", ziel.display()))?;
    Ok(ziel)
}

const LINK: &str = "google-link.txt";
/// Zuletzt benutzter Link, sonst die Voreinstellung
pub fn letzter_link(ordner: &Path) -> String {
    fs::read_to_string(ordner.join(LINK)).ok().map(|l| l.trim().to_owned()).filter(|l| kennung(l).is_ok()).unwrap_or_else(|| STANDARD.into())
}
/// Merkt sich den Link. Klappt das nicht, ist es nicht schlimm.
pub fn merke_link(ordner: &Path, link: &str) {
    let _ = fs::create_dir_all(ordner).and_then(|_| fs::write(ordner.join(LINK), link.trim()));
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{Read, Write};
    use std::net::TcpListener;

    const ID: &str = "1BeispielKennung_nur-fuer-Tests0123456789abcd";
    /// Kleiner Webserver, der die Antworten der Reihe nach ausliefert
    fn server(antworten: Vec<String>) -> String {
        let l = TcpListener::bind("127.0.0.1:0").unwrap();
        let basis = format!("http://{}", l.local_addr().unwrap());
        std::thread::spawn(move || {
            for a in antworten {
                let (mut s, _) = l.accept().unwrap();
                let _ = s.read(&mut [0; 4096]);
                let _ = s.write_all(a.as_bytes());
            }
        });
        basis
    }
    fn antwort(kopf: &str, inhalt: &str) -> String {
        format!("HTTP/1.1 {kopf}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{inhalt}", inhalt.len())
    }
    fn ordner(n: &str) -> PathBuf {
        std::env::temp_dir().join(format!("sc-abgleich-test-{}-{n}", std::process::id()))
    }
    #[test]
    fn links() {
        for l in [format!("https://docs.google.com/spreadsheets/d/{ID}/edit?usp=sharing"), format!("https://docs.google.com/spreadsheets/d/{ID}/edit?gid=1501552115#gid=1501552115"), format!(" docs.google.com/spreadsheets/d/{ID} "), format!("https://docs.google.com/spreadsheets/u/0/d/{ID}/edit")] {
            assert_eq!(kennung(&l).unwrap(), ID, "{l}");
        }
        for l in ["", "Liste.xlsx", "https://example.com/spreadsheets/d/1BeispielKennung0123456789abc/edit", "https://docs.google.com/document/d/1BeispielKennung0123456789abc/edit", "https://docs.google.com/spreadsheets/d/e/2PACX-1vabcdefghijklmnop/pubhtml", "https://docs.google.com/spreadsheets/d/kurz/edit"] {
            assert!(kennung(l).is_err(), "{l}");
        }
    }
    #[test]
    fn laedt_auch_ueber_weiterleitung() {
        let o = ordner("gut");
        let basis = server(vec![antwort("307 Temporary Redirect\r\nLocation: /datei", ""), antwort("200 OK", "PKinhalt")]);
        let p = lade_von(&basis, ID, &o).unwrap();
        assert_eq!(fs::read(p).unwrap(), b"PKinhalt");
        fs::remove_dir_all(o).unwrap();
    }
    #[test]
    fn fehler_sind_verstaendlich() {
        for (a, text) in [(antwort("200 OK", "<html>Anmelden"), "Anmeldeseite"), (antwort("403 Forbidden", ""), "nicht freigegeben"), (antwort("404 Not Found", ""), "kein Google Sheet")] {
            let e = lade_von(&server(vec![a]), ID, &ordner("schlecht")).unwrap_err();
            assert!(format!("{e:#}").contains(text), "{e:#}");
        }
    }
}
