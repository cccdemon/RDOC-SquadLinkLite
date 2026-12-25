# Singularity: Anforderungsliste und Reihenfolge

Stand: 2026-12-25. Diese Liste ist der Eingang für neue Anforderungen.

**Regel (Torsten, 2026-12-25):** „Alle neuen Anforderungen werden erst geplant und in den Prozess mit aufgenommen. Wir dürfen hier nix durcheinanderwerfen.“ Das heißt: Eine neue Anforderung wird hier eingetragen, bekommt einen Entwurf (`docs/superpowers/specs/`, mit den offenen Entscheidungen) und einen Plan (`docs/superpowers/plans/`), und erst dann wird gebaut. Gebaut wird in der Reihenfolge dieser Liste, ein Protokollschritt nach dem anderen.

Zustände: **läuft** (wird gerade gebaut), **geplant** (Entwurf und Plan liegen vor), **Entwurf offen** (Anforderung aufgenommen, Entwurf fehlt oder wartet auf Entscheidungen), **fertig**.

## Vor dieser Regel beauftragt

| Nr. | Anforderung | Zustand | Wo |
| --- | --- | --- | --- |
| A1 | Stummschalten durch Moderatoren, IP-Sperre beim Bann, Besitz übertragen | **fertig**, geprüft und übernommen (Protokoll 11, Schema 10); Stand des Rollouts steht im Plan von Teil 4 | `docs/superpowers/plans/2026-12-23-singularity-4a-text.md`, Nachtrag „moderation 2“ |
| A2 | Bot-Unterstützung ähnlich Discord, **nur Planung** | Entschieden (2026-12-25, per Dialog): **HTTP-Schnittstelle mit Token** (gegen die Empfehlung des Entwurfs), Bot hält die Verbindung, kein Funk, Besitzer und Admin fügen hinzu, sieht nichts bis freigegeben, Verlauf und Suche, erst Präfix dann `/`, Grenzen wie Mitglieder und 25 Bots. **Der Entwurf muss auf dieses Modell umgearbeitet werden**, bevor ein Plan entsteht. | `specs/2026-12-25-singularity-bots-design.md`, Abschnitt „Entschieden“ |

## Aufgenommen, noch nicht geplant

