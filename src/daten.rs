//! Spieldaten laden (GitHub: StarCitizenWiki/scunpacked-data) und auf echte Items eindampfen.
use crate::namen::{re, worte, Worte};
use crate::regeln::*;
use anyhow::{Context, Result};
use serde::{de::DeserializeOwned, Deserialize};
use std::collections::HashMap;
use std::fs::{self, File};
use std::io::{BufReader, Read, Write};
use std::path::Path;

const ROH: &str = "https://raw.githubusercontent.com/StarCitizenWiki/scunpacked-data/master/";
const COMMIT: &str = "https://api.github.com/repos/StarCitizenWiki/scunpacked-data/commits/master";
const DATEIEN: [(&str, &str); 3] =
    [("items.json", "items.json"), ("resources/commodities.json", "commodities.json"), ("ships.json", "ships.json")];
const STAND: &str = "stand.txt";

#[derive(Deserialize, Default)]
struct RohStd {
    #[serde(rename = "Description")]
    beschreibung: Option<String>,
}
#[derive(Deserialize)]
struct RohItem {
    name: Option<String>,
    #[serde(rename = "type")]
    typ: Option<String>,
    #[serde(rename = "subType")]
    subtyp: Option<String>,
    #[serde(rename = "className")]
    klasse: Option<String>,
    size: Option<serde_json::Value>,
    #[serde(rename = "stdItem")]
    std: Option<RohStd>,
}
#[derive(Deserialize)]
struct RohRohstoff {
    #[serde(rename = "Key")]
    key: Option<String>,
    #[serde(rename = "Name")]
    name: Option<String>,
    #[serde(rename = "Description")]
    beschreibung: Option<String>,
    #[serde(rename = "HasDefaultCargoContainers")]
    kisten: Option<bool>,
}
#[derive(Deserialize)]
pub struct Schiff {
    #[serde(rename = "Name")]
    pub name: String,
    #[serde(rename = "Role")]
    pub rolle: Option<String>,
}

#[derive(Clone, Debug)]
pub struct Item {
    pub name: String,
    pub worte: Worte,
    pub typ: String,
    pub subtyp: String,
    pub klasse: String,
    pub groesse: Option<String>,
    pub beschreibung: String,
}
impl Item {
    /// Zeile "Item Type:" aus der Beschreibung
    pub fn itemtyp(&self) -> Option<&str> {
        re!(r"Item Type: *([^\n]+)").captures(&self.beschreibung).map(|c| c.get(1).unwrap().as_str().trim())
    }
    /// Gemeinsamer Klassenstamm aller Farbvarianten einer Waffe
    pub fn wurzel(&self) -> String {
        let k = self.klasse.to_lowercase();
        re!(r"^(.*?_(?:\d\d|s\d))(?:_|$)").captures(&k).map_or_else(|| k.clone(), |c| c[1].to_owned())
    }
}

pub struct Quelle {
    pub items: Vec<Item>,
    pub schiffe: Vec<Schiff>,
    pub rohzahl: usize,
    pub stand: String,
}

pub fn vorhanden(ordner: &Path) -> bool {
    DATEIEN.iter().all(|(_, d)| ordner.join(d).is_file())
}
pub fn stand(ordner: &Path) -> String {
    fs::read_to_string(ordner.join(STAND)).unwrap_or_default().trim().to_owned()
}
/// Standardordner fuer die geladenen Spieldaten
pub fn standardordner() -> std::path::PathBuf {
    let basis = ["LOCALAPPDATA", "XDG_CACHE_HOME"].iter().find_map(std::env::var_os).map(std::path::PathBuf::from);
    basis.or_else(|| Some(Path::new(&std::env::var_os("HOME")?).join(".cache"))).unwrap_or_else(|| ".".into()).join("sc-abgleich")
}

