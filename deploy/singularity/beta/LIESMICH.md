# subraum-Server (Beta)

Eigener Server für die Windows-App „subraum beta“: Mitglieder, Rollen, Kanäle,
Funk, Text und Dateien. Das ist eine Testversion. Sie kann Fehler haben, und
Daten können verloren gehen.

**Text und Dateien kann der Betreiber dieses Servers lesen.** Funk nur in
Kanälen im Standard-Modus, im verschlüsselten Modus nicht.

## Was du brauchst

- Linux auf einem 64-Bit-PC-Prozessor (amd64) mit Docker und Docker Compose
- Port **8443 für TCP und UDP**, von außen erreichbar. Zu Hause heißt das:
  beide im Router an diesen Rechner weiterleiten.

## Starten

```sh
cp .env.example .env
nano .env                  # DATA_KEY eintragen, mindestens 16 Zeichen
docker compose up -d
```

Einen guten Schlüssel erzeugt `openssl rand -hex 32`. Bewahre ihn getrennt auf:
Ohne ihn sind die Daten verloren, auch in jeder Sicherung.

## Beitreten und Besitzer werden

1. Einladung und Fingerabdruck des Zertifikats holen:

   ```sh
   docker compose exec singularity subraum-singularity invite
   docker compose logs singularity | grep "TLS fingerprint"
   ```

2. Daraus den Einladungslink bauen und in der App unter „+“ einfügen:

   ```
   subraum://s/<deine-adresse>:8443/<Einladung>?fp=<Fingerabdruck>
   ```

3. Einmaligen Besitzer-Code holen und in der App eingeben:

   ```sh
   docker compose exec singularity subraum-singularity owner-code
   ```

Weitere Einladungen erstellst du danach in der App.

## Aktualisieren

App und Server müssen dasselbe Protokoll sprechen. Meldet die App beim
Verbinden eine andere Version, aktualisiere den Server. **Vorher sichern:** Die
Datenbank wird beim ersten Start umgestellt, ein Zurück gibt es nur mit der
Sicherung.

```sh
docker compose stop
docker run --rm -v subraum-server_singularity-data:/data:ro -v "$PWD":/backup \
  debian:12-slim tar czf /backup/sicherung-$(date +%Y%m%d-%H%M).tar.gz -C /data .
docker compose pull
docker compose up -d
```

## Zurückspielen

Das ersetzt alle Daten des Servers durch die der Sicherung:

```sh
docker compose stop
docker run --rm -v subraum-server_singularity-data:/data -v "$PWD":/backup:ro \
  debian:12-slim sh -c 'find /data -mindepth 1 -delete && tar xzf /backup/DATEI.tar.gz -C /data'
docker compose up -d
```

Wurde die Sicherung vor einem Update gemacht, dazu in `.env` die alte Version
festlegen, zum Beispiel `SUBRAUM_VERSION=0.5.0-beta.1`.

## Mehr

- Die wichtigsten Einstellungen: Kommentare in `.env.example`
- Alle Einstellungen und die ausführliche Anleitung, auch für den Betrieb hinter einem Reverse-Proxy:
  <https://github.com/cccdemon/RDOC-SquadLinkLite/blob/main/deploy/singularity/README.md>
- Fehler melden: <https://github.com/cccdemon/RDOC-SquadLinkLite/issues>
