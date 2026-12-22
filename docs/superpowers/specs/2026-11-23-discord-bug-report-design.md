# Fehler im Discord melden — Design

Stand: 2026-11-23 · Größe: kleine Änderung

## Absicht

Nutzer sollen Fehler bei uns im Discord melden können, und zwar so, dass die
Meldung gleich die Angaben enthält, nach denen wir sonst zurückfragen müssten.

## Ziele

- Ein Knopf „Fehler melden“ in der App.
- Ein Klick kopiert einen Diagnose-Text in die Zwischenablage und öffnet
  unseren Discord im Browser. Der Nutzer fügt dort ein und schreibt dazu, was
  passiert ist.

## Nicht-Ziele

- Kein automatisches Senden (kein Webhook, kein Bot, kein Server-Endpunkt).
- Kein Link auf der Website (`i18n.rs`) in diesem Schritt.
- Keine Log-Dateien, keine Absturzberichte.

## Anti-Ziele

- Der Diagnose-Text enthält nie Raum-Codes, PINs, Namen, User-IDs, IPs,
  Server-Adressen oder Fingerprints. Was kopiert wird, steht sichtbar in der
  App, bevor jemand es einfügt.
- Die App sendet durch diese Funktion selbst nichts ins Netz.

## Ansätze

1. **Nur Link** — Knopf öffnet die Einladung. Am kleinsten, aber jede Meldung
   beginnt mit „welche Version, welches System?“.
2. **Link plus Diagnose in der Zwischenablage** — gewählt (Torsten,
   2026-11-23). Kaum mehr Aufwand, Meldungen sind sofort brauchbar, der Nutzer
   sieht und kontrolliert, was er einfügt.
3. **Automatisches Senden per Webhook** — verworfen: Die Webhook-Adresse läge
   in jedem Installer (Spam), und es widerspricht „keine Daten an zentrale
   Dienste“.

## Verhalten

Ort: Einstellungs-Panel, direkt unter „🧪 Netzwerk-Selbsttest“
(`App.tsx`, bei Zeile 1367).

```
🐞 Fehler melden
[ Diagnose kopieren & Discord öffnen ]
Kopiert: Version, Betriebssystem, Selbsttest-Ergebnis.
Keine Raum-Codes, Namen oder IPs.
```

Nach dem Klick erscheint darunter der kopierte Text und der Hinweis
„Kopiert — im Discord mit Strg+V einfügen.“

Kopierter Text (Discord-Codeblock):

````
```
subraum 0.4.0 · windows x86_64 · Direkt-Installer
Selbsttest: Signaling ✅ · Senden ✅ · Empfangen ✅ · STUN ❌
WebView: <navigator.userAgent>
```
````

- Installationsart: „Store“ oder „Direkt-Installer“ (aus `is_store_build`).
- Wurde der Selbsttest in dieser Sitzung nicht ausgeführt, steht dort
  „Selbsttest: nicht ausgeführt“. Der Klick startet ihn nicht von selbst
  (meine Entscheidung: Der Test dauert bis ~10 s, danach verweigert die WebView
  unter Umständen das Kopieren, weil der Klick zu lange her ist). Der
  Hinweistext empfiehlt, den Test vorher zu starten.

## Umsetzung (meine Entscheidungen)

- **Text bauen:** reine Funktion `buildBugReport(...)` in
  `apps/companion/src/lib/report.ts`, mit vitest-Tests — auch einem Test, dass
  nur die übergebenen Felder im Text landen.
- **System-Angabe:** neues Tauri-Kommando `diag_info` liefert
  `std::env::consts::OS` und `ARCH`. Keine neue Abhängigkeit; die genaue
  OS-Version ergibt sich grob aus dem User-Agent.
- **Discord öffnen:** neues Kommando `open_bug_report` nach dem Muster von
  `open_download` — die Adresse ist eine Konstante in Rust, die WebView kann
  keine beliebige URL übergeben. CSP bleibt unverändert.
- **Kopieren:** das vorhandene `copy()` (`navigator.clipboard`).
- **Android:** `open_url` scheitert dort still; der Text ist trotzdem kopiert.
- **Texte:** UI deutsch. `CHANGELOG.md` bekommt einen Eintrag unter
  „Unveröffentlicht“, `README.md` einen Satz zum Melden von Fehlern.

## Offen

- Der Einladungslink (dauerhaft gültig, am besten direkt in den Fehler-Kanal).
