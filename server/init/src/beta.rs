//! The page `/beta`: the Windows app that updates itself and the Linux server
//! package, both on the rolling GitHub release `beta`
//! (`.github/workflows/beta.yml`). The links are fixed and the page names no
//! version, so it does not go stale between two deploys.

use crate::i18n::{Lang, GITHUB_URL};

/// `owner/repo/releases/download/beta/<file>`: never a tag with a number, see
/// the workflow.
fn asset(file: &str) -> String {
    format!("{GITHUB_URL}/releases/download/beta/{file}")
}

/// A host name, an IPv4 address or a bracketed IPv6 address, with a port from
/// 1 to 65535 if any.
fn host_ok(host: &str) -> bool {
    let (name, port) = match host.strip_prefix('[') {
        Some(rest) => match rest.split_once(']') {
            Some((ip, tail)) if ip.parse::<std::net::Ipv6Addr>().is_ok() => ("v6", tail),
            _ => return false,
        },
        None => host.split_at(host.find(':').unwrap_or(host.len())),
    };
    let label = |l: &str| !l.is_empty() && !l.starts_with('-') && !l.ends_with('-') && l.chars().all(|c| c.is_ascii_alphanumeric() || c == '-');
    let digits = port.strip_prefix(':').filter(|p| p.len() <= 5 && p.chars().all(|c| c.is_ascii_digit()));
    let port_ok = port.is_empty() || digits.and_then(|p| p.parse::<u16>().ok()).is_some_and(|p| p != 0);
    name.split('.').all(label) && port_ok
}

/// `BETA_INVITE_URL`: the public invite to the test server, as the page may
/// show it. Same shape as the app accepts (`parseServerLink`): anything else
/// is dropped, so nothing from the environment reaches the page unchecked.
pub fn invite(raw: Option<String>) -> Option<String> {
    let link = raw?.trim().to_string();
    let rest = link.strip_prefix("subraum://s/")?;
    let (host, tail) = rest.split_once('/')?;
    let (code, fp) = match tail.split_once("?fp=") {
        Some((c, f)) => (c, Some(f)),
        None => (tail, None),
    };
    let code_ok = (1..=64).contains(&code.len()) && code.chars().all(|c| c.is_ascii_alphanumeric() || c == '-');
    let fp_ok = fp.is_none_or(|f| f.len() == 64 && f.chars().all(|c| c.is_ascii_hexdigit()));
    (link.len() <= 300 && host_ok(host) && code_ok && fp_ok).then_some(link)
}

struct Text {
    lede: &'static str,
    warn: &'static str,
    app_h: &'static str,
    app_btn: &'static str,
    app_b: &'static str,
    app_smart: &'static str,
    srv_h: &'static str,
    srv_btn: &'static str,
    srv_b: &'static str,
    srv_op: &'static str,
    how_h: &'static str,
    install: &'static str,
    copy: &'static str,
    paste: &'static str,
    public: &'static str,
    privacy: &'static str,
    sums: &'static str,
    report: &'static str,
    guide: &'static str,
}

