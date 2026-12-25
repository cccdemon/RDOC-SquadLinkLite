# SubraumSingularity — Chat-Gestaltung

Stand: 2026-12-25. Eintrag B15 der Anforderungsliste
(`docs/superpowers/plans/2026-12-25-anforderungen.md`).

## Anforderung (Torsten, 2026-12-25)

„Ist der Chat schon durchdesigned? Drag and Drop von Anhängen, Emojis,
MD-Formatierung etc.?“

## Was heute da ist

- Anhänge per Ziehen-und-Ablegen und Einfügen: gebaut.
- Markdown wird beim Lesen dargestellt (fett, kursiv, Code, Codeblock,
  Zitat, Listen, Links), aber nichts im Eingabefeld weist darauf hin.
- Keine Emoji-Auswahl, keine Reaktionen (im Entwurf von Teil 4
  ausgeschlossen).
- Erwähnungen mit @ und # (Stufe 1) seit 2026-12-25.

## Entschieden (Torsten, 2026-12-25, per Dialog)

1. **Emoji: Auswahl und Kürzel.** Ein Knopf am Eingabefeld öffnet eine
   Auswahl mit Suche und zuletzt benutzten Emoji. Zusätzlich schlägt das
   Feld nach einem `:` am Wortanfang Emoji vor, wie bei `@` und `#`.
   Eingefügt wird das Unicode-Zeichen selbst; im gespeicherten Text steht
   kein Kürzel. Kein Protokoll.
2. **Reaktionen: ja, mit Protokoll 13**, zusammen mit Erwähnungen Stufe 2
   und der Mitgliederspalte. Wer im Kanal schreiben darf, darf reagieren;
   kein eigenes Recht. Nur Unicode-Emoji, höchstens 20 verschiedene je
   Nachricht.
3. **Formatierung: Leiste und Tastenkürzel.** Eine schmale Leiste über dem
   Feld (Fett, Kursiv, Durchgestrichen, Code, Zitat, Liste, Link,
   Spoiler) setzt die Markdown-Zeichen um die Auswahl; dazu Strg/Cmd+B,
   +I und +E (Code). Der Text bleibt Markdown.
4. **Markdown wird erweitert** um alle vier angebotenen Punkte:
   durchgestrichen (`~~Text~~`), Spoiler (`||Text||`, verdeckt bis zum
   Klick), Überschriften (`#` und `##` am Zeilenanfang) und
   Syntaxhervorhebung in Codeblöcken.

## Von mir gesetzt (nicht gefragt, bitte widersprechen, wenn falsch)

- **Überschriften und Kanalerwähnung stoßen nicht zusammen:** Eine
  Überschrift braucht ein Leerzeichen nach der Raute (`# Titel`), die
  Vorschlagsliste für Kanäle öffnet sich bei `#` direkt gefolgt von
  Buchstaben. Zwei Stufen (`#`, `##`); `###` und mehr werden wie `##`
  dargestellt. Die Überschrift ist nur etwas größer und fett, damit eine
  Nachricht den Verlauf nicht sprengt.
- **Emoji-Daten liegen in der App**, als eigene Liste mit deutschen Namen
  und Suchwörtern (aus den Unicode-CLDR-Daten erzeugt). Die Auswahl lädt
  nichts aus dem Netz. Dargestellt wird mit der Emoji-Schrift des
  Betriebssystems; die Zeichen sehen deshalb auf Windows, Linux und macOS
  verschieden aus. Eine eigene Emoji-Schrift einzubetten (mehrere MB) ist
  nicht vorgesehen.
- **„Zuletzt benutzt“ merkt sich das Gerät**, nicht der Server (16
  Einträge).
- **Syntaxhervorhebung** färbt nur, wenn der Codeblock eine Sprache nennt
  (```` ```rust ````), mit einer kleinen Auswahl gängiger Sprachen. Die
  Bibliothek erzeugt einen Baum, der wie der übrige Text als
  React-Elemente gezeichnet wird, nie als HTML. Sie ist eine neue
  Abhängigkeit der App (rund 1 MB Download, einmalig).
- **Spoiler** verdeckt Text, keine Bilder oder Dateien. Zitate und
  Suchtreffer zeigen einen Spoiler als „▮▮▮“.
- **Ältere Clients** zeigen die neuen Zeichen (`~~`, `||`, `#`) als
  normalen Text. Das Protokoll ändert sich dadurch nicht.

## Lieferung

1. **Ohne Protokoll (ein Schritt, Plan
   `plans/2026-12-25-singularity-chat-1.md`):** Markdown-Erweiterungen,
   Formatierungsleiste mit Tastenkürzeln, Emoji-Auswahl und `:`-Kürzel.
2. **Mit Protokoll 13 (eigener Plan):** Reaktionen, zusammen mit
   Erwähnungen Stufe 2 und der Mitgliederspalte je Kanal.