fn lade(url: &str, ziel: &Path, name: &str, melde: &dyn Fn(String)) -> Result<()> {
    let antwort = ureq::get(url).header("User-Agent", "sc-abgleich").call().with_context(|| format!("{name} konnte nicht geladen werden. Internetverbindung prüfen"))?;
    let mut lesen = antwort.into_body().into_with_config().limit(1 << 30).reader();
    // erst in eine Nebendatei: bricht der Download ab, bleiben die alten Daten heil
    let teil = ziel.with_extension("teil");
    let mut datei = File::create(&teil).with_context(|| format!("{} ist nicht beschreibbar", teil.display()))?;
    let (mut puffer, mut n, mut gemeldet) = (vec![0u8; 1 << 16], 0usize, 0usize);
    loop {
        let k = lesen.read(&mut puffer).with_context(|| format!("Download von {name} abgebrochen"))?;
        if k == 0 {
            break;
        }
        datei.write_all(&puffer[..k])?;
        n += k;
        if n >= gemeldet + (2 << 20) {
            gemeldet = n;
            melde(format!("Lade {name}: {} MB", n >> 20));
        }
    }
    datei.sync_all()?;
    drop(datei);
    fs::rename(&teil, ziel)?;
    Ok(())
}
fn stand_aus_commit(json: &str) -> Option<String> {
    let v: serde_json::Value = serde_json::from_str(json).ok()?;
    let c = v.get("commit")?;
    let datum = c.pointer("/committer/date")?.as_str()?.get(..10)?;
    let (j, rest) = datum.split_once('-')?;
    let (m, t) = rest.split_once('-')?;
    let version = c.get("message")?.as_str()?.lines().next()?.trim();
    Some(format!("{t}.{m}.{j} ({version})"))
}
fn json<T: DeserializeOwned>(pfad: &Path) -> Result<T> {
    let f = File::open(pfad).with_context(|| format!("{} fehlt", pfad.display()))?;
    serde_json::from_reader(BufReader::with_capacity(1 << 20, f))
        .with_context(|| format!("{} ist beschädigt. Bitte die Spieldaten neu laden", pfad.display()))
}

impl Quelle {
    pub fn oeffne(ordner: &Path, neu: bool, melde: &dyn Fn(String)) -> Result<Self> {
        fs::create_dir_all(ordner).with_context(|| format!("Ordner {} lässt sich nicht anlegen", ordner.display()))?;
        let mut geladen = false;
        for (url, datei) in DATEIEN {
            let ziel = ordner.join(datei);
            if neu || !ziel.is_file() {
                melde(format!("Lade {datei} …"));
                lade(&format!("{ROH}{url}"), &ziel, datei, melde)?;
                geladen = true;
            }
        }
        if geladen {
            // Der Datenstand ist nur eine Zusatzinfo: klappt die Abfrage nicht, geht es ohne weiter
            let s = ureq::get(COMMIT).header("User-Agent", "sc-abgleich").call().ok();
            let s = s.and_then(|r| r.into_body().read_to_string().ok()).and_then(|j| stand_aus_commit(&j)).unwrap_or_default();
            fs::write(ordner.join(STAND), s)?;
        }
        melde("Lese Spieldaten …".into());
        let roh: Vec<RohItem> = json(&ordner.join("items.json"))?;
        let rohstoffe: Vec<RohRohstoff> = json(&ordner.join("commodities.json"))?;
        let schiffe = json(&ordner.join("ships.json"))?;
        let rohzahl = roh.len();
        Ok(Self { items: echte_items(roh, rohstoffe), schiffe, rohzahl, stand: stand(ordner) })
    }
}

