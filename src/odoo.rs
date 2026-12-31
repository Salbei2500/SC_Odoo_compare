//! Zugriff auf Odoo: JSON-2 ab Odoo 19, JSON-RPC fuer aeltere Versionen.
//! Geschrieben wird nur mit `importiere`, alles andere liest.
use anyhow::{anyhow, bail, Context, Result};
use serde_json::{json, Map, Value};
use std::collections::{HashMap, HashSet};
use std::time::Duration;

#[derive(Clone, Default)]
pub struct Zugang {
    /// z. B. https://firma.odoo.com
    pub url: String,
    pub datenbank: String,
    /// Nur bis Odoo 18 noetig
    pub benutzer: String,
    pub schluessel: String,
}

enum Weg {
    Json2,
    /// Benutzer-ID aus der Anmeldung
    Rpc(i64),
}
pub struct Odoo {
    zugang: Zugang,
    weg: Weg,
    agent: ureq::Agent,
    pub version: String,
    kontext: Value,
}

/// Datensatz aus Odoo
pub type Satz = Map<String, Value>;

/// Nur Schema und Host: aus "https://firma.odoo.com/odoo/products" wird "https://firma.odoo.com"
pub fn adresse(url: &str) -> Result<String> {
    let u = url.trim();
    if u.is_empty() {
        bail!("Bitte die Adresse deines Odoo eintragen, z. B. https://firma.odoo.com");
    }
    let (schema, rest) = u.split_once("://").unwrap_or(("https", u));
    let host = rest.split(['/', '?', '#']).next().unwrap_or("");
    if host.is_empty() || host.contains(['@', ' ']) {
        bail!("„{u}“ ist keine gültige Adresse");
    }
    let name = host.rsplit_once(':').map_or(host, |(h, _)| h);
    match schema.to_ascii_lowercase().as_str() {
        "https" => {}
        "http" if ["localhost", "127.0.0.1", "[::1]"].contains(&name) => {}
        "http" => bail!("Die Adresse muss mit https:// beginnen, sonst ginge der API-Schlüssel unverschlüsselt übers Netz"),
        _ => bail!("„{u}“ ist keine gültige Adresse"),
    }
    Ok(format!("{}://{host}", schema.to_ascii_lowercase()))
}

const LESEND: [&str; 5] = ["search_read", "search_count", "fields_get", "context_get", "get_external_id"];
const IMPORT: &str = "load";
const SEITE: usize = 2000;