fn text(l: Lang) -> Text {
    match l {
        Lang::En => Text {
            lede: "Try the server mode before everyone else: channels, roles, voice, text and files on a server that stays.",
            warn: "This is a test version. It can have bugs, and data can be lost. It runs next to the normal app and does not touch it.",
            app_h: "App for Windows",
            app_btn: "Download the beta",
            app_b: "Tells you when there is a new version and installs it with one click. Needs no administrator rights.",
            app_smart: "Unsigned: Windows SmartScreen warns at the first start. Click \"More info\", then \"Run anyway\".",
            srv_h: "Server for Linux",
            srv_btn: "Download the server package",
            srv_b: "For your own server: Docker, 64-bit PC (amd64), port 8443 for TCP and UDP. Instructions are in the package (German).",
            srv_op: "The operator of a server can read text and files.",
            how_h: "How to join",
            install: "Download the app and install it.",
            copy: "Copy the invite to the public test server. One click selects all of it.",
            paste: "Start the app, choose a passphrase, paste the invite under \"+\" and join.",
            public: "The test server is public: anyone can join. Raumdock runs it and can read text and files there. Everything on it can be deleted at any time.",
            privacy: "Privacy on the test server",
            sums: "Checksums (SHA-256)",
            report: "Report a bug",
            guide: "Operator guide (German)",
        },
        Lang::De => Text {
            lede: "Teste den Server-Modus vor allen anderen: Kanäle, Rollen, Funk, Text und Dateien auf einem Server, der bleibt.",
            warn: "Das ist eine Testversion. Sie kann Fehler haben, und Daten können verloren gehen. Sie läuft neben der normalen App und verändert sie nicht.",
            app_h: "App für Windows",
            app_btn: "Beta herunterladen",
            app_b: "Meldet neue Versionen und installiert sie mit einem Klick. Braucht keine Administratorrechte.",
            app_smart: "Unsigniert: Windows SmartScreen warnt beim ersten Start. Klick auf „Weitere Informationen“, dann auf „Trotzdem ausführen“.",
            srv_h: "Server für Linux",
            srv_btn: "Server-Paket herunterladen",
            srv_b: "Für deinen eigenen Server: Docker, 64-Bit-PC (amd64), Port 8443 für TCP und UDP. Die Anleitung liegt im Paket.",
            srv_op: "Text und Dateien kann der Betreiber eines Servers lesen.",
            how_h: "So machst du mit",
            install: "App herunterladen und installieren.",
            copy: "Einladung zum öffentlichen Testserver kopieren. Ein Klick markiert sie ganz.",
            paste: "App starten, Passphrase wählen, Einladung unter „+“ einfügen und beitreten.",
            public: "Der Testserver ist öffentlich: Jeder kann beitreten. Raumdock betreibt ihn und kann Text und Dateien dort lesen. Alles darauf kann jederzeit gelöscht werden.",
            privacy: "Datenschutz auf dem Testserver",
            sums: "Prüfsummen (SHA-256)",
            report: "Fehler melden",
            guide: "Anleitung für Betreiber",
        },
        Lang::It => Text {
            lede: "Prova la modalità server prima di tutti: canali, ruoli, voce, testo e file su un server che resta.",
            warn: "Questa è una versione di prova. Può avere errori e i dati possono andare persi. Funziona accanto all'app normale e non la modifica.",
            app_h: "App per Windows",
            app_btn: "Scarica la beta",
            app_b: "Segnala le nuove versioni e le installa con un clic. Non servono diritti di amministratore.",
            app_smart: "Non firmata: Windows SmartScreen avvisa al primo avvio. Clicca «Ulteriori informazioni», poi «Esegui comunque».",
            srv_h: "Server per Linux",
            srv_btn: "Scarica il pacchetto server",
            srv_b: "Per il tuo server: Docker, PC a 64 bit (amd64), porta 8443 per TCP e UDP. Le istruzioni sono nel pacchetto (in tedesco).",
            srv_op: "Il gestore di un server può leggere testo e file.",
            how_h: "Come partecipare",
            install: "Scarica l'app e installala.",
            copy: "Copia l'invito al server di prova pubblico. Un clic lo seleziona tutto.",
            paste: "Avvia l'app, scegli una passphrase, incolla l'invito sotto «+» ed entra.",
            public: "Il server di prova è pubblico: chiunque può entrare. Lo gestisce Raumdock, che può leggere testo e file. Tutto ciò che contiene può essere cancellato in qualsiasi momento.",
            privacy: "Privacy sul server di prova",
            sums: "Checksum (SHA-256)",
            report: "Segnala un errore",
            guide: "Guida per i gestori (in tedesco)",
        },
        Lang::Es => Text {
            lede: "Prueba el modo servidor antes que nadie: canales, roles, voz, texto y archivos en un servidor que permanece.",
            warn: "Es una versión de prueba. Puede tener errores y se pueden perder datos. Funciona junto a la app normal y no la modifica.",
            app_h: "App para Windows",
            app_btn: "Descargar la beta",
            app_b: "Avisa de las versiones nuevas y las instala con un clic. No necesita permisos de administrador.",
            app_smart: "Sin firmar: Windows SmartScreen avisa en el primer inicio. Pulsa «Más información» y luego «Ejecutar de todas formas».",
            srv_h: "Servidor para Linux",
            srv_btn: "Descargar el paquete del servidor",
            srv_b: "Para tu propio servidor: Docker, PC de 64 bits (amd64), puerto 8443 para TCP y UDP. Las instrucciones están en el paquete (en alemán).",
            srv_op: "El operador de un servidor puede leer texto y archivos.",
            how_h: "Cómo participar",
            install: "Descarga la app e instálala.",
            copy: "Copia la invitación al servidor de prueba público. Un clic la selecciona entera.",
            paste: "Inicia la app, elige una frase de contraseña, pega la invitación en «+» y entra.",
            public: "El servidor de prueba es público: cualquiera puede entrar. Lo opera Raumdock, que puede leer el texto y los archivos. Todo su contenido puede borrarse en cualquier momento.",
            privacy: "Privacidad en el servidor de prueba",
            sums: "Sumas de verificación (SHA-256)",
            report: "Informar de un error",
            guide: "Guía del operador (en alemán)",
        },
        Lang::Fr => Text {
            lede: "Essaie le mode serveur avant tout le monde : canaux, rôles, voix, texte et fichiers sur un serveur qui reste.",
            warn: "C'est une version de test. Elle peut contenir des erreurs et des données peuvent être perdues. Elle fonctionne à côté de l'app normale sans la modifier.",
            app_h: "App pour Windows",
            app_btn: "Télécharger la bêta",
            app_b: "Signale les nouvelles versions et les installe en un clic. Aucun droit d'administrateur nécessaire.",
            app_smart: "Non signée : Windows SmartScreen avertit au premier démarrage. Clique sur « Informations complémentaires », puis « Exécuter quand même ».",
            srv_h: "Serveur pour Linux",
            srv_btn: "Télécharger le paquet serveur",
            srv_b: "Pour ton propre serveur : Docker, PC 64 bits (amd64), port 8443 en TCP et en UDP. Les instructions sont dans le paquet (en allemand).",
            srv_op: "L'exploitant d'un serveur peut lire le texte et les fichiers.",
            how_h: "Comment participer",
            install: "Télécharge l'app et installe-la.",
            copy: "Copie l'invitation au serveur de test public. Un clic la sélectionne en entier.",
            paste: "Démarre l'app, choisis une phrase secrète, colle l'invitation sous « + » et rejoins le serveur.",
            public: "Le serveur de test est public : tout le monde peut entrer. Raumdock l'exploite et peut y lire le texte et les fichiers. Tout son contenu peut être supprimé à tout moment.",
            privacy: "Confidentialité sur le serveur de test",
            sums: "Sommes de contrôle (SHA-256)",
            report: "Signaler une erreur",
            guide: "Guide de l'exploitant (en allemand)",
        },
    }
}

