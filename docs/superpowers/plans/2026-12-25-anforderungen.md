# Singularity: Anforderungsliste und Reihenfolge

Stand: 2026-12-25. Diese Liste ist der Eingang für neue Anforderungen.

**Regel (Torsten, 2026-12-25):** „Alle neuen Anforderungen werden erst geplant und in den Prozess mit aufgenommen. Wir dürfen hier nix durcheinanderwerfen.“ Das heißt: Eine neue Anforderung wird hier eingetragen, bekommt einen Entwurf (`docs/superpowers/specs/`, mit den offenen Entscheidungen) und einen Plan (`docs/superpowers/plans/`), und erst dann wird gebaut. Gebaut wird in der Reihenfolge dieser Liste, ein Protokollschritt nach dem anderen.

Zustände: **läuft** (wird gerade gebaut), **geplant** (Entwurf und Plan liegen vor), **Entwurf offen** (Anforderung aufgenommen, Entwurf fehlt oder wartet auf Entscheidungen), **fertig**.

## Vor dieser Regel beauftragt

| Nr. | Anforderung | Zustand | Wo |
| --- | --- | --- | --- |
| A1 | Stummschalten durch Moderatoren, IP-Sperre beim Bann, Besitz übertragen | **fertig**, geprüft und übernommen (Protokoll 11, Schema 10); Stand des Rollouts steht im Plan von Teil 4 | `docs/superpowers/plans/2026-12-23-singularity-4a-text.md`, Nachtrag „moderation 2“ |
| A2 | Bot-Unterstützung ähnlich Discord, **nur Planung** | Entwurf liegt vor (von einem Agenten geschrieben, von mir nur überflogen), wartet auf deine neun Entscheidungen am Ende des Dokuments | `docs/superpowers/specs/2026-12-25-singularity-bots-design.md` |

## Aufgenommen, noch nicht geplant

| Nr. | Anforderung (Wortlaut sinngemäß) | Zustand | Bemerkung |
| --- | --- | --- | --- |
| B1 | **Sichtbarkeit von Kategorien und Kanälen.** Private Kanäle, die nur bestimmten Mitgliedern freigegeben sind. Kategorien und Kanäle (Text, Funk, Forum) bestimmten Rollen zuordnen oder vor bestimmten Rollen verstecken. Beispiel: Rolle „Warcrafter“ sieht Star Citizen nicht, Rolle „Citizen“ sieht World of Warcraft nicht; wer beide Rollen hat, sieht beides. | Entwurf offen | Vorschlag liegt im Gespräch vor (Erlaubnisliste je Kategorie und Kanal: „alle“ oder „diese Rollen und diese Mitglieder“; der Server setzt es durch). Offene Entscheidung: reicht die Erlaubnisliste, oder braucht es echte Verbote („Verbot schlägt Erlaubnis“)? Zweite offene Frage: Rechte unterhalb von „sehen“ (alle lesen, nur manche schreiben)? Braucht Protokoll und Schema. Baut auf A1 auf (dieselben Dateien). |
| B2 | **Kanalsymbole.** Textkanäle mit Raute (#), Sprachkanäle mit Lautsprecher- oder Mikrofonsymbol, Foren mit einem guten Forensymbol. | Entwurf offen | Nur Oberfläche. Vorschlag fürs Forum: zwei überlappende Sprechblasen. |
| B3 | **Erwähnungen im Text.** Textkanäle mit # und Mitglieder mit @ im Text erwähnen. | Entwurf offen | Zu klären: Was passiert bei einer Erwähnung (nur Hervorhebung, oder auch Benachrichtigung und Ungelesen-Marke)? Erwähnung von Rollen (@Rolle, @alle)? Grundsatz bleibt: Ein Anzeigename identifiziert niemanden, eine Erwähnung nennt die Kennung. Ein angefangener Stand (reine Logik, ungeprüft) liegt im Git-Stash „unplanned: mentions“ und wird erst nach der Planung wieder angefasst. |
| B4 | **Forum** (Teil 5 der Übersicht). | Entwurf offen | Eigener Entwurf nötig. |
| B5 | **Bildschirm- und App-Übertragung** bis 4K in Stufen (Teil 8 der Übersicht). | Entwurf offen | Eigener Entwurf nötig; offene Frage „420p“ oder 480p als kleinste Stufe. |
| B6 | **Bots bauen** (nach A2). | wartet auf A2 und deine Entscheidungen dazu | |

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
