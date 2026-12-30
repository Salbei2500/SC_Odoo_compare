//! Namen vergleichbar machen.
use crate::regeln::{ALIAS, FUELLWOERTER, VERMUTET};
use std::collections::BTreeSet;
use unicode_normalization::{char::canonical_combining_class, UnicodeNormalization};

/// Menge der Woerter eines Namens: Reihenfolge, Anfuehrungszeichen und Gross/Klein spielen keine Rolle.
pub type Worte = BTreeSet<String>;

macro_rules! re {
    ($r:expr) => {{
        static R: std::sync::LazyLock<regex::Regex> = std::sync::LazyLock::new(|| regex::Regex::new($r).unwrap());
        &*R
    }};
}
pub(crate) use re;

pub fn glatt(s: &str) -> String {
    let s: String = s.replace("\\n", " ").nfkd().filter(|c| canonical_combining_class(*c) == 0).collect();
    let s: String = s.to_lowercase().chars().filter(|c| !"’‘'´`".contains(*c)).collect();
    re!(r"\bgray\b").replace_all(&s, "grey").into_owned()
}
pub fn wortliste(s: &str) -> Vec<String> {
    let s = glatt(s);
    re!(r"[\w+]+")
        .find_iter(&s)
        .map(|m| m.as_str())
        .filter(|t| *t != "default" && *t != "9t" && !re!(r"^\d\d_\d\d").is_match(t))
        .map(str::to_owned)
        .collect()
}
pub fn worte(s: &str) -> Worte {
    wortliste(s).into_iter().collect()
}
fn mit_alias(s: &str) -> String {
    ALIAS.iter().fold(glatt(s), |s, (a, b)| s.replace(a, b))
}
/// Alle Woerter, nur die bekannten Schreibvarianten angeglichen
pub fn vereinheitlicht(s: &str) -> Worte {
    worte(&mit_alias(s))
}
/// Wie `worte`, aber ohne Fuellwoerter und mit den bekannten Schreibvarianten vereinheitlicht
pub fn gleichwertig(s: &str) -> Worte {
    let s = re!(r"\bmk iv\b|\bmk i\b").replace_all(&mit_alias(s), " ").replace("raw", "ore");
    worte(&s).into_iter().filter(|w| !FUELLWOERTER.contains(&w.as_str())).collect()
}
/// Noch grosszuegiger: auch vermutete Umbenennungen
pub fn locker(s: &str) -> Worte {
    gleichwertig(&VERMUTET.iter().fold(mit_alias(s), |s, (a, b)| s.replace(a, b)))
}
/// Ein Wort in Anfuehrungszeichen ist die Variante: TBF-4 "Sunspike" Combat Knife -> ("TBF-4 Combat Knife", "Sunspike").
/// Steht es ganz vorn, bleibt der Name ganz.
pub fn zitat(s: &str) -> Option<(String, String)> {
    let c = re!(r#"["“”]([^"“”]+)["“”]"#).captures(s)?;
    let m = c.get(0).unwrap();
    if s[..m.start()].trim().is_empty() {
        return None;
    }
    let rest = format!("{} {}", &s[..m.start()], &s[m.end()..]);
    Some((rest.split_whitespace().collect::<Vec<_>>().join(" "), c[1].trim().to_owned()))
}
/// Entfernt Klammerzusaetze, ausser sie bezeichnen eine echte Variante
pub fn ohne_klammer(s: &str) -> String {
    const ECHT: [&str; 6] = ["modified", "refurbished", "xt", "damaged", "used", "recalled"];
    let (mut aus, mut rest) = (String::new(), s);
    while let Some(i) = rest.find('(') {
        aus.push_str(&rest[..i]);
        let innen = &rest[i + 1..];
        if ECHT.iter().any(|e| innen.to_lowercase().starts_with(e)) {
            aus.push('(');
            rest = innen;
        } else {
            aus.push(' ');
            rest = innen.find(')').map_or("", |j| &innen[j + 1..]);
        }
    }
    aus + rest
}
/// Nur Tippfehler: gleiche Wortzahl, jedes abweichende Wort sehr aehnlich, Zahlen identisch
pub fn aehnlich(a: &Worte, b: &Worte) -> bool {
    let x: Vec<_> = a.difference(b).collect();
    let y: Vec<_> = b.difference(a).collect();
    if x.len() != y.len() || !(1..=2).contains(&x.len()) || a.intersection(b).next().is_none() {
        return false;
    }
    let zahl = |s: &str| s.chars().any(|c| c.is_numeric());
    x.iter().zip(&y).all(|(p, q)| !zahl(p) && !zahl(q) && p.chars().count().min(q.chars().count()) >= 4 && gleichheit(p, q) >= 0.8)
}
/// Ratcliff/Obershelp: 2 * gemeinsame Zeichen / Gesamtlaenge
pub fn gleichheit(a: &str, b: &str) -> f64 {
    fn gemeinsam(a: &[char], b: &[char]) -> usize {
        let (mut bi, mut bj, mut n) = (0, 0, 0);
        for i in 0..a.len() {
            for j in 0..b.len() {
                let k = a[i..].iter().zip(&b[j..]).take_while(|(x, y)| x == y).count();
                if k > n {
                    (bi, bj, n) = (i, j, k);
                }
            }
        }
        if n == 0 { 0 } else { n + gemeinsam(&a[..bi], &b[..bj]) + gemeinsam(&a[bi + n..], &b[bj + n..]) }
    }
    let (a, b): (Vec<_>, Vec<_>) = (a.chars().collect(), b.chars().collect());
    2.0 * gemeinsam(&a, &b) as f64 / (a.len() + b.len()).max(1) as f64
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn varianten_egal_wo_sie_stehen() {
        assert_eq!(worte("Quartz “microTech” Energy SMG"), worte("Quartz Energy SMG microTech"));
        assert_eq!(worte("San'tok.yāi"), worte("SAN’TOK.YAI"));
        assert_eq!(worte("Dark Gray Hat (01_02_03)"), worte("Hat Dark Grey Default"));
    }
    #[test]
    fn zitat_ist_variante() {
        let z = |s| zitat(s).map(|(p, v)| format!("{p}|{v}"));
        assert_eq!(z("TBF-4 \"Sunspike\" Combat Knife").as_deref(), Some("TBF-4 Combat Knife|Sunspike"));
        assert_eq!(z("Emoto “Luminalia” Dashbot").as_deref(), Some("Emoto Dashbot|Luminalia"));
        assert_eq!(z("\"Quantainium\" Water Bottle"), None);
        assert_eq!(z("Combat Knife"), None);
    }
    #[test]
    fn schreibvarianten() {
        assert_eq!(locker("TruDef-Pro Arms Aqua/Black"), locker("TrueDef-Pro Arms Aqua/Black"));
        assert_eq!(locker("Quartz (Raw)"), locker("Quartz (Ore)"));
        assert_eq!(ohne_klammer("Serac (890J)"), "Serac  ");
        assert_eq!(ohne_klammer("Arms (Modified) (x"), "Arms (Modified)  ");
    }
    #[test]
    fn tippfehler_ja_nummern_nein() {
        assert!(aehnlich(&worte("Tailwind Helmet Adrenaline"), &worte("Tailwind Helmet Adrenalin")));
        assert!(!aehnlich(&worte("Cannon M3A"), &worte("Cannon M4A")));
        assert!((gleichheit("abcd", "bcde") - 0.75).abs() < 1e-9);
    }
}