fn echte_items(roh: Vec<RohItem>, rohstoffe: Vec<RohRohstoff>) -> Vec<Item> {
    let mut aus: Vec<Item> = vec![];
    let mut gesehen: HashMap<(Worte, String), usize> = HashMap::new();
    for x in roh {
        let name = x.name.unwrap_or_default().split_whitespace().collect::<Vec<_>>().join(" ");
        let (typ, subtyp, klasse) = (x.typ.unwrap_or_default(), x.subtyp.unwrap_or_default(), x.klasse.unwrap_or_default());
        if name.is_empty() || !typ_erlaubt(&typ) || name_auf_sperrliste(&name) || name_intern(&name) || klasse_intern(&klasse) {
            continue;
        }
        let raus = match typ.as_str() {
            "FlightController" => !name.contains("Blade"),
            "Turret" => ["MannedTurret", "TopTurret", "PDCTurret", "UNDEFINED", "Utility"].contains(&subtyp.as_str()),
            "DockingCollar" => subtyp != "Fuel",
            "Usable" => !["carryable", "flair", "playerdeco"].iter().any(|p| klasse.to_lowercase().starts_with(p)),
            _ => false,
        };
        let w = worte(&name);
        if raus || w.is_empty() {
            continue;
        }
        let bereich = if komponente(&typ).is_some() { typ.clone() } else { String::new() };
        let groesse = x.size.filter(|v| !v.is_null()).map(|v| v.to_string());
        let item = Item { name, worte: w.clone(), typ, subtyp, klasse, groesse, beschreibung: x.std.and_then(|s| s.beschreibung).unwrap_or_default() };
        // gleicher Name = gleiches Item, die kuerzeste Klasse gewinnt
        match gesehen.get(&(w.clone(), bereich.clone())) {
            Some(&i) => {
                if item.klasse.chars().count() < aus[i].klasse.chars().count() {
                    aus[i] = item;
                }
            }
            None => {
                gesehen.insert((w, bereich), aus.len());
                aus.push(item);
            }
        }
    }
    for c in rohstoffe {
        let roh = c.name.unwrap_or_default();
        let name = re!(r"<[^>]*>").replace_all(&roh, "").trim().to_owned();
        if name.is_empty() || roh.contains("PLACEHOLDER") || name_auf_sperrliste(&name) || re!("Cryptokey|Envelope").is_match(&name) {
            continue;
        }
        let w = worte(&name);
        match gesehen.get(&(w.clone(), String::new())) {
            Some(&i) => {
                if ["Cargo", "Misc"].contains(&aus[i].typ.as_str()) {
                    aus[i].typ = "Commodity".into();
                }
            }
            None if c.kisten == Some(true) => {
                gesehen.insert((w.clone(), String::new()), aus.len());
                aus.push(Item {
                    name, worte: w, typ: "Commodity".into(), subtyp: String::new(), klasse: c.key.unwrap_or_default(),
                    groesse: None, beschreibung: c.beschreibung.unwrap_or_default(),
                });
            }
            None => {}
        }
    }
    aus
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn stand_lesbar() {
        let j = r#"{"commit":{"committer":{"date":"2026-12-27T12:14:07Z"},"message":"5.0.0-LIVE.13486822\n\nx"}}"#;
        assert_eq!(stand_aus_commit(j).unwrap(), "27.12.2026 (5.0.0-LIVE.13486822)");
        assert!(stand_aus_commit("{}").is_none());
    }
    fn roh(name: &str, typ: &str, klasse: &str) -> RohItem {
        RohItem { name: Some(name.into()), typ: Some(typ.into()), subtyp: None, klasse: Some(klasse.into()), size: None, std: None }
    }
    #[test]
    fn interne_objekte_fallen_raus() {
        let l = vec![
            roh("<= PLACEHOLDER =>", "Misc", "a"), roh("Bracer", "Cooler", "cool_bracer_lang"), roh("Bracer", "Cooler", "cool_bracer"),
            roh("Bracer", "Shield", "s"), roh("Metamaterial Test #146", "Misc", "m"), roh("Laser Test", "Misc", "t"), roh("Seat", "Seat", "x"),
        ];
        let i = echte_items(l, vec![]);
        assert_eq!(i.iter().map(|i| i.klasse.as_str()).collect::<Vec<_>>(), ["cool_bracer", "s", "m"]);
    }
}