/// Link preview of the page. The site's general line does not hold here: the
/// beta has servers, and not everything on them is end-to-end encrypted.
pub fn desc(l: Lang) -> &'static str {
    match l {
        Lang::En => "Help test subraum: Windows app with one-click updates, a server of your own for Linux and a public test server. Voice, text and files for your community.",
        Lang::De => "Hilf subraum testen: Windows-App mit Updates per Klick, eigener Server für Linux und ein öffentlicher Testserver. Funk, Text und Dateien für deine Community.",
        Lang::It => "Prova subraum: app per Windows con aggiornamenti in un clic, un server tuo per Linux e un server di prova pubblico. Voce, testo e file per la tua community.",
        Lang::Es => "Ayuda a probar subraum: app para Windows con actualizaciones en un clic, servidor propio para Linux y un servidor de pruebas público. Voz, texto y archivos para tu comunidad.",
        Lang::Fr => "Aidez à tester subraum : application Windows avec mises à jour en un clic, votre propre serveur Linux et un serveur de test public. Voix, texte et fichiers pour votre communauté.",
    }
}

/// `invite` comes from [`invite`]. Without one the page offers the downloads
/// and says nothing about a test server.
pub fn page(l: Lang, invite: Option<&str>) -> (&'static str, String) {
    let t = text(l);
    let how = invite.map_or_else(String::new, |link| {
        format!(
            r##"<section class="sec">
<h2>{how_h}</h2>
<ol class="steps"><li>{install}</li>
<li>{copy}<pre class="cmd all">{link}</pre></li>
<li>{paste}</li></ol>
<p class="prose note">{public} <a href="/privacy?lang={lc}#beta">{privacy}</a></p>
</section>
"##,
            how_h = t.how_h,
            install = t.install,
            copy = t.copy,
            paste = t.paste,
            public = t.public,
            privacy = t.privacy,
            lc = l.code(),
        )
    });
    let body = format!(
        r#"<section class="sec hero">
<p class="eyebrow">Windows · Linux · Singularity</p>
<h1>Beta</h1>
<p class="lede">{lede}</p>
<p class="prose note">{warn}</p>
</section>
<section class="sec">
<div class="planes">
<div class="plane"><span class="tag">Client</span><h3>{app_h}</h3><p><a class="dl" href="{app}">{app_btn}</a></p><p>{app_b}</p><p>{app_smart}</p></div>
<div class="plane p2p"><span class="tag">Server</span><h3>{srv_h}</h3><p><a class="dl" href="{srv}">{srv_btn}</a></p><p>{srv_b}</p><p>{srv_op}</p></div>
</div>
</section>
{how}<section class="sec">
<p class="prose"><a href="{sums}">{sums_l}</a> · <a href="{GITHUB_URL}/blob/main/deploy/singularity/README.md">{guide}</a> · <a href="{GITHUB_URL}/issues">{report}</a></p>
</section>
"#,
        lede = t.lede,
        warn = t.warn,
        app_h = t.app_h,
        app = asset("subraum-beta-setup.exe"),
        app_btn = t.app_btn,
        app_b = t.app_b,
        app_smart = t.app_smart,
        srv_h = t.srv_h,
        srv = asset("subraum-server-beta.zip"),
        srv_btn = t.srv_btn,
        srv_b = t.srv_b,
        srv_op = t.srv_op,
        sums = asset("SHA256SUMS-beta.txt"),
        sums_l = t.sums,
        guide = t.guide,
        report = t.report,
    );
    ("Beta", body)
}

