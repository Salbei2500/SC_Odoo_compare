/**
 * Star-Citizen-Abgleich: nimmt Änderungen aus dem Programm an und schreibt sie in dieses Google Sheet.
 * Das Programm hat dieses Skript mit einem geheimen Schlüssel erzeugt. Bitte nicht weitergeben.
 */
const SCHLUESSEL = '__SCHLUESSEL__';
const TABELLE = '__TABELLE__';
const VERSION = 1;

function doGet() {
  return antwort({ ok: false, fehler: 'Das Skript läuft. Diese Adresse gehört ins Programm.' });
}
function doPost(e) {
  let a;
  try {
    a = JSON.parse(e.postData.contents);
  } catch (x) {
    return antwort({ ok: false, fehler: 'Anfrage nicht lesbar' });
  }
  if (a.schluessel !== SCHLUESSEL) return antwort({ ok: false, art: 'schluessel', fehler: 'Falscher Schlüssel' });
  if (a.tabelle !== TABELLE) return antwort({ ok: false, art: 'tabelle', fehler: 'Das Skript gehört zu einem anderen Google Sheet' });
  if (a.version !== VERSION) return antwort({ ok: false, art: 'version', fehler: 'Das Skript ist veraltet' });
  const sperre = LockService.getScriptLock();
  if (!sperre.tryLock(20000)) return antwort({ ok: false, fehler: 'Es läuft gerade schon ein Schreibvorgang' });
  const stand = { begonnen: false };
  try {
    return antwort(arbeite(a, stand));
  } catch (x) {
    return antwort({ ok: false, teilweise: stand.begonnen, fehler: String(x) });
  } finally {
    sperre.releaseLock();
  }
}
function antwort(o) {
  return ContentService.createTextOutput(JSON.stringify(o)).setMimeType(ContentService.MimeType.JSON);
}
/** Leerzeichen und Umbrüche zählen beim Vergleich nicht, 0 und 0.0 sind gleich */
function gleich(ist, soll) {
  const n = (t) => String(t === null || t === undefined ? '' : t).replace(/\s/g, '');
  if (n(ist) === n(soll)) return true;
  return typeof ist === 'number' && n(soll) !== '' && Number(n(soll)) === ist;
}
function arbeite(a, stand) {
  const mappe = SpreadsheetApp.openById(TABELLE);
  const blaetter = {};
  const blatt = (name) => {
    if (!blaetter[name]) {
      const b = mappe.getSheetByName(name) || mappe.getSheets().find((s) => s.getName().trim().toLowerCase() === name.toLowerCase());
      if (!b) throw new Error('Das Blatt "' + name + '" fehlt');
      const bereich = b.getDataRange();
      blaetter[name] = { b: b, werte: bereich.getValues(), formeln: bereich.getFormulas() };
    }
    return blaetter[name];
  };
  const wert = (n, z, s) => { const r = blatt(n).werte[z - 1]; return r === undefined || r[s - 1] === undefined ? '' : r[s - 1]; };
  const formel = (n, z, s) => { const r = blatt(n).formeln[z - 1]; return (r && r[s - 1]) || ''; };

  // 1. Alles prüfen, bevor irgendetwas geschrieben wird
  const konflikte = [];
  for (const z of a.zellen) {
    if (formel(z.b, z.z, z.s)) konflikte.push(z.b + ', Zeile ' + z.z + ': In der Zelle steht eine Formel');
    else if (!gleich(wert(z.b, z.z, z.s), z.alt)) konflikte.push(z.b + ', Zeile ' + z.z + ': Dort steht inzwischen "' + wert(z.b, z.z, z.s) + '"');
  }
  for (const e of a.einfuegen) {
    if (!gleich(wert(e.b, e.nach, e.s), e.alt)) konflikte.push(e.b + ', Zeile ' + e.nach + ': Dort steht inzwischen "' + wert(e.b, e.nach, e.s) + '"');
  }
  const vorhanden = {};
  for (const p of a.id_spalten) {
    if (!mappe.getSheetByName(p[0])) continue;
    for (const r of blatt(p[0]).werte.slice(1)) vorhanden[String(r[p[1] - 1]).replace(/\s/g, '')] = true;
  }
  for (const id of a.neue_ids) if (vorhanden[id]) konflikte.push('Die External ID ' + id + ' ist inzwischen vergeben');
  for (const x of a.anhaengen) blatt(x.b);
  if (konflikte.length) return { ok: false, art: 'konflikt', fehler: 'Das Google Sheet hat sich geändert', konflikte: konflikte.slice(0, 20), anzahl: konflikte.length };
  if (a.probe) return { ok: true, probe: true, name: mappe.getName() };

  // 2. Schreiben: erst Zellen, dann ans Ende, zuletzt Einschübe von unten nach oben
  stand.begonnen = true;
  // Ein Gleichheitszeichen am Anfang wäre sonst eine Formel
  const sicher = (v) => (typeof v === 'string' && v.charAt(0) === '=' ? "'" + v : v);
  const pruefen = [];
  const schreibe = (b, zeile, spalte, werte) => {
    const r = b.getRange(zeile, spalte, werte.length, werte[0].length);
    r.setValues(werte.map((z) => z.map(sicher)));
    pruefen.push({ r: r, werte: werte });
  };
  let zeilen = 0;
  for (const z of a.zellen) schreibe(blatt(z.b).b, z.z, z.s, [[z.neu]]);
  for (const x of a.anhaengen) {
    const d = blatt(x.b);
    const breite = x.zeilen[0].length;
    let letzte = d.werte.length;
    while (letzte > 0 && d.werte[letzte - 1].slice(0, breite).every((v) => v === '')) letzte--;
    const fehlen = letzte + x.zeilen.length - d.b.getMaxRows();
    if (fehlen > 0) d.b.insertRowsAfter(d.b.getMaxRows(), fehlen);
    if (letzte > 1) d.b.getRange(letzte, 1, 1, breite).copyTo(d.b.getRange(letzte + 1, 1, x.zeilen.length, breite), SpreadsheetApp.CopyPasteType.PASTE_FORMAT, false);
    schreibe(d.b, letzte + 1, 1, x.zeilen);
    zeilen += x.zeilen.length;
  }
  // Google kann Text wie "2949" oder "1-2" in Zahl oder Datum umwandeln. Solche Zellen noch einmal als Text setzen.
  // Das muss vor den Einschüben passieren, danach stimmen die Bereiche nicht mehr.
  const nachbessern = () => {
    SpreadsheetApp.flush();
    for (const p of pruefen.splice(0)) {
      const ist = p.r.getValues();
      p.werte.forEach((zeile, i) => zeile.forEach((v, j) => {
        if (typeof v === 'string' && v !== '' && ist[i][j] !== v) p.r.getCell(i + 1, j + 1).setNumberFormat('@').setValue(v);
      }));
    }
  };
  nachbessern();
  const einfuegen = a.einfuegen.slice().sort((x, y) => y.nach - x.nach);
  for (const e of einfuegen) {
    const b = blatt(e.b).b;
    b.insertRowsAfter(e.nach, e.zeilen.length);
    // von unten nach oben: die Bereiche weiter unten verschieben sich, deshalb gleich mit fester Textform
    const r = b.getRange(e.nach + 1, 1, e.zeilen.length, e.zeilen[0].length);
    const text = e.zeilen.map((z) => z.map((v) => (typeof v === 'string' && /^[\d.,:\/%+\- ]+$/.test(v) ? '@' : 'General')));
    if (text.some((z) => z.includes('@'))) r.setNumberFormats(text);
    r.setValues(e.zeilen.map((z) => z.map(sicher)));
    zeilen += e.zeilen.length;
  }
  SpreadsheetApp.flush();
  return { ok: true, zellen: a.zellen.length, zeilen: zeilen, name: mappe.getName() };
}
