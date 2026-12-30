//! Aenderungen ins Google Sheet schreiben. Dafuer liegt im Sheet ein kleines Skript des Benutzers,
//! das nur Anfragen mit dem geheimen Schluessel annimmt.
use crate::ids;
use crate::liste::{text, Zeile};
use crate::plan::Schreibplan;
use crate::schluessel;
use anyhow::{bail, Context, Result};
use calamine::Data;
use serde_json::{json, Value};
use std::fs;
use std::path::Path;
use std::time::Duration;

const VERSION: u32 = 1;
const VORLAGE: &str = include_str!("sheet.gs");
const DATEI: &str = "google-skript.txt";

pub fn neuer_schluessel() -> Result<String> {
    let mut b = [0u8; 24];
    getrandom::fill(&mut b).map_err(|e| anyhow::anyhow!("Kein Zufall verfügbar: {e}"))?;
    Ok(b.iter().map(|b| format!("{b:02x}")).collect())
}
/// Skript zum Einfuegen ins Google Sheet
pub fn skript(tabelle: &str, schluessel: &str) -> String {
    VORLAGE.replace("__SCHLUESSEL__", schluessel).replace("__TABELLE__", tabelle)
}
/// Adresse der Web-App. Nur Google, sonst ginge der Schluessel an Fremde.
pub fn pruefe_adresse(url: &str) -> Result<String> {
    let u = url.trim();
    if u.is_empty() {
        bail!("Bitte die Web-App-Adresse aus Google eintragen");
    }
    if u.starts_with("http://127.0.0.1:") || u.starts_with("http://localhost:") {
        return Ok(u.into());
    }
    let ok = u.strip_prefix("https://script.google.com/").is_some_and(|p| p.starts_with("macros/s/") || p.starts_with("a/macros/"));
    if !ok {
        bail!("Die Adresse muss mit https://script.google.com/macros/s/ beginnen");
    }
    if u.ends_with("/dev") {
        bail!("Das ist die Testadresse. Bitte die Web-App-Adresse nehmen, sie endet auf /exec");
    }
    if !u.ends_with("/exec") {
        bail!("Die Adresse ist unvollständig, sie endet auf /exec");
    }
    Ok(u.into())
}

/// Einrichtung fuer ein bestimmtes Google Sheet
#[derive(Clone, Default)]
pub struct Zugang {
    pub tabelle: String,
    pub adresse: String,
    pub schluessel: String,
}
fn ablage(tabelle: &str) -> String {
    format!("google-sheet:{tabelle}")
}
impl Zugang {
    pub fn lade(ordner: &Path, tabelle: &str) -> Self {
        let zeilen = fs::read_to_string(ordner.join(DATEI)).unwrap_or_default();
        let adresse = zeilen.lines().find_map(|l| l.strip_prefix(tabelle)?.strip_prefix(' ')).unwrap_or("").to_owned();
        Self { tabelle: tabelle.into(), adresse, schluessel: schluessel::lies(&ablage(tabelle)).unwrap_or_default() }
    }
    /// Der Schluessel muss gespeichert sein, bevor das Skript kopiert wird, sonst passen beide nicht mehr zusammen.
    /// Rueckgabe: konnte er dauerhaft gespeichert werden?
    pub fn erzeuge_schluessel(&mut self) -> Result<bool> {
        if self.schluessel.is_empty() {
            self.schluessel = neuer_schluessel()?;
        }
        Ok(schluessel::merke(&ablage(&self.tabelle), &self.schluessel))
    }
    pub fn merke_adresse(&self, ordner: &Path) {
        let alt = fs::read_to_string(ordner.join(DATEI)).unwrap_or_default();
        let mut zeilen: Vec<String> = alt.lines().filter(|l| !l.starts_with(&format!("{} ", self.tabelle))).map(str::to_owned).collect();
        zeilen.push(format!("{} {}", self.tabelle, self.adresse.trim()));
        let _ = fs::create_dir_all(ordner).and_then(|()| fs::write(ordner.join(DATEI), zeilen.join("\n")));
    }

