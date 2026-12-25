# Projektdokumentation: Wo steht was

Angelegt am 2026-12-25. Diese Seite ist das Verzeichnis der Dokumente, die
den Verlauf und den Stand der Arbeit am Server-Modus („Singularity“)
festhalten. Technische Regeln für die Arbeit am Code stehen weiterhin in
`CLAUDE.md` im Wurzelverzeichnis.

## In diesem Ordner

| Datei | Was man dort findet | Wer sie pflegt, und wann |
| --- | --- | --- |
| [`Taetigkeiten.md`](Taetigkeiten.md) | Was an welchem Tag getan wurde: Gebautes, Entscheidungen des Besitzers, Rollouts auf den Testserver, Probleme, Arbeit paralleler Agenten. Am Ende eine Tabelle mit Protokoll- und Schemanummer je Tag. | Der koordinierende Agent (Claude). Ein neuer Abschnitt am Ende jedes Arbeitstages und ein Nachtrag nach jedem Rollout. Vorhandene Tage werden nicht umgeschrieben, nur berichtigt. |
| [`Stand.md`](Stand.md) | Der Zwischenstand: was gebaut ist, was davon auf dem Testserver läuft, wie es geprüft ist, **was davon ein Mensch laufen gesehen hat**, was der Besitzer prüfen muss, offene Entscheidungen, Grenzen, Zahlen. | Der koordinierende Agent. Neu geschrieben nach jedem Rollout, nach jeder Übernahme einer Agentenarbeit in den Branch und bevor der Besitzer eine Prüfsitzung beginnt. Der Abschnitt 9 dort nennt die Quellen dafür. |
| `Anforderungen.md` | Alle Anforderungen an den Server-Modus an einer Stelle: 184 nummerierte, prüfbare Aussagen in 15 Bereichen, jede mit Quelle und Zustand; dazu Querschnittsregeln, Nicht-Ziele, offene Entscheidungen und eine Liste der Widersprüche zwischen den Dokumenten. | Am 2026-12-25 von einem Agenten aus Entwürfen, Plänen, Anforderungsliste und Code zusammengetragen. Nachzuführen, wenn eine Anforderung in der Anforderungsliste den Zustand wechselt oder eine Entscheidung fällt. |

Die Pflegeregeln für `Taetigkeiten.md` und `Stand.md` sind mit diesen
Dateien eingeführt und vom Besitzer noch nicht bestätigt.

## Außerhalb dieses Ordners

| Datei oder Ordner | Was man dort findet | Wer sie pflegt, und wann |
| --- | --- | --- |
| `docs/superpowers/plans/2026-12-25-anforderungen.md` | Die **Anforderungsliste**: Eingang für jede neue Anforderung, ihr Zustand und die Reihenfolge des Baus. | Der koordinierende Agent, sofort wenn der Besitzer eine Anforderung nennt oder etwas entscheidet, und bei jedem Zustandswechsel. Regel des Besitzers vom 2026-12-25: erst eintragen und planen, dann bauen. |
| `docs/superpowers/specs/` | Die **Entwürfe** (deutsch): was ein Teil sein soll und warum. Die Entwürfe vom 2026-12-25 beginnen mit einem Abschnitt „Entschieden“ mit den Antworten des Besitzers und ihrem Datum. | Wer den Entwurf schreibt (Claude oder ein Agent); der Abschnitt „Entschieden“ nach jeder Antwort des Besitzers. Ein Entwurf ist kein Beleg für Code. |
| `docs/superpowers/plans/` | Die **Pläne** (englisch): Aufgaben mit Häkchen, „Done“-Notizen mit Abweichungen und Testzahlen, Nachträge, und die **Rollout-Notizen** („Rolled out …“) mit Image, Sicherung, geprüft und nicht geprüft. | Wer baut, im selben Commit wie die Arbeit; die Rollout-Notiz schreibt, wer ausrollt, direkt danach. |
| `docs/superpowers/plans/2026-12-22-security-review.md` | Urteil und Stand zu jedem Befund der Sicherheitsprüfung. | Der koordinierende Agent, wenn ein Befund geschlossen oder neu bewertet wird. `Securityfindings.md` selbst ist die Datei des Prüfers. |
| `docs/superpowers/specs/2026-12-25-bedienbarkeit-review.md` | 68 Befunde zur Bedienbarkeit, aus dem Code gelesen, mit einer Prüfliste für den Besitzer. | Einmalige Prüfung; wird nicht fortgeschrieben. Was daraus gebaut wird, steht in der Anforderungsliste (B11). |
| `CHANGELOG.md`, Abschnitt „Unveröffentlicht“ | Was sich für Nutzer ändert, in ihrer Sprache. | Wer baut, im selben Commit. |
| `deploy/singularity/README.md` | Betrieb des Servers: Einstellungen, Umstellungshinweise je Protokollschritt, Grenzen, gemessene Last. | Wer baut oder misst, im selben Commit. |
| `CLAUDE.md` | Arbeitsregeln, Aufbau des Codes, Testzahlen, Protokollnummer des Branches. | Wer baut, wenn sich eine Regel, eine Zahl oder der Aufbau ändert. |

## Welche Datei bei welcher Frage

- „Was ist als Nächstes dran?“ → Anforderungsliste.
- „Was läuft gerade auf dem Testserver, und mit welcher App komme ich
  drauf?“ → `Stand.md`, Abschnitt 5 und 8; im Zweifel die neueste
  Rollout-Notiz in den Plänen.
- „Hat das schon jemand laufen gesehen?“ → `Stand.md`, Abschnitt 2.
- „Wann und warum wurde das so entschieden?“ → `Taetigkeiten.md` für den
  Tag, der Abschnitt „Entschieden“ des Entwurfs für den Wortlaut.
- „Wie komme ich nach einem Rollout zurück?“ → die Rollout-Notiz: älteres
  Image und Sicherung von davor.

Wo zwei Dokumente einander widersprechen, gelten Pläne und Git-Verlauf vor
dieser Projektdokumentation; der Widerspruch gehört dann in `Stand.md`,
Abschnitt 8, bis er behoben ist.