| Nr. | Anforderung (Wortlaut sinngemäß) | Zustand | Bemerkung |
| --- | --- | --- | --- |
| B1 | **Sichtbarkeit von Kategorien und Kanälen.** Private Kanäle, die nur bestimmten Mitgliedern freigegeben sind. Kategorien und Kanäle (Text, Funk, Forum) bestimmten Rollen zuordnen oder vor bestimmten Rollen verstecken. Beispiel: Rolle „Warcrafter“ sieht Star Citizen nicht, Rolle „Citizen“ sieht World of Warcraft nicht; wer beide Rollen hat, sieht beides. | **fertig**: gebaut von einem Agenten, von mir geprüft und zusammengeführt, am 2026-12-25 auf LXC 115 ausgerollt (Protokoll 12, Schema 11). Am Bildschirm hat es niemand gesehen. | Entschieden (Torsten, 2026-12-25): nur Erlaubnisse, „ohne Erlaubnis ist es ein Verbot“. Entwurf: `specs/2026-12-25-singularity-sichtbarkeit-design.md` (vier Punkte von mir gesetzt, einer davon als Frage: Sehen Admins private Kanäle?). Plan: `plans/2026-12-25-singularity-sichtbarkeit.md`. Protokoll 12, Schema 11. |
| B2 | **Kanalsymbole.** Textkanäle mit Raute (#), Sprachkanäle mit Lautsprecher- oder Mikrofonsymbol, Foren mit einem guten Forensymbol. | **geplant** (2026-12-25). Forum: Themenliste (drei Zeilen mit Punkt), per Dialog gewählt. | Entwurf `specs/2026-12-25-singularity-symbole-erwaehnungen-design.md`, Plan `plans/2026-12-25-singularity-symbole-erwaehnungen-1.md`. Nur Oberfläche. |
| B3 | **Erwähnungen im Text.** Textkanäle mit # und Mitglieder mit @ im Text erwähnen. | Entwurf entschieden (2026-12-25): beide Stufen, Benachrichtigung abschaltbar, Rollen und alle nur mit eigenem Recht. **Stufe 1 geplant** (derselbe Plan wie B2); Stufe 2 bekommt einen eigenen Plan mit Protokoll 13. | Derselbe Entwurf. Stufe 1 ohne Protokoll, Stufe 2 (Zähler, Rollen, alle) mit. Angefangener Stand im Git-Stash „unplanned: mentions“. |
| B4 | **Forum** (Teil 5 der Übersicht). | Alle Fragen entschieden (2026-12-25): echte Seiten (20 Beiträge, 25 Themen), Ersteller und Moderation bearbeiten und löschen mit Kennzeichnung und Rangregel, gelöschtes Thema bleibt sichtbar als gelöscht, Titel im Protokoll (beim Löschen geschwärzt), Schlagworte und Folgen später. **Der Entwurf ist auf die Seitenaufteilung umzuarbeiten**, dann Plan. | `specs/2026-12-25-singularity-5-forum-design.md`, Abschnitt „Entschieden“ |
| B5 | **Bildschirm- und App-Übertragung** bis 4K in Stufen (Teil 8 der Übersicht). | Alle Fragen entschieden (2026-12-25): Server leitet weiter; Stufen 480 bis 2160; **nur lizenzfreie Codecs (VP9/AV1), kein H.264**; Anzeige in der Oberfläche; **alle drei Desktop-Systeme in der ersten Lieferung**; zuerst kein Ton; **mehrere Teilende von Anfang an**; Vorgabe an und gedeckelt; Grenzen in zwei Ebenen, Stufe je Rolle, eigenes Recht. **Der Entwurf ist darauf umzuarbeiten** (Codec, Lieferungen), dann Versuche und Messung, dann Plan. | `specs/2026-12-25-singularity-8-bildschirm-design.md`, Abschnitt „Entschieden“ |
| B6 | **Bots bauen** (nach A2). | wartet auf A2 und deine Entscheidungen dazu | |
| B7 | **Bedienbarkeit prüfen** (Torsten, 2026-12-25): Ein Agent in der Rolle „User-Journey-Experte“ prüft, wie gut ein Mensch die App bedienen kann, und dokumentiert Verbesserungsvorschläge. | **fertig** als Prüfung (68 Befunde, aus dem Code gelesen, nicht am Bildschirm gesehen). Die Auswahl daraus steht als B11. | `specs/2026-12-25-bedienbarkeit-review.md` |
| B8 | **Rangregel beim Löschen fremder Nachrichten.** Heute kann ein Moderator die Nachricht eines Besitzers löschen. | **entschieden (2026-12-25): Rangregel gilt**, überall. **Geplant** als Aufgabe 4 in `plans/2026-12-25-singularity-symbole-erwaehnungen-1.md` (ohne Protokolländerung). | Nach B1. |
| B9 | **Community-Einstieg wie bei Discord**: Regeln akzeptieren, Interessen wählen, automatische Rollen, von Admins einstellbar. | Alle Fragen entschieden (2026-12-25): erst Interessen, dann Regeln; vor der Zustimmung nichts sichtbar; erneut zustimmen mit Frist; nie Zustimmende nach 7 Tagen entfernen; nur harmlose Rollen wählbar; **eigenes neues Recht** zum Einrichten; Rolle bleibt bei gelöschter Antwort; **Nachweis wird aufbewahrt**. Plan fehlt. | `specs/2026-12-25-singularity-onboarding-design.md`, Abschnitt „Entschieden“. Nach B1. |
| B10 | **Doku aufräumen.** Die Dokumente widersprechen sich und dem Code an vielen Stellen. | aufgenommen; die Fundstellen sind jetzt gesammelt: 28 Widersprüche in `docs/projekt/Anforderungen.md` (Abschnitt Widersprüche) und weitere in `docs/projekt/Stand.md` (Abschnitt 8). Plan fehlt. | Darunter veraltete Sätze („Text gibt es noch nicht“, „bis die Rollen kommen“), Entwürfe, deren Text ihren eigenen Entscheidungen widerspricht, und ungepflegte Haken in den Plänen von Teil 1 und 2. |
| B11 | **Bedienbarkeit, Auswahl aus B7** (Torsten, 2026-12-25). Gewählt: (1) Entwurf, Anhänge und fehlgeschlagene Nachrichten bei Verbindungsabbruch und Kanalwechsel behalten; (2) Serverpasswort beim Beitritt nur abfragen, wenn der Server eines verlangt; (3) Ungelesen deutlicher (Punkt am Server-Tab, Trennlinie „Neu seit deinem letzten Besuch“); (4) Flüstern verständlich machen (Satz zum eigenen Kanal, ein Vokabular, Empfängernamen am Halteknopf); (5) veraltete und uneinheitliche Texte bereinigen; (6) kleine Korrekturen (Forum ausgrauen, echte Rolle in der Statuszeile, Tooltips, Marke STANDARD, „Liste löschen“ bestätigen); (7) Stummgeschaltet ehrlich zeigen (gesperrter Sprechknopf statt „SENDET“). **Eigene Anforderung statt „Zurück zur Mitgliederliste“:** „Für die Mitgliederliste sollte es eine eigene Spalte rechts geben: Dieser Kanal hat folgende Mitglieder, sortiert nach Serverrollen (Admin, Moderator etc.), wie bei Discord auch.“ | aufgenommen, Plan fehlt | Nicht gewählt: Einladungslink bei ausgeschaltetem Server-Modus, Sprechtaste in der Funkleiste, „⋯“-Knopf an jedem Mitglied. Zum „⋯“-Knopf ausdrücklich (Torsten, 2026-12-25): „Rechtsklick Kontextmenü ist da vollkommen ausreichend!“ Aktionen an einem Mitglied bleiben im Rechtsklick-Menü, auch in der neuen Spalte; kein zusätzlicher Knopf. Alles Oberfläche bis auf einen Punkt: „Mitglieder dieses Kanals“ heißt nach B1 „wer diesen Kanal sehen darf“; das weiß die App eines normalen Mitglieds nicht (die Freigabelisten bekommen nur Verwalter). **Entschieden (Torsten, 2026-12-25, „ja selbstverständlich“):** Wer einen eingeschränkten Kanal sieht, sieht auch, wer sonst Zugang dazu hat. Das braucht einen Protokollschritt (der Server nennt jedem Sehenden die Mitglieder mit Zugang, nicht nur den Verwaltern die Freigabelisten). Nach B1. |
| B12 | **Projektdoku** (Torsten, 2026-12-25: „Doku ist wichtig und essentiell! Anforderungsdoku, Tätigkeitsdoku, Zwischenstände etc.“) | erste Fassung liegt vor, von zwei Agenten geschrieben, von mir nur auf Geheimnisse durchsucht | `docs/projekt/`: `Anforderungen.md`, `Taetigkeiten.md`, `Stand.md`, `README.md` (Wegweiser). Die Pflegeregeln im Wegweiser sind ein Vorschlag und von dir nicht bestätigt. |
| B13 | **Gestaltung: „nicht wie Discord“ gegen Raute, Sprechblasen und Mitgliederspalte.** | **entschieden (Torsten, 2026-12-25): teils.** Raute für Textkanäle und die Mitgliederspalte rechts gelten. Fürs Forum **keine Sprechblasen**: gewählt per Dialog am 2026-12-25: die **Themenliste** (drei Zeilen mit je einem Punkt). Die Regel vom 2026-12-21 gilt weiter für das Aussehen insgesamt (eigene Farben, Schrift, Formen). | Hebt Entscheidung 1 in `specs/2026-12-25-singularity-symbole-erwaehnungen-design.md` auf. |
| B14 | **Flüstern zu Personen in versteckten Kanälen.** | **entschieden (Torsten, 2026-12-25): bleibt, wie es ist.** Flüstern zwischen Personen geht über alle Kanäle hinweg; dass man dadurch erfährt, dass die Person im Funk ist (nicht wo), ist hingenommen. | Als bekannte Grenze in CHANGELOG, Server-Anleitung und `CLAUDE.md` vermerkt. |

## Vorgeschlagene Reihenfolge

1. A1 abschließen, prüfen, übernehmen, auf LXC 115 ausrollen.
2. B1 Sichtbarkeit: Entwurf mit den zwei Entscheidungen, Plan, Bau. Das ist die größte Änderung und berührt fast jede Stelle des Servers; nichts anderes am Protokoll läuft parallel dazu.
3. B2 Kanalsymbole und B3 Erwähnungen: gemeinsamer kleiner Entwurf, Plan, Bau (B2 ohne Protokoll, B3 je nach Entscheidung mit).
4. A2 Bot-Entwurf lesen und entscheiden; danach B6 einplanen.
5. B4 Forum, B5 Bildschirmübertragung: je ein Entwurf.

## Offen aus früheren Teilen (keine neuen Anforderungen)

- Deine Prüfungen am Bildschirm: Text, Dateien, Suche, Linkvorschau, GIF-Suche, Moderation, Serverpasswort, Ziehen-und-Ablegen, Chat-Knopf. Nichts davon hat bisher jemand laufen sehen.
- Verschobene Prüfung der Sendesperre nach echter Unterbrechung; Checkliste von Teil 3.
- Entscheidungen: SUB-07, SUB-02, e2e-Skripte in der CI, KLIPY-Produktivzugang.
- Zurückgestellt: Messung zum Bündeln von Sprachpaketen (`Enhancements.md`).

## Erledigt seit Anlage der Liste

- Dateien per Ziehen-und-Ablegen und Einfügen, „Chat“ in der Funkleiste (ohne Protokolländerung, im Branch seit 2026-12-25).
- A1 (siehe oben).
