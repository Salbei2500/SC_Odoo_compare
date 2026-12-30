# Star-Citizen-Abgleich

Vergleicht eine Odoo-Artikelliste (Excel) mit den ausgelesenen Star-Citizen-Spieldaten und schreibt alles, was fehlt, als Excel im selben Schema.

## Benutzen

1. `sc-abgleich.exe` starten.
2. Link zum Google Sheet eintragen. Die App merkt ihn sich und lädt die Liste bei jedem Abgleich frisch. Das Sheet muss für „Jeder, der über den Link verfügt“ freigegeben sein. Alternativ „Excel-Datei“ wählen (ganze Mappe).
3. „Abgleich starten“. Beim ersten Mal werden rund 125 MB Spieldaten geladen. Nach einem Patch „Spieldaten neu laden“ anhaken.
4. „Excel speichern …“.

Die App liest das Sheet nur. Neue Items müssen dort nachgetragen werden, sonst erscheinen sie beim nächsten Abgleich wieder als fehlend.

Die Spieldaten liegen unter `%LOCALAPPDATA%\sc-abgleich` und können jederzeit gelöscht werden.

## Blatt „Ignore“

Heißt ein Item in Odoo anders als im Spiel, trägt man es im Blatt „Ignore“ der Liste ein. Es gilt dann als vorhanden und erscheint weder unter „Prüfen“ noch als fehlend.

| Name im Spiel | Name Odoo | External ID |
|---|---|---|
| Calva Helmet Daybreaker | Calva Racing Helmet Daybreaker | |

- Der Name im Spiel ist Pflicht. Odoo-Name (Produkt und Variante) und External ID (`productid…` oder `variantID…`) sind freiwillig.
- Die ersten drei Spalten der Ergebnisblätter „Prüfen“ und „Andere Schreibweise“ lassen sich direkt hineinkopieren.
- Tippfehler im Blatt und doppelte External IDs meldet das Programm unter „Auffällig in deiner Liste“.

## Kommandozeile

    sc-abgleich-cli                         # beim Bauen voreingestelltes Google Sheet
    sc-abgleich-cli "https://docs.google.com/spreadsheets/d/…"
    sc-abgleich-cli Liste.xlsx -o Fehlende_Items.xlsx
    sc-abgleich-cli --neu                   # Spieldaten frisch laden

## Selbst bauen

Braucht Rust ab 1.95 (https://rustup.rs).

    cargo build --release
    cargo test

Ein Google Sheet lässt sich beim Bauen fest voreinstellen:

    # PowerShell
    $env:SC_ABGLEICH_LISTE = "https://docs.google.com/spreadsheets/d/…/edit"; cargo build --release

Unter Windows braucht die TLS-Bibliothek zusätzlich die „C++ Build Tools“ von Visual Studio.

## Wie Varianten erkannt werden

- Steckt ein vorhandenes Produkt derselben Kategorie vollständig im Namen, wird der Rest zur Variante, auch mitten im Namen: „Aztalan Bloodbath Arms“ → „Aztalan Arms“ + „Bloodbath“.
- Gibt es das Produkt noch nicht, wird es mit der Variante neu angelegt: „Odyssey Helmet“ + „Tan“.
- Ein Wort in Anführungszeichen ist die Variante: `TBF-4 "Sunspike" Combat Knife` → „TBF-4 Combat Knife“ + „Sunspike“. Ausnahme sind Beinamen von Schiffswaffen und Torpedos wie `M2C "Swarm"`.
- „Default“ ist das Grundprodukt ohne weiteren Namen: „TrueDef-Pro Arms“ entspricht „TruDef-Pro Arms“ mit „Default“.
- Modellnummern trennen Produkte: „Odyssey II Helmet“ ist keine Variante von „Odyssey Helmet“.
- Das gilt für Rüstung, Kleidung, Handwaffen, Aufsätze und Skins. Schiffe, Bauteile, Raketen und Magazine bleiben eigene Produkte.

## Regeln anpassen

Alles Inhaltliche steht in `src/regeln.rs`: welche Item-Typen zählen, Kategorien, Sperrliste und bekannte Schreibvarianten (`ALIAS`, unsichere in `VERMUTET`).

| Datei | Aufgabe |
|---|---|
| `src/regeln.rs` | Einstellungen |
| `src/namen.rs` | Namen vergleichbar machen |
| `src/google.rs` | Google Sheet laden, voreingestellter Link |
| `src/liste.rs` | Odoo-Liste einlesen |
| `src/daten.rs` | Spieldaten laden und filtern |
| `src/abgleich.rs` | Vergleich, Trennung in Produkt und Variante |
| `src/ausgabe.rs` | IDs vergeben, Excel schreiben |
| `src/main.rs` | Fenster |
| `src/bin/cli.rs` | Kommandozeile |

Quelle der Spieldaten: https://github.com/StarCitizenWiki/scunpacked-data
