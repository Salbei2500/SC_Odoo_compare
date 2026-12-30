//! API-Schluessel und den Schluessel fuers Google Sheet merken: unter Windows in der Anmeldeinformationsverwaltung, nie in einer Datei.
#[cfg(windows)]
mod speicher {
    fn eintrag(url: &str) -> Option<keyring::Entry> {
        keyring::Entry::new("sc-abgleich Odoo", url).ok()
    }
    pub fn lies(url: &str) -> Option<String> {
        eintrag(url)?.get_password().ok()
    }
    pub fn merke(url: &str, schluessel: &str) -> bool {
        eintrag(url).is_some_and(|e| e.set_password(schluessel).is_ok())
    }
    pub fn vergiss(url: &str) {
        if let Some(e) = eintrag(url) {
            let _ = e.delete_credential();
        }
    }
    pub const MOEGLICH: bool = true;
}
#[cfg(not(windows))]
mod speicher {
    pub fn lies(_: &str) -> Option<String> {
        None
    }
    pub fn merke(_: &str, _: &str) -> bool {
        false
    }
    pub fn vergiss(_: &str) {}
    pub const MOEGLICH: bool = false;
}
pub use speicher::*;
