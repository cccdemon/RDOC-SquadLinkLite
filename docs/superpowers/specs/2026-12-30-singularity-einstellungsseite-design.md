# Singularity: Einstellungsseite und feste Regeln-Zeile (kurzer Entwurf)

Stand: 2026-12-30. Anforderungen B23 und B24 der Anforderungsliste.

## Anforderung (Torsten, 2026-12-30)

- „Die Einstellungen, die den Server betreffen, kannst du in einem
  Untermenü zusammenfassen.“
- „Die Einstellungen sollen die volle App-Breite ausnutzen, sonst wirkt alles
  so gequetscht. Prüfe, ob das Layout lesbar und gut bedienbar ist.“
- „Die Regeln müssen außerdem immer wieder abrufbar sein.“

## Warum

Heute öffnet jeder Server-Menüpunkt (Aufnahme, Rollen, Einladungen,
Bannliste, Moderationsprotokoll, Servername, Serverpasswort) einen Dialog von
380 px Breite (`.sg-dlg`). Die Aufnahme-Seite mit Regeltext, Fragen-Editor
und Vorschau, die Rollenliste mit 22 Rechten und das Protokoll sind darin
eng und lang zu scrollen. Das Zahnrad-Menü mischt persönliche und
Server-Punkte in einer Liste von bis zu 17 Einträgen.

## Ansätze

1. **Einstellungsseite (gewählt, Torsten 2026-12-30).** Ein Menüpunkt
   „Servereinstellungen“ öffnet eine Seite über die volle Breite des
   Server-Bereichs, an der Stelle von Kanalbaum, Chat und Mitgliederspalte.
   Links die Abschnitte, rechts der Inhalt. Schließen mit ✕ oder Escape
   führt zurück zum Kanal, der offen war.
2. Untermenü „Server ▸“ im Zahnrad-Menü und die Dialoge fast fensterbreit.
   Verworfen: bleibt eine Folge von Dialogen, jeder einzeln geöffnet und
   geschlossen; Wechsel zwischen Rollen und Aufnahme kostet zwei Klicks
   mehr; ein Dialog über die ganze Breite ist eine Seite ohne deren Vorteile.

## Festlegungen

- **Zahnrad-Menü** behält nur Persönliches und den Einstieg:
  „Einstellungen“ (App), „Anzeigename ändern“, „Regeln“ (wenn welche gelten),
  „Kanäle & Rollen“ (wenn es Fragen gibt), **„Servereinstellungen“** (wenn
  der Nutzer mindestens einen Abschnitt darf), die zwei Erwähnungs-Schalter,
  „Besitzer-Code eingeben“, „Identität exportieren“, Passphrase-Punkte,
  „Server verlassen“. Das ist das „Untermenü“ der Anforderung, als Seite.
- **Abschnitte der Seite**, jeder nur sichtbar mit seinem Recht, in dieser
  Reihenfolge: „Allgemein“ (Servername, Serverpasswort; `MANAGE_SERVER`),
  „Aufnahme“ (`MANAGE_ONBOARDING`), „Rollen“ (`MANAGE_ROLES`),
  „Einladungen“ (`MANAGE_INVITES`), „Bannliste“ (`BAN_MEMBERS`),
  „Moderationsprotokoll“ (`VIEW_AUDIT`). Geöffnet wird der erste erlaubte.
- **Inhalt:** die vorhandenen Dialog-Inhalte werden in die Seite gesetzt,
  ohne neue Funktion. Breite des Inhalts begrenzt auf eine lesbare
  Zeilenlänge (etwa 72 Zeichen für Fließtext, Listen und Editoren bis
  etwa 960 px), darüber hinaus mittig; in schmalen Fenstern (Mindestbreite
  720 px) wird die Abschnittsliste oben zur Tab-Zeile.
- **Ungespeicherte Änderungen:** wer den Abschnitt wechselt oder die Seite
  schließt, während ein Abschnitt Ungespeichertes hat, wird gefragt
  („Änderungen verwerfen?“). Die Seite schließt sich von selbst, wenn das
  Recht für alle Abschnitte wegfällt.
- **Regeln-Zeile (B24):** solange Regeln gelten, steht oben im Kanalbaum eine
  feste Zeile „§ Regeln“. Sie öffnet denselben Regeln-Dialog wie der
  Menüpunkt (Text, Fassung, eigene Zustimmung). Der Menüpunkt bleibt.
- **Kein Protokollschritt.** Nur Oberfläche (`apps/companion/src`).
- Aussehen: eigene Farben und Schrift der App, kein Discord-Aufbau
  (Regel vom 2026-12-21); die Abschnittsliste ist eine schlichte Liste wie
  der Kanalbaum.

## Prüfung der Bedienbarkeit

Nach dem Bau prüft ein Agent in der Rolle „User-Journey-Experte“ die Seite
aus dem Code (wie B7): Lesbarkeit (Zeilenlänge, Kontrast, Schriftgrößen,
Abstände), Tastaturbedienung (Tab-Reihenfolge, Escape, Fokus beim Öffnen
und Schließen), schmales Fenster, lange Listen, Fehler- und Ladezustände.
Befunde werden behoben oder als Liste vorgelegt. Am Bildschirm sieht es
erst Torsten.

## Dem Bauenden überlassen

Name der Komponente und Datei, wie die Dialog-Inhalte ohne doppelten Code in
Seite und (wo noch gebraucht) Dialog leben, CSS-Klassen.
