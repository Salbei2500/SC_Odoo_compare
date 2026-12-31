# Star-Citizen-Abgleich

Vergleicht eine Odoo-Artikelliste (Excel) mit den ausgelesenen Star-Citizen-Spieldaten und schreibt alles, was fehlt, als Excel im selben Schema. Auf Wunsch prüft das Programm auch, ob Odoo selbst zur Liste passt.

## Benutzen

1. `sc-abgleich.exe` starten.
2. Link zum Google Sheet eintragen. Die App merkt ihn sich und lädt die Liste bei jedem Abgleich frisch. Das Sheet muss für „Jeder, der über den Link verfügt“ freigegeben sein. Alternativ „Excel-Datei“ wählen (ganze Mappe).
3. „Abgleich starten“. Beim ersten Mal werden rund 125 MB Spieldaten geladen. Nach einem Patch „Spieldaten neu laden“ anhaken.
4. Bei Bedarf entscheiden, was mit einzelnen Einträgen passiert (siehe unten).
5. „Excel speichern …“.

Neue Items müssen ins Sheet, sonst erscheinen sie beim nächsten Abgleich wieder als fehlend. Das geht von Hand oder automatisch über den Bereich „Google Sheet“.

Alle Daten liegen unter `%LOCALAPPDATA%\sc-abgleich`. Die Spieldaten (`items.json` usw.) können jederzeit gelöscht werden. Behalten solltest du `entscheidungen.json` und `vergebene-ids.json`: Darin stehen deine Entscheidungen und die schon vergebenen External IDs.

## Entscheiden, was ein Eintrag ist

Zu jedem fehlenden oder unklaren Eintrag macht das Programm einen Vorschlag. Zeile anklicken, unten ändern, „Übernehmen“:

| Entscheidung | Ergebnis in der Excel |
|---|---|
| Neues Produkt | Zeile in Products, bei Varianten dazu ein neues Attribut in Attributes & Variants |
| Variante eines vorhandenen Produkts | neuer Wert in Attributes & Variants (das Attribut wird erweitert oder angelegt) und Zeile in Products Ergänzung |
| Name anpassen | das Item steht schon in der Liste, nur unter falschem Namen: neuer Name im Blatt Umbenennungen, dazu Importzeilen in Products Korrektur oder Attributes & Variants. Die External ID bleibt gleich |
| Ignore-Liste | gelbe Zeile im Blatt Ignore, zum Kopieren in die eigene Liste |
| Offen lassen | nur eine Erinnerung im Blatt Prüfen |

„Name anpassen“ gibt es bei „Prüfen“ und „Andere Schreibweise“. Die neuen Namen gehören auch in die eigene Liste, sonst erscheinen die Items wieder.

Mit Strg oder Umschalt lassen sich mehrere Einträge auf einmal entscheiden. Ein Stern heißt: weicht vom Vorschlag ab.

Das Häkchen „Bestätigt“ zeigt, was schon geprüft ist. „Übernehmen“ setzt es automatisch, „Nur bestätigen“ hakt markierte Einträge ab, ohne etwas zu ändern. Nach „Bestätigt“ und „Noch nicht bestätigt“ lässt sich filtern. Entscheidungen und Häkchen bleiben gespeichert.

## Ins Google Sheet schreiben

Im Bereich „Google Sheet“ zeigt eine Vorschau jede Änderung, bevor sie geschrieben wird. Wählbar sind nur markierte Einträge, nur bestätigte oder alle Vorschläge.

Einmal einrichten:

1. „Skript kopieren“. Im Sheet unter „Erweiterungen“ > „Apps Script“ einfügen und speichern.
2. „Bereitstellen“ > „Neue Bereitstellung“ > „Web-App“, ausführen als „Ich“, Zugriff „Jeder“.
3. Die Web-App-URL ins Programm einfügen und „Verbindung prüfen“.

Das Skript nimmt nur Anfragen mit dem geheimen Schlüssel an, den das Programm erzeugt hat. Unter Windows liegt er in der Anmeldeinformationsverwaltung. Hat sich das Sheet seit dem Abgleich an einer betroffenen Stelle geändert, schreibt das Skript nichts. Einen alten Stand holt „Datei“ > „Versionsverlauf“ im Sheet zurück.

