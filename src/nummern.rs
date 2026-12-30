//! Einmal vergebene External IDs merken. Sonst bekaeme ein Item nach einem Patch oder einer anderen Entscheidung
//! eine neue ID, und ein zweiter Import wuerde in Odoo fremde Eintraege ueberschreiben.
use crate::liste::max_id;
use crate::namen::glatt;
use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::fs;
use std::path::Path;

#[derive(Serialize, Deserialize, Default, Clone, Debug, PartialEq)]
#[serde(default)]
pub struct Nummern {
    pub produkte: BTreeMap<String, String>,
    pub attribute: BTreeMap<String, String>,
    pub werte: BTreeMap<String, String>,
    pub kategorien: BTreeMap<String, String>,
    /// Hoechste Nummer je Praefix, die in Odoo gesehen wurde: dort vergebene IDs sind auch fuer die Liste tabu
    pub odoo: BTreeMap<String, u64>,
}
const DATEI: &str = "vergebene-ids.json";

pub fn produkt(name: &str, kategorie: &str) -> String {
    format!("{kategorie}|{}", glatt(name))
}
pub fn wert(attribut: &str, wert: &str) -> String {
    format!("{attribut}|{}", glatt(wert))
}
impl Nummern {
    pub fn lade(ordner: &Path) -> Self {
        fs::read_to_string(ordner.join(DATEI)).ok().and_then(|t| serde_json::from_str(&t).ok()).unwrap_or_default()
    }
    pub fn ergaenze(&mut self, neu: &Self) {
        for (a, b) in [(&mut self.produkte, &neu.produkte), (&mut self.attribute, &neu.attribute), (&mut self.werte, &neu.werte), (&mut self.kategorien, &neu.kategorien)] {
            a.extend(b.iter().map(|(k, v)| (k.clone(), v.clone())));
        }
        for (k, v) in &neu.odoo {
            let alt = self.odoo.entry(k.clone()).or_default();
            *alt = (*alt).max(*v);
        }
    }
    /// Hoechste Nummer, die mit diesem Praefix schon vergeben wurde
    pub fn hoechste(&self, praefix: &str) -> u64 {
        let alle = [&self.produkte, &self.attribute, &self.werte, &self.kategorien].into_iter().flat_map(BTreeMap::values);
        max_id(alle.map(String::as_str).filter(|v| v.starts_with(praefix))).max(self.odoo.get(praefix).copied().unwrap_or(0))
    }
    /// Zu den schon gespeicherten dazulegen
    pub fn merke(&self, ordner: &Path) -> Result<()> {
        let mut alle = Self::lade(ordner);
        alle.ergaenze(self);
        let (ziel, teil) = (ordner.join(DATEI), ordner.join("vergebene-ids.teil"));
        fs::create_dir_all(ordner).and_then(|()| fs::write(&teil, serde_json::to_string_pretty(&alle)?)).and_then(|()| fs::rename(&teil, &ziel)).with_context(|| format!("Die vergebenen IDs lassen sich nicht in {} speichern", ziel.display()))
    }
}
