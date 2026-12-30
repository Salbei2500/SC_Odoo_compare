use sc_abgleich::odoo::{Odoo, Zugang};
use sc_abgleich::odoo_abgleich::{self, Art, Ist, Optionen, Soll};
use sc_abgleich::{ausgabe::Ergebnis, google, Herkunft};
use std::path::{Path, PathBuf};
use std::process::ExitCode;

const HILFE: &str = "Star-Citizen-Abgleich: findet Items, die in der Odoo-Liste noch fehlen.

Aufruf: sc-abgleich-cli [LISTE] [-o Fehlende_Items.xlsx] [--daten ORDNER] [--neu]

  LISTE                 Google-Sheets-Link oder Excel-Datei
                        (Standard: das beim Bauen voreingestellte Google Sheet)
  -o, --ausgabe DATEI   Zieldatei (Standard: Fehlende_Items.xlsx)
      --daten ORDNER    Ablage der Spieldaten (Standard: Cache-Ordner des Benutzers)
      --neu             Spieldaten frisch laden, z. B. nach einem Patch

Entscheidungen aus der App (neues Produkt, Variante, Ignore) gelten auch hier.

Liste mit Odoo vergleichen (liest nur, ändert nichts in Odoo):
  sc-abgleich-cli [LISTE] --odoo https://firma.odoo.com [-o Odoo_Abweichungen.xlsx]

      --datenbank NAME  nur nötig, wenn Odoo mehrere Datenbanken hat oder älter als Version 19 ist
      --benutzer LOGIN  nur bis Odoo 18
      --mit-spiel       auch die Einträge erwarten, die laut Spielvergleich noch fehlen
      --einstellungen   auch Preis, Veröffentlichung und Bestandsverfolgung vergleichen
  Der API-Schlüssel kommt aus der Umgebungsvariable SC_ODOO_KEY.";

fn main() -> ExitCode {
    match lauf() {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("Fehler: {e:#}");
            ExitCode::FAILURE
        }
    }
}
fn lauf() -> anyhow::Result<()> {
    let (mut liste, mut ausgabe, mut daten, mut neu) = (None, None, sc_abgleich::daten::standardordner(), false);
    let (mut zugang, mut mit_spiel, mut opt) = (Zugang::default(), false, Optionen::default());
    let mut args = std::env::args_os().skip(1);
    while let Some(a) = args.next() {
        let mut wert = || args.next().map(PathBuf::from).ok_or_else(|| anyhow::anyhow!("Nach {} fehlt ein Wert", a.to_string_lossy()));
        match a.to_str() {
            Some("-h" | "--help") => {
                println!("{HILFE}");
                return Ok(());
            }
            Some("-o" | "--ausgabe") => ausgabe = Some(wert()?),
            Some("--daten") => daten = wert()?,
            Some("--neu") => neu = true,
            Some("--odoo") => zugang.url = wert()?.to_string_lossy().into(),
            Some("--datenbank") => zugang.datenbank = wert()?.to_string_lossy().into(),
            Some("--benutzer") => zugang.benutzer = wert()?.to_string_lossy().into(),
            Some("--mit-spiel") => mit_spiel = true,
            Some("--einstellungen") => opt.einstellungen = true,
            Some(s) if s.starts_with('-') => anyhow::bail!("Unbekannte Option {s}\n\n{HILFE}"),
            _ if liste.is_some() => anyhow::bail!("Bitte nur eine Liste angeben"),
            _ => liste = Some(PathBuf::from(a)),
        }
    }
    let odoo = !zugang.url.is_empty();
    let ausgabe = ausgabe.unwrap_or_else(|| PathBuf::from(if odoo { "Odoo_Abweichungen.xlsx" } else { "Fehlende_Items.xlsx" }));
    let liste = match liste {
        None if google::STANDARD.is_empty() => anyhow::bail!("Bitte einen Google-Sheets-Link oder eine Excel-Datei angeben\n\n{HILFE}"),
        None => Herkunft::Google(google::STANDARD.into()),
        Some(p) => match p.to_str() {
            Some(s) if s.starts_with("http://") || s.starts_with("https://") || s.starts_with("docs.google.com/") => Herkunft::Google(s.into()),
            _ if gleiche_datei(&p, &ausgabe) => anyhow::bail!("Die Ausgabe würde deine Liste überschreiben. Bitte mit -o einen anderen Namen wählen"),
            _ => Herkunft::Datei(p),
        },
    };
    let melde = |t: String| eprintln!("{t}");
    if odoo {
        zugang.schluessel = std::env::var("SC_ODOO_KEY").map_err(|_| anyhow::anyhow!("Bitte den API-Schlüssel in der Umgebungsvariable SC_ODOO_KEY angeben"))?;
        let soll = if mit_spiel {
            let stand = sc_abgleich::vergleiche(&liste, &daten, neu, &melde)?;
            Soll::neu(&stand.liste, Some(&Ergebnis::baue(&stand)))
        } else {
            Soll::neu(&sc_abgleich::lese_liste(&liste, &daten, &melde)?, None)
        };
        let o = Odoo::verbinde(&zugang)?;
        let e = odoo_abgleich::vergleiche(soll, &Ist::lies(&o, &melde)?, opt);
        e.speichere(&ausgabe)?;
        e.nummern.merke(&daten)?;
        println!("Odoo {}: {} Produkte, Liste: {}", e.version, e.produkte_odoo, e.produkte_liste);
        println!("{}", Art::ALLE.map(|a| format!("{}: {}", a.name(), e.anzahl(a))).join(", "));
        for w in &e.warnungen {
            println!("Achtung: {w}");
        }
        println!("-> {}", ausgabe.display());
        return Ok(());
    }
    let stand = sc_abgleich::vergleiche(&liste, &daten, neu, &melde)?;
    let e = Ergebnis::baue(&stand);
    e.speichere(&ausgabe)?;
    e.nummern.merke(&daten)?;
    println!("{} Einträge in den Spieldaten, {} echte Items, {} schon vorhanden (davon {} anders geschrieben)", e.rohzahl, e.items, e.vorhanden, e.erkannt.len());
    println!("{} neue Produkte, {} vorhandene Produkte mit {} fehlenden Varianten, {} zu prüfen", e.produkte.len(), e.ergaenzungen.len(), e.fehlende_varianten, e.pruefen.len());
    println!("{} über das Blatt Ignore zugeordnet", e.ignoriert);
    for w in &e.warnungen {
        println!("Achtung: {w}");
    }
    println!("Neue Kategorien: {}", if e.neue_kategorien.is_empty() { "keine".into() } else { e.neue_kategorien.join(", ") });
    println!("-> {}", ausgabe.display());
    Ok(())
}
fn gleiche_datei(a: &Path, b: &Path) -> bool {
    matches!((a.canonicalize(), b.canonicalize()), (Ok(a), Ok(b)) if a == b)
}