impl Odoo {
    pub fn verbinde(zugang: &Zugang) -> Result<Self> {
        let mut zugang = zugang.clone();
        zugang.url = adresse(&zugang.url)?;
        for f in [&mut zugang.datenbank, &mut zugang.benutzer, &mut zugang.schluessel] {
            *f = f.trim().to_owned();
        }
        if zugang.schluessel.is_empty() {
            bail!("Bitte den API-Schlüssel eintragen");
        }
        // Keine Weiterleitungen: der Schluessel soll nur an die eingetragene Adresse gehen
        let agent: ureq::Agent = ureq::Agent::config_builder().timeout_global(Some(Duration::from_secs(180))).max_redirects(0).http_status_as_error(false).build().into();
        let mut o = Self { zugang, weg: Weg::Json2, agent, version: String::new(), kontext: json!({}) };
        let haupt = o.finde_version()?;
        if haupt < 19 {
            if o.zugang.datenbank.is_empty() || o.zugang.benutzer.is_empty() {
                bail!("Dein Odoo hat Version {}. Dafür werden auch Datenbank und Benutzer (Login) gebraucht", o.version);
            }
            let z = &o.zugang;
            let uid = o.rpc("common", "login", json!([z.datenbank, z.benutzer, z.schluessel]))?;
            o.weg = Weg::Rpc(uid.as_i64().ok_or_else(|| anyhow!("Anmeldung abgelehnt. Bitte Datenbank, Benutzer und API-Schlüssel prüfen"))?);
        }
        let k = o.ruf("res.users", "context_get", json!({}))?;
        o.kontext = json!({ "lang": k.get("lang").cloned().unwrap_or(json!("en_US")), "active_test": false });
        Ok(o)
    }
    fn finde_version(&mut self) -> Result<i64> {
        let neu = self.agent.get(format!("{}/web/version", self.zugang.url)).call().with_context(|| format!("{} ist nicht erreichbar", self.zugang.url))?;
        if let Some(ziel) = neu.headers().get("location").and_then(|l| l.to_str().ok()).filter(|l| l.starts_with("http") && !l.starts_with(&self.zugang.url)) {
            bail!("Die Adresse leitet weiter nach {}. Bitte diese Adresse eintragen", adresse(ziel).unwrap_or_else(|_| ziel.into()));
        }
        let mut v = (neu.status() == 200).then(|| neu.into_body().read_json::<Value>().ok()).flatten().filter(|v| v.get("version_info").is_some());
        if v.is_none() {
            let a = self.agent.post(format!("{}/web/webclient/version_info", self.zugang.url)).send_json(json!({ "jsonrpc": "2.0", "params": {} }))?;
            v = a.into_body().read_json::<Value>().ok().and_then(|v| v.get("result").cloned());
        }
        let v = v.ok_or_else(|| anyhow!("Unter {} antwortet kein Odoo", self.zugang.url))?;
        let info = v.get("version_info").or_else(|| v.get("server_version_info"));
        // SaaS-Versionen melden sich als "saas~19"
        let haupt = info.and_then(|i| i.get(0)).and_then(|h| h.as_i64().or_else(|| h.as_str()?.chars().filter(char::is_ascii_digit).collect::<String>().parse().ok()));
        self.version = v.get("version").or_else(|| v.get("server_version")).and_then(Value::as_str).unwrap_or("?").to_owned();
        haupt.ok_or_else(|| anyhow!("Die Odoo-Version ist nicht erkennbar"))
    }
    fn rpc(&self, dienst: &str, methode: &str, args: Value) -> Result<Value> {
        let inhalt = json!({ "jsonrpc": "2.0", "method": "call", "params": { "service": dienst, "method": methode, "args": args } });
        let a = self.agent.post(format!("{}/jsonrpc", self.zugang.url)).header("User-Agent", "sc-abgleich").send_json(inhalt).context("Odoo antwortet nicht")?;
        let status = a.status();
        let mut v: Value = a.into_body().into_with_config().limit(500 << 20).read_json().with_context(|| format!("Unerwartete Antwort von Odoo (HTTP {status})"))?;
        if let Some(f) = v.get("error") {
            bail!(fehlertext(f.get("data").unwrap_or(f)));
        }
        Ok(v.get_mut("result").map(Value::take).unwrap_or(Value::Null))
    }
    fn ruf(&self, modell: &str, methode: &str, mut args: Value) -> Result<Value> {
        assert!(LESEND.contains(&methode) || methode == IMPORT, "Aufruf nicht vorgesehen");
        if args.get("context").is_none() && self.kontext.as_object().is_some_and(|k| !k.is_empty()) {
            args["context"] = self.kontext.clone();
        }
        match self.weg {
            Weg::Rpc(uid) => {
                let z = &self.zugang;
                let ids = args.as_object_mut().and_then(|a| a.remove("ids")).map_or(json!([]), |i| json!([i]));
                self.rpc("object", "execute_kw", json!([z.datenbank, uid, z.schluessel, modell, methode, ids, args]))
            }
            Weg::Json2 => {
                let sende = || {
                    let mut r = self.agent.post(format!("{}/json/2/{modell}/{methode}", self.zugang.url)).header("User-Agent", "sc-abgleich").header("Authorization", format!("bearer {}", self.zugang.schluessel));
                    if !self.zugang.datenbank.is_empty() {
                        r = r.header("X-Odoo-Database", &self.zugang.datenbank);
                    }
                    r.send_json(&args).context("Odoo antwortet nicht")
                };
                let mut a = sende()?;
                // "Zu viele Anfragen": der Aufruf wurde nicht ausgefuehrt, kurz warten und wiederholen
                for pause in [2, 5, 15, 30] {
                    if a.status() != 429 {
                        break;
                    }
                    std::thread::sleep(Duration::from_secs(pause));
                    a = sende()?;
                }
                let status = a.status().as_u16();
                let koerper = a.into_body().into_with_config().limit(500 << 20).read_to_vec().context("Die Antwort von Odoo ist abgebrochen")?;
                let v: Option<Value> = serde_json::from_slice(&koerper).ok();
                match (status, v) {
                    (200, Some(v)) => Ok(v),
                    (401, _) => bail!("Odoo lehnt den API-Schlüssel ab. Ist er abgelaufen oder für eine andere Datenbank?"),
                    (404, None) => bail!("Odoo findet die Datenbank nicht. Bitte den Namen der Datenbank eintragen oder prüfen"),
                    (_, Some(v)) => bail!(fehlertext(&v)),
                    (s, None) => bail!("Unerwartete Antwort von Odoo (HTTP {s})"),
                }
            }
        }
    }
    /// Datensaetze anlegen oder aendern, erkannt an der External ID. Entweder klappen alle oder keiner.
    /// Rueckgabe: None = geschrieben, sonst die Fehlermeldung. Err: Verbindung oder Rechte, weitermachen ist zwecklos.
    pub fn importiere(&self, modell: &str, felder: &[&str], zeilen: &[Vec<&str>]) -> Result<Option<String>> {
        // Ohne "active_test": archivierte Eintraege duerfen beim Zuordnen ueber den Namen nicht mitspielen
        let kontext = json!({ "lang": self.sprache(), "import_file": true });
        let r = match self.ruf(modell, IMPORT, json!({ "fields": felder, "data": zeilen, "context": kontext })) {
            Ok(r) => r,
            Err(e) if e.to_string().starts_with(FEHLER) => return Ok(Some(e.to_string().trim_start_matches(FEHLER).trim_start_matches(": ").to_owned())),
            Err(e) => return Err(e),
        };
        if r.get("ids").and_then(Value::as_array).is_some_and(|i| i.len() == zeilen.len()) {
            return Ok(None);
        }
        let texte: Vec<&str> = r.get("messages").and_then(Value::as_array).into_iter().flatten().filter_map(|m| m.get("message")?.as_str()).take(3).collect();
        Ok(Some(if texte.is_empty() { "Odoo hat den Datensatz ohne Begründung abgelehnt".into() } else { texte.join(" ").replace('\n', " ") }))
    }
    pub fn sprache(&self) -> String {
        self.kontext["lang"].as_str().unwrap_or("en_US").to_owned()
    }
    /// Welche dieser Felder gibt es in diesem Odoo?
    pub fn felder(&self, modell: &str, felder: &[&str]) -> Result<Vec<String>> {
        let v = self.ruf(modell, "fields_get", json!({ "allfields": felder, "attributes": ["type"] }))?;
        Ok(felder.iter().filter(|f| v.get(**f).is_some()).map(|f| f.to_string()).collect())
    }
    /// Englische Bezeichnungen eines Auswahlfelds: technischer Wert -> Anzeige. Der Odoo-Import versteht sie in jeder Sprache.
    pub fn auswahl(&self, modell: &str, feld: &str) -> Result<HashMap<String, String>> {
        let v = self.ruf(modell, "fields_get", json!({ "allfields": [feld], "attributes": ["selection"], "context": { "lang": "en_US" } }))?;
        let paare = v.pointer(&format!("/{feld}/selection")).and_then(Value::as_array).cloned().unwrap_or_default();
        Ok(paare.iter().filter_map(|p| Some((p.get(0)?.as_str()?.to_owned(), p.get(1)?.as_str()?.to_owned()))).collect())
    }
    /// Alle Datensaetze, seitenweise
    pub fn lies(&self, modell: &str, bedingung: Value, felder: &[String]) -> Result<Vec<Satz>> {
        let mut alle: Vec<Satz> = vec![];
        loop {
            let mut b = bedingung.as_array().cloned().unwrap_or_default();
            // ueber die ID blaettern, damit nichts fehlt oder doppelt kommt, wenn gleichzeitig jemand arbeitet
            b.push(json!(["id", ">", alle.last().and_then(|s| s["id"].as_i64()).unwrap_or(0)]));
            let v = self.ruf(modell, "search_read", json!({ "domain": b, "fields": felder, "limit": SEITE, "order": "id" }))?;
            let Value::Array(seite) = v else { bail!("Unerwartete Antwort von Odoo bei {modell}") };
            let n = seite.len();
            alle.extend(seite.into_iter().filter_map(|s| match s {
                Value::Object(o) => Some(o),
                _ => None,
            }));
            if n < SEITE {
                return Ok(alle);
            }
        }
    }
    /// Datensatz-ID -> External IDs. Importierte IDs stehen ohne den Zusatz "__import__.".
    pub fn external_ids(&self, modell: &str, ids: &[i64]) -> Result<HashMap<i64, Vec<String>>> {
        let mut aus: HashMap<i64, Vec<String>> = HashMap::new();
        let kurz = |modul: &str, name: &str| if ["__import__", ""].contains(&modul) { name.to_owned() } else { format!("{modul}.{name}") };
        let felder = ["module", "name", "res_id"].map(str::to_owned);
        match self.lies("ir.model.data", json!([["model", "=", modell]]), &felder) {
            Ok(l) => {
                let vorhanden: HashSet<i64> = ids.iter().copied().collect();
                for s in l {
                    let id = s["res_id"].as_i64().unwrap_or(0);
                    if vorhanden.contains(&id) {
                        aus.entry(id).or_default().push(kurz(s["module"].as_str().unwrap_or(""), s["name"].as_str().unwrap_or("")));
                    }
                }
            }
            // Ohne das Recht "Zugriffsrechte" ist die Tabelle gesperrt, die einzelnen IDs verraet Odoo trotzdem
            Err(e) if e.to_string().starts_with(KEIN_RECHT) => {
                for teil in ids.chunks(1000) {
                    let v = self.ruf(modell, "get_external_id", json!({ "ids": teil }))?;
                    for (id, x) in v.as_object().into_iter().flatten() {
                        if let (Ok(id), Some(x)) = (id.parse(), x.as_str().filter(|x| !x.is_empty())) {
                            let (m, n) = x.split_once('.').unwrap_or(("", x));
                            aus.entry(id).or_default().push(kurz(m, n));
                        }
                    }
                }
            }
            Err(e) => return Err(e),
        }
        Ok(aus)
    }
}

const FEHLER: &str = "Odoo meldet einen Fehler";
const KEIN_RECHT: &str = "Dem Odoo-Benutzer fehlt ein Zugriffsrecht";
fn fehlertext(v: &Value) -> String {
    let t = |k: &str| v.get(k).and_then(Value::as_str).unwrap_or("");
    let (name, text) = (t("name"), t("message"));
    if name.ends_with("AccessError") {
        format!("{KEIN_RECHT}: {}", text.lines().next().unwrap_or(""))
    } else if name.ends_with("AccessDenied") {
        "Anmeldung abgelehnt. Bitte Benutzer und API-Schlüssel prüfen".into()
    } else {
        format!("{FEHLER}: {}", if text.is_empty() { name } else { text })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn adressen() {
        for (a, b) in [("firma.odoo.com", "https://firma.odoo.com"), (" https://firma.odoo.com/odoo/products?x=1 ", "https://firma.odoo.com"), ("http://localhost:8069/web", "http://localhost:8069")] {
            assert_eq!(adresse(a).unwrap(), b);
        }
        for a in ["", "http://firma.odoo.com", "http://localhost.boese.de", "ftp://x.de", "https://a@b.de", "https://"] {
            assert!(adresse(a).is_err(), "{a}");
        }
    }
}
