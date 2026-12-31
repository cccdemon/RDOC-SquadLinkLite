# B26: Fragen vergeben Rollen, von der Frage aus bedienbar

Stand: 2026-12-31, von Torsten freigegeben („ja, das finde ich gut. So machen“).
Register: B26.

## Warum

Torsten wollte zwei Fragen einrichten: „Spielst du Star Citizen?“ (Ja → Rolle
Citizen, Nein → keine Rolle) und „Spielst du World of Warcraft?“ (Ja → Rolle
Warcrafter, Nein → keine Rolle). Das ging nicht:

- Keine seiner Rollen ließ sich als frei wählbar markieren. Eine neue Rolle
  bekommt im Rollen-Editor den Rang 100, frei wählbar ist nur Rang 0 mit den
  sechs erlaubten Rechten. Der Hinweis nannte keinen konkreten Grund.
- Die Seite ist verkehrt herum gebaut: Erst unter „Frei wählbare Rollen“
  markieren, dann erscheint die Rolle an den Antworten. Man denkt aber von
  der Frage aus.

## Ziele

- Die Rolle wird **an der Antwort** gewählt, aus allen eigenen Rollen unter
  dem eigenen Rang.
- Passt eine Rolle nicht, steht dort der **konkrete Grund** (Rang, jedes
  nicht erlaubte Recht mit Namen) und ein Knopf **„Passend machen“**: Rang 0,
  die übrigen Rechte weg, nach einer Rückfrage, die nennt, was sich ändert
  und wie viele Mitglieder die Rolle haben. Kann ich die Rolle nicht ändern
  (kein Recht „Rollen verwalten“, Rang, Rechte, die ich selbst nicht habe),
  steht dort, warum.
- Eine Rolle an einer Antwort wird **beim Speichern der Fragen automatisch
  frei wählbar.** Was sie öffnet, steht vorher an der Antwort (bisher stand
  es in der Rückfrage beim Markieren; diese Offenlegung bleibt).
- Knopf **„Ja/Nein-Frage“**: neue Frage mit den Antworten „Ja“ und „Nein“.
- Fehler des Entwurfs erscheinen **erst nach dem ersten Klick auf
  „Speichern“**, nicht schon beim Anlegen einer leeren Frage.
- „Frei wählbare Rollen“ steht **unter** den Fragen und heißt **„Freigegebene
  Rollen“**; der Grund, warum eine Rolle nicht geht, ist auch dort konkret.
  (Korrektur nach dem Review: Eine freigegebene Rolle ohne Antwort kann ein
  Mitglied nicht nehmen, nur ablegen; das Protokoll hat dafür keinen Befehl.
  Der erste Name „Rollen ohne Frage wählbar“ war deshalb falsch.)
- Gespeichert wird eine neue Freigabe erst, wenn an der Antwort zu sehen war,
  was die Rolle öffnet. Eine Rolle an einer Antwort, der jemand die Freigabe
  genommen hat, wird beim nächsten Speichern der Fragen wieder freigegeben;
  das steht beim Abschnitt.

## Nicht-Ziele

- Keine Änderung an Server, Protokoll oder Datenbank. Der Server prüft wie
  bisher (`may_self_assign`, Rang, `MANAGE_ONBOARDING`, `MANAGE_ROLES`).
- Das Lösen einer Rolle von allen Antworten nimmt ihr die Freigabe **nicht**
  (sie bleibt freigegeben, bis jemand die Freigabe nimmt).
- Der Standardrang neuer Rollen im Rollen-Editor bleibt 100.

## Ansätze

1. **Nur bessere Gründe und „Passend machen“ bei „Frei wählbare Rollen“**:
   billig, aber die Reihenfolge bleibt verkehrt.
2. **Von der Frage aus (gewählt)**: Rollen-Auswahl an der Antwort,
   automatische Freigabe beim Speichern. Nur App.
3. **Server markiert selbst beim Speichern der Fragen**: ein Befehl statt
   mehrerer, aber Protokolländerung (15) und neuer Rollout, ohne Nutzen für
   den Bediener.

## Festgelegt

- Speichern schickt zuerst `set_role_self_assign {on: true}` für jede Rolle
  an einer Antwort, die noch nicht frei wählbar ist, dann `set_questions`.
  Scheitert `set_questions`, bleiben diese Rollen frei wählbar (harmlos,
  sichtbar unter „Rollen ohne Frage wählbar“).
- „Passend machen“ schickt `update_role` mit Name unverändert, Rang 0 und
  `perms & SELF_ASSIGN_ALLOWED`.
- Eingebaute Rollen und Rollen auf oder über meinem Rang erscheinen nicht in
  der Auswahl.
- Eine Antwort hat höchstens fünf Rollen (wie bisher).

## Dem Bauenden überlassen

Aussehen der Auswahl (ein `select` je Antwort plus Liste der gewählten
Rollen mit „Entfernen“), Wortlaut der Gründe.
