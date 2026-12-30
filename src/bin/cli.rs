use sc_abgleich::{google, Herkunft};
use std::path::{Path, PathBuf};
use std::process::ExitCode;

const HILFE: &str = "Star-Citizen-Abgleich: findet Items, die in der Odoo-Liste noch fehlen.

Aufruf: sc-abgleich-cli [LISTE] [-o Fehlende_Items.xlsx] [--daten ORDNER] [--neu]

  LISTE                 Google-Sheets-Link oder Excel-Datei
                        (Standard: das beim Bauen voreingestellte Google Sheet)
  -o, --ausgabe DATEI   Zieldatei (Standard: Fehlende_Items.xlsx)
      --daten ORDNER    Ablage der Spieldaten (Standard: Cache-Ordner des Benutzers)
      --neu             Spieldaten frisch laden, z. B. nach einem Patch";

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
    let (mut liste, mut ausgabe, mut daten, mut neu) = (None, PathBuf::from("Fehlende_Items.xlsx"), sc_abgleich::daten::standardordner(), false);
    let mut args = std::env::args_os().skip(1);
    while let Some(a) = args.next() {
        let mut wert = || args.next().map(PathBuf::from).ok_or_else(|| anyhow::anyhow!("Nach {} fehlt ein Wert", a.to_string_lossy()));
        match a.to_str() {
            Some("-h" | "--help") => {
                println!("{HILFE}");
                return Ok(());
            }
            Some("-o" | "--ausgabe") => ausgabe = wert()?,
            Some("--daten") => daten = wert()?,
            Some("--neu") => neu = true,
            Some(s) if s.starts_with('-') => anyhow::bail!("Unbekannte Option {s}\n\n{HILFE}"),
            _ if liste.is_some() => anyhow::bail!("Bitte nur eine Liste angeben"),
            _ => liste = Some(PathBuf::from(a)),
        }
    }
    let liste = match liste {
        None if google::STANDARD.is_empty() => anyhow::bail!("Bitte einen Google-Sheets-Link oder eine Excel-Datei angeben\n\n{HILFE}"),
        None => Herkunft::Google(google::STANDARD.into()),
        Some(p) => match p.to_str() {
            Some(s) if s.starts_with("http://") || s.starts_with("https://") || s.starts_with("docs.google.com/") => Herkunft::Google(s.into()),
            _ if gleiche_datei(&p, &ausgabe) => anyhow::bail!("Die Ausgabe würde deine Liste überschreiben. Bitte mit -o einen anderen Namen wählen"),
            _ => Herkunft::Datei(p),
        },
    };
    let e = sc_abgleich::vergleiche(&liste, &daten, neu, &|t| eprintln!("{t}"))?;
    e.speichere(&ausgabe)?;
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