Vor dem Schreiben prüft das Programm alle External IDs über alle Blätter: doppelte, fehlende, solche mit Leerzeichen oder Umbruch und Verweise auf Varianten, die es nicht gibt. „IDs automatisch anpassen“ vergibt freie Nummern und zieht die Verweise in Products mit um. Bei doppelten IDs wählt man, welcher Eintrag sie behält. Das sollte der sein, der in Odoo schon unter dieser ID steht.

## Abgleich mit Odoo

Liest Kategorien, Tags, Attribute, Varianten und Produkte über die Odoo-Schnittstelle und vergleicht sie mit der Liste. Der Vergleich selbst ändert nichts in Odoo. Die Excel enthält nur die Abweichungen: ein Blatt „Abweichungen“ mit allen Unterschieden und je ein Blatt mit den Zeilen zum Import.

Gebraucht werden die Adresse und ein API-Schlüssel (in Odoo im eigenen Profil unter „Sicherheit“). Bis Odoo 18 kommen Datenbank und Benutzer dazu. Unter Windows kann der Schlüssel in der Anmeldeinformationsverwaltung gemerkt werden, sonst wird er nirgends gespeichert.

| Art | Bedeutung |
|---|---|
| Fehlt in Odoo | steht in der Liste, nicht in Odoo |
| Falsch in Odoo | Name, Kategorie, Tags oder Varianten weichen ab, der Import korrigiert es |
| Von Hand klären | lässt sich nicht sicher importieren, z. B. andere External ID oder doppelte Attributzeile |
| Nur in Odoo | steht in Odoo, aber nicht in der Liste |

Was in Odoo archiviert ist, wird übergangen. Gemeldet wird es nur, wenn daneben ein sichtbarer Eintrag mit demselben Namen steht und die External ID der Liste am archivierten hängt.

### Direkt in Odoo schreiben

Alles unter „Fehlt“ und „Falsch“ lässt sich ankreuzen und mit „In Odoo schreiben …“ übertragen, nach einer Rückfrage.

- Was ein Eintrag braucht (Kategorie, Tags, Attribut, Varianten), kommt automatisch mit.
- Es wird nur angelegt und korrigiert, nie gelöscht. Varianten und Tags, die es nur in Odoo gibt, bleiben erhalten.
- Vor dem Schreiben liest das Programm Odoo neu. Was sich seit dem Vergleich geändert hat, wird übersprungen.
- Lehnt Odoo einen Eintrag ab, stehen Name und Grund da, die anderen werden trotzdem geschrieben. „Anhalten“ stoppt nach dem laufenden Schritt.
- Neue Einträge aus dem Spielvergleich sind nur dabei, wenn sie bestätigt sind. Das lässt sich abwählen.
- Der Odoo-Benutzer des API-Schlüssels muss Produkte anlegen dürfen. Rückgängig machen geht nicht automatisch, vor größeren Mengen also eine Sicherung machen.

### Excel importieren

Beim Import der Excel beachten:

- Reihenfolge wie im Blatt „Hinweise“.
- Alle Spalten müssen zugeordnet sein, vor allem jede „External ID“.
- Für „Products Ergänzung“ vorher den Entwicklermodus einschalten. Nur dann gibt es das Feld „Product Attributes / Database ID“, ohne das Odoo doppelte Attributzeilen anlegt.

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

    # PowerShell: Liste mit Odoo vergleichen
    $env:SC_ODOO_KEY = "…"; sc-abgleich-cli Liste.xlsx --odoo https://firma.odoo.com --mit-spiel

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
| `src/entscheidung.rs` | Vorschläge und eigene Entscheidungen |
| `src/nummern.rs` | vergebene External IDs merken |
| `src/ausgabe.rs` | IDs vergeben, Excel schreiben |
| `src/ids.rs` | External IDs prüfen und anpassen |
| `src/plan.rs` | was ins Google Sheet geschrieben wird |
| `src/sheet.rs`, `src/sheet.gs` | Schreiben ins Google Sheet, Skript dafür |
| `src/odoo.rs` | Zugriff auf Odoo (JSON-2 ab Version 19, sonst JSON-RPC) |
| `src/odoo_abgleich.rs` | Liste mit Odoo vergleichen, Excel mit den Abweichungen |
| `src/odoo_schreiben.rs` | ausgewählte Abweichungen in Odoo schreiben |
| `src/schluessel.rs` | API-Schlüssel in Windows merken |
| `src/main.rs`, `src/gui/` | Fenster |
| `src/bin/cli.rs` | Kommandozeile |

Quelle der Spieldaten: https://github.com/StarCitizenWiki/scunpacked-data