    fn sende(&self, inhalt: Value) -> Result<Value> {
        let adresse = pruefe_adresse(&self.adresse)?;
        if self.schluessel.is_empty() {
            bail!("Bitte zuerst das Skript kopieren und im Google Sheet einrichten");
        }
        // Google beantwortet jede Anfrage mit einer Weiterleitung, die per GET abzuholen ist
        let agent: ureq::Agent = ureq::Agent::config_builder().timeout_global(Some(Duration::from_secs(400))).max_redirects(0).max_redirects_will_error(false).http_status_as_error(false).build().into();
        let unklar = "Google hat nicht geantwortet. Ob etwas geschrieben wurde, zeigt ein neuer Abgleich";
        let mut a = agent.post(&adresse).header("Content-Type", "application/json").send(inhalt.to_string()).context(unklar)?;
        for _ in 0..5 {
            if !a.status().is_redirection() {
                break;
            }
            let ziel = a.headers().get("location").and_then(|l| l.to_str().ok()).unwrap_or("").to_owned();
            if ziel.starts_with("https://accounts.google.com/") {
                bail!("Google verlangt eine Anmeldung. Bitte bei der Bereitstellung unter „Zugriff“ die Option „Jeder“ wählen");
            }
            if !(ziel.starts_with("https://script.googleusercontent.com/") || ziel.starts_with("https://script.google.com/") || ziel.starts_with("http://127.0.0.1:")) {
                bail!("Google leitet an eine unerwartete Adresse weiter");
            }
            a = agent.get(&ziel).call().context(unklar)?;
        }
        let status = a.status().as_u16();
        let t = a.into_body().into_with_config().limit(20 << 20).read_to_string().context(unklar)?;
        let Ok(v) = serde_json::from_str::<Value>(&t) else {
            match status {
                404 => bail!("Unter der Web-App-Adresse gibt es kein Skript. Bitte die Adresse prüfen"),
                401 | 403 => bail!("Google verweigert den Zugriff. Bitte bei der Bereitstellung „Ausführen als: Ich“ und „Zugriff: Jeder“ wählen"),
                _ => bail!("Google hat keine brauchbare Antwort geschickt (HTTP {status}). Ist das Skript als Web-App bereitgestellt und die Berechtigung bestätigt?"),
            }
        };
        if v["ok"] == true {
            return Ok(v);
        }
        let fehler = v["fehler"].as_str().unwrap_or("unbekannter Fehler");
        match v["art"].as_str() {
            Some("schluessel") => bail!("Das Skript im Google Sheet gehört zu einem anderen Schlüssel. Bitte das Skript neu kopieren, einfügen und als neue Version bereitstellen"),
            Some("version") => bail!("Das Skript im Google Sheet ist veraltet. Bitte neu kopieren, einfügen und als neue Version bereitstellen"),
            Some("konflikt") => {
                let k: Vec<&str> = v["konflikte"].as_array().into_iter().flatten().filter_map(Value::as_str).take(3).collect();
                bail!("Das Google Sheet wurde inzwischen geändert, es wurde nichts geschrieben. Bitte den Abgleich neu starten. {} Stellen, z. B. {}", v["anzahl"], k.join("; "))
            }
            _ if v["teilweise"] == true => bail!("Google hat beim Schreiben abgebrochen: {fehler}. Ein Teil kann schon im Sheet stehen. Im Sheet unter Datei > Versionsverlauf lässt sich der alte Stand zurückholen"),
            _ => bail!("Das Skript meldet: {fehler}"),
        }
    }
    fn anfrage(&self, plan: &Schreibplan, probe: bool) -> Value {
        json!({
            "schluessel": self.schluessel, "tabelle": self.tabelle, "version": VERSION, "probe": probe,
            "zellen": plan.zellen.iter().map(|z| json!({ "b": z.blatt, "z": z.zeile, "s": z.spalte, "alt": z.alt, "neu": z.neu })).collect::<Vec<_>>(),
            "einfuegen": plan.einschuebe.iter().map(|e| json!({ "b": e.blatt, "nach": e.nach, "s": e.spalte, "alt": e.alt, "zeilen": zeilen(&e.zeilen) })).collect::<Vec<_>>(),
            "anhaengen": plan.anhaenge.iter().map(|a| json!({ "b": a.blatt, "zeilen": zeilen(&a.zeilen) })).collect::<Vec<_>>(),
            "neue_ids": plan.neue_ids,
            "id_spalten": ids::id_spalten().map(|(b, s)| json!([b, s + 1])).collect::<Vec<_>>(),
        })
    }
    /// Verbindung pruefen, ohne etwas zu schreiben. Rueckgabe: Name des Google Sheets
    pub fn probe(&self) -> Result<String> {
        let v = self.sende(self.anfrage(&Schreibplan::default(), true))?;
        Ok(v["name"].as_str().unwrap_or("").to_owned())
    }
    /// Rueckgabe: (geaenderte Zellen, neue Zeilen)
    pub fn schreibe(&self, plan: &Schreibplan) -> Result<(u64, u64)> {
        let v = self.sende(self.anfrage(plan, false))?;
        Ok((v["zellen"].as_u64().unwrap_or(0), v["zeilen"].as_u64().unwrap_or(0)))
    }
}
fn zeilen(z: &[Zeile]) -> Vec<Vec<Value>> {
    let breite = z.iter().map(Vec::len).max().unwrap_or(0);
    let zelle = |d: Option<&Data>| match d {
        None | Some(Data::Empty) => json!(""),
        Some(Data::Float(f)) => json!(f),
        Some(Data::Int(i)) => json!(i),
        Some(d) => json!(text(d)),
    };
    z.iter().map(|z| (0..breite).map(|j| zelle(z.get(j))).collect()).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn adressen() {
        assert!(pruefe_adresse(" https://script.google.com/macros/s/AKfycb_x-1/exec ").is_ok());
        for u in ["", "https://script.google.com/macros/s/AKfycb/dev", "https://script.google.com.boese.de/macros/s/x/exec", "http://script.google.com/macros/s/x/exec", "https://docs.google.com/spreadsheets/d/x/edit"] {
            assert!(pruefe_adresse(u).is_err(), "{u}");
        }
    }
    #[test]
    fn skript_ist_ausgefuellt() {
        let k = neuer_schluessel().unwrap();
        assert!(k.len() == 48 && k != neuer_schluessel().unwrap());
        let s = skript("TAB", &k);
        assert!(s.contains(&k) && s.contains("'TAB'") && !s.contains("__"));
        assert!(s.contains(&format!("const VERSION = {VERSION};")));
    }
}