#[cfg(test)]
mod tests {
    use super::*;

    const LINK: &str = "subraum://s/voice.example.org/ABCDEFGHJKLMNPQRSTUVWXYZ23";

    #[test]
    fn the_link_preview_promises_no_serverless_or_encrypted_beta() {
        for l in Lang::all() {
            let d = desc(l);
            assert_ne!(d, crate::i18n::meta_desc(l));
            assert!(!d.contains(['"', '<', '>', '&']), "{d}");
            let low = d.to_lowercase();
            for no in ["serverless", "serverlos", "end-to-end", "ende-zu-ende", "p2p"] {
                assert!(!low.contains(no), "{no}: {d}");
            }
        }
    }

    #[test]
    fn every_language_offers_both_files_under_fixed_addresses() {
        for l in Lang::all() {
            let (title, body) = page(l, Some(LINK));
            assert_eq!(title, "Beta");
            for file in ["subraum-beta-setup.exe", "subraum-server-beta.zip", "SHA256SUMS-beta.txt"] {
                assert!(body.contains(&format!("{GITHUB_URL}/releases/download/beta/{file}")), "{}: {file}", l.code());
            }
            assert!(body.contains(text(l).srv_op), "{}: what the operator can read", l.code());
            assert!(body.contains(LINK) && body.contains(&format!("/privacy?lang={}#beta", l.code())));
            assert_eq!(body.matches("<li>").count(), 3, "{}", l.code());
            assert!(!body.contains('{'), "{}: unexpanded placeholder", l.code());
        }
    }

    #[test]
    fn without_an_invite_nothing_is_said_about_a_test_server() {
        for l in Lang::all() {
            let (_, body) = page(l, None);
            assert!(!body.contains("subraum://") && !body.contains(text(l).public) && !body.contains("<li>"), "{}", l.code());
            assert!(body.contains("subraum-beta-setup.exe"));
        }
    }

    #[test]
    fn only_a_link_the_app_accepts_is_an_invite() {
        let fp = "a".repeat(64);
        for ok in [LINK.to_string(), format!(" {LINK}\n"), format!("subraum://s/203.0.113.7:8443/abc?fp={fp}"), "subraum://s/[2001:db8::1]:8443/abc".into()] {
            assert_eq!(invite(Some(ok.clone())).as_deref(), Some(ok.trim()), "{ok}");
        }
        for bad in [
            "", "subraum://s/", "subraum://s/host", "subraum://s//abc", "subraum://s/host/", "squadlink://s/host/abc",
            "https://example.org/abc", "subraum://s/host/<b>x</b>", "subraum://s/ho\"st/abc", "subraum://s/host/abc?fp=12",
            "subraum://s/host:99999/abc", "subraum://s/host:0/abc", "subraum://s/host:/abc", "subraum://s/:::/abc", "subraum://s/a..b/abc",
            "subraum://s/[zz]/abc", "subraum://s/host/abc?x=1", "subraum://s/host/a/b",
        ] {
            assert_eq!(invite(Some(bad.into())), None, "{bad}");
        }
        assert_eq!(invite(Some(format!("subraum://s/{}/abc", "h".repeat(300)))), None);
        assert_eq!(invite(None), None);
    }
}
