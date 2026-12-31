# B25: Neue Optik nach Entwurf A

Stand: 2026-12-31. Anforderung B25 im Register.

## Absicht

Torsten hat aus drei Entwürfen (Artefakt „Servereinstellungen – Entwürfe
Optik“, https://claude.ai/artifact/KAhjxjqrpL9Kyp8Q3pnhUn) Entwurf A gewählt.
Die Servereinstellungen sollen die Breite nutzen und gut lesbar sein. Linien
und Feldränder sind heute kaum sichtbar (`--line` = Graphite #2b3135 auf
Space #121416, etwa 1,5:1). Per Dialog entschieden: Der neue Kontrast gilt für
die **ganze App**, nicht nur für die Einstellungsseite.

Damit sind die Kann-Punkte K1 (Abstände), K2 (Kontrast), K3 (links statt
mittig) und K7 (Rechte in Gruppen) aus der B23-Prüfung erledigt.

## Ziele

1. **Farben (ganze App, `style.css`):**
   - `--line` wird #3a4247: Trennlinien und Kartenränder.
   - Neu `--edge` #5c666e: Rand jedes Bedienelements (Eingabefeld, Auswahl,
     Textfeld, umrandeter Knopf `.btn`, Reiter `.tab`). Er hat 3,1:1 gegen
     Space, damit gilt WCAG 1.4.11 (3:1 für Grenzen von Bedienelementen).
   - Neu `--field` #1a1d20: Hintergrund von Eingabefeld, Auswahl und Textfeld.
   - `--dim` wird #8f9aa4 (vorher Steel #76828d). Auf Graphite (`--fill`)
     hatte Steel nur etwa 3,4:1, #8f9aa4 hat 4,6:1. Auf Space steigt es von 4,9
     auf 6,5:1.
   - Die Markenfarben (`--space`, `--graphite`, `--steel`, Copper, Patina)
     bleiben. Nur die Rollen-Token ändern ihre Zuordnung.
2. **Servereinstellungen:**
   - Der Inhalt steht links an der Navigation und nicht mehr mittig. Er ist
     höchstens 1040 px breit, mit 20 px oben und 32 px seitlich Abstand.
   - Die Navigation bekommt 9 px × 12 px Innenabstand je Eintrag. Der
     gewählte Eintrag ist halbfett.
   - Einheitliche Abstände: 16 px zwischen den Blöcken eines Abschnitts.
3. **Rechte einer Rolle in vier Gruppen** mit Zähler „gesetzt/alle“:
   - Grundlagen: sehen, betreten, sprechen, schreiben, anhängen, Themen,
     erwähnen
   - Moderation: verschieben, stummschalten, Nachrichten löschen, Kick, Bann,
     Protokoll
   - Funk: Durchsagen, Commander sein, Commander ernennen, Verschlüsselung
   - Verwaltung: Einladungen, Kanäle, Einstieg, Rollen, Server

   Die Gruppen stehen in zwei Spalten. Unter 600 px Inhaltsbreite steht eine
   Gruppe unter der anderen.

## Nicht-Ziele

- Die Logik der Rechte und das Speichern ändern sich nicht. Die Regeln „grau,
  wenn du das Recht selbst nicht hast“ und „gesperrt für frei wählbare Rollen“
  bleiben genau so.
- Keine neue Speicherleiste: Jeder Block speichert weiter selbst.
- Schriftgrößen der App bleiben.

## Ansätze

- **A (gewählt):** stärkerer Kontrast, Inhalt links, Rechte in Gruppen
  nebeneinander.
- **B:** gleicher Kontrast, Inhalt mittig, Blöcke als Karten, Gruppen
  untereinander. Abgelehnt: braucht mehr Höhe und lässt die Breite frei.
- **Heute:** behalten. Abgelehnt: K2 bleibt offen.

## Für den Bauenden

- Die Gruppen sind Daten in `src/lib/moderation.ts` (`PERM_GROUPS`). Ein Test
  stellt sicher, dass jedes Recht aus `PERM_LIST` genau einmal vorkommt, damit
  ein neues Recht nicht verschwindet.
- Jede Gruppe ist ein `fieldset` mit `legend` (Name und Zähler), damit
  Screenreader die Gruppe ansagen.
- Eigene Wahl: Steht im Code irgendwo `--line` als Rand eines
  Bedienelements, wird daraus `--edge`. Trennlinien bleiben `--line`.
