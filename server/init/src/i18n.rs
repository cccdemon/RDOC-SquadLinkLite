//! Translations for the server-rendered pages (EN/DE/IT/ES/FR). Language is
//! chosen from `?lang=xx`, else the Accept-Language header, else English.
//!
//! Display size works the same way: `?ui=` wins, else the `subraum_ui` cookie,
//! else normal. It is a server-side setting on purpose — the page CSP forbids
//! scripts, so there is no client-side toggle to be had.

/// Display size. Scales the whole page, not only the type: every length in the
/// stylesheet is rem-based, so lifting the root font size moves spacing, the
/// content column and the schematic with it. That is what people asking for
/// "bigger text" actually want — text alone in a fixed column just reflows into
/// a narrow ribbon.
///
/// Browser zoom does the same job and persists per site; this exists for the
/// people who never learned Ctrl +, which is most of the ones who complain.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Ui {
    Normal,
    Large,
    Larger,
}

impl Ui {
    pub fn code(self) -> &'static str {
        match self {
            Ui::Normal => "md",
            Ui::Large => "lg",
            Ui::Larger => "xl",
        }
    }
    pub fn all() -> [Ui; 3] {
        [Ui::Normal, Ui::Large, Ui::Larger]
    }
    fn parse(code: &str) -> Option<Ui> {
        match code.trim() {
            "md" => Some(Ui::Normal),
            "lg" => Some(Ui::Large),
            "xl" => Some(Ui::Larger),
            _ => None,
        }
    }
    /// `?ui=` wins; else the cookie; else normal.
    pub fn detect(query: Option<&str>, cookie: Option<&str>) -> Ui {
        query
            .and_then(Ui::parse)
            .or_else(|| cookie.and_then(Ui::parse))
            .unwrap_or(Ui::Normal)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Lang {
    En,
    De,
    It,
    Es,
    Fr,
}

pub const GITHUB_URL: &str = "https://github.com/cccdemon/RDOC-SquadLinkLite";
pub const RAUMDOCK_URL: &str = "https://raumdock.org";
/// Microsoft Store product page (Store ID 9N9NR49QFBF4) — the recommended,
/// code-signed install path. The direct/unsigned installer stays as a fallback.
///
/// Survives the rename: the listing was renamed in place to
/// "Subraum Communicator", so the Store ID and package identity are unchanged.
pub const STORE_URL: &str = "https://apps.microsoft.com/detail/9N9NR49QFBF4";
pub const FLEET_URL: &str = "https://suite.raumdock.org/fleetplanner";

impl Lang {
    pub fn code(self) -> &'static str {
        match self {
            Lang::En => "en",
            Lang::De => "de",
            Lang::It => "it",
            Lang::Es => "es",
            Lang::Fr => "fr",
        }
    }
    pub fn all() -> [Lang; 5] {
        [Lang::En, Lang::De, Lang::It, Lang::Es, Lang::Fr]
    }
    fn parse(code: &str) -> Option<Lang> {
        match code.trim().to_ascii_lowercase().get(0..2)? {
            "en" => Some(Lang::En),
            "de" => Some(Lang::De),
            "it" => Some(Lang::It),
            "es" => Some(Lang::Es),
            "fr" => Some(Lang::Fr),
            _ => None,
        }
    }
    /// `?lang=` wins; else the first matching Accept-Language tag; else English.
    pub fn detect(query: Option<&str>, accept: Option<&str>) -> Lang {
        if let Some(q) = query {
            if let Some(l) = Lang::parse(q) {
                return l;
            }
        }
        if let Some(a) = accept {
            for part in a.split(',') {
                let tag = part.split(';').next().unwrap_or("");
                if let Some(l) = Lang::parse(tag) {
                    return l;
                }
            }
        }
        Lang::En
    }
}

/// Screenshots per group of the gallery: the mesh first, then the server mode.
const SHOTS_PER_GROUP: usize = 3;

/// Screenshot gallery for the home page. The images ship inside the binary and
/// are served from `/assets/shot/<n>`; `count` says how many exist. Captions
/// describe the actual screenshots, so adding one means adding its caption here
/// in the same position. The pictures are the real UI rendered with sample
/// data (invented names, no real server).
pub fn screenshots(l: Lang, count: usize) -> String {
    if count == 0 {
        return String::new();
    }
    // Three of the mesh, then three of the server mode: `SHOTS_PER_GROUP`.
    let (groups, caps): ([&str; 2], [&str; 6]) = match l {
        Lang::De => (
            ["Direktverbindung, Ende-zu-Ende: das Mesh", "Dauerhafter Server: Singularity, in Entwicklung"],
            [
                "Start: Session hosten oder mit Link und PIN beitreten",
                "In der Session: Kanäle, Teilnehmer mit Fingerabdruck, Push-to-Talk, Chat",
                "Einstellungen: Mikrofon, Ausgabe, Push-to-Talk, App-Ducking",
                "Ein Server: Kategorien, Funk- und Textkanäle, private Kanäle, Mitglieder mit Rollen",
                "Textkanal: Verlauf mit Markdown, Erwähnungen, Antworten und Dateien",
                "Im Funk auf dem Server: Sprechtaste, Flüsterlisten, Führungskreis",
            ],
        ),
        Lang::It => (
            ["Connessione diretta, end-to-end: la mesh", "Server permanente: Singularity, in sviluppo"],
            [
                "Avvio: ospita una sessione o entra con link e PIN",
                "In sessione: canali, partecipanti con impronta, push-to-talk, chat",
                "Impostazioni: microfono, uscita, push-to-talk, abbassamento app",
                "Un server: categorie, canali vocali e di testo, canali privati, membri con ruoli",
                "Canale di testo: cronologia con Markdown, menzioni, risposte e file",
                "In voce sul server: tasto per parlare, liste di sussurro, circolo di comando",
            ],
        ),
        Lang::Es => (
            ["Conexión directa, de extremo a extremo: la malla", "Servidor permanente: Singularity, en desarrollo"],
            [
                "Inicio: alojar una sesión o entrar con enlace y PIN",
                "En sesión: canales, participantes con huella, pulsar para hablar, chat",
                "Ajustes: micrófono, salida, pulsar para hablar, atenuar apps",
                "Un servidor: categorías, canales de voz y de texto, canales privados, miembros con roles",
                "Canal de texto: historial con Markdown, menciones, respuestas y archivos",
                "En voz en el servidor: tecla de habla, listas de susurro, círculo de mando",
            ],
        ),
        Lang::Fr => (
            ["Connexion directe, de bout en bout : le maillage", "Serveur permanent : Singularity, en développement"],
            [
                "Démarrage : héberger une session ou rejoindre avec lien et PIN",
                "En session : canaux, participants avec empreinte, push-to-talk, chat",
                "Réglages : micro, sortie, push-to-talk, atténuation des apps",
                "Un serveur : catégories, canaux vocaux et de texte, canaux privés, membres avec rôles",
                "Canal de texte : historique avec Markdown, mentions, réponses et fichiers",
                "En vocal sur le serveur : touche de parole, listes de chuchotement, cercle de commandement",
            ],
        ),
        Lang::En => (
            ["Direct connection, end to end: the mesh", "Persistent server: Singularity, in development"],
            [
                "Start: host a session or join with link and PIN",
                "In a session: channels, roster with fingerprints, push-to-talk, chat",
                "Settings: microphone, output, push-to-talk, app ducking",
                "A server: categories, voice and text channels, private channels, members with roles",
                "Text channel: history with Markdown, mentions, replies and files",
                "In voice on the server: talk key, whisper lists, command circle",
            ],
        ),
    };
    let mut out = String::new();
    for (g, title) in groups.iter().enumerate() {
        let from = g * SHOTS_PER_GROUP + 1;
        let to = ((g + 1) * SHOTS_PER_GROUP).min(count).min(caps.len());
        if from > to {
            break;
        }
        let mut grid = String::new();
        for n in from..=to {
            let cap = caps[n - 1];
            grid.push_str(&format!(
                // Relative on purpose: with an absolute base URL the CSP (img-src 'self')
                // breaks the gallery whenever PUBLIC_BASE and the page origin differ,
                // e.g. a proxy host or a local test rig.
                r#"<figure class="shot"><a href="/assets/shot/{n}" target="_blank" rel="noopener"><img src="/assets/shot/{n}" alt="{cap}" loading="lazy"></a><figcaption>{cap}</figcaption></figure>"#
            ));
        }
        out.push_str(&format!(r#"<h3>{title}</h3><div class="shots">{grid}</div>"#));
    }
    out
}

/// Short social-share (OpenGraph) description, one line per language. No quotes
/// or markup — it is injected verbatim into an `og:description` attribute.
pub fn meta_desc(l: Lang) -> &'static str {
    match l {
        Lang::En => "Serverless P2P voice for small squads. Push-to-talk, no account, no recording. End-to-end and post-quantum encrypted.",
        Lang::De => "Serverloser P2P-Voicechat für kleine Crews. Push-to-Talk, ohne Account, ohne Aufnahme. Ende-zu-Ende und post-quanten-verschlüsselt.",
        Lang::It => "Voice chat P2P senza server per piccoli gruppi. Push-to-talk, senza account, senza registrazioni. Cifrato end-to-end e post-quantistico.",
        Lang::Es => "Chat de voz P2P sin servidor para grupos pequeños. Pulsar para hablar, sin cuenta, sin grabación. Cifrado de extremo a extremo y poscuántico.",
        Lang::Fr => "Chat vocal P2P sans serveur pour petites équipes. Push-to-talk, sans compte, sans enregistrement. Chiffré de bout en bout et post-quantique.",
    }
}

/// Footer nav labels: [Download, Privacy, Legal, License].
pub fn nav(l: Lang) -> [&'static str; 4] {
    match l {
        Lang::En => ["Download", "Privacy", "Legal notice", "License"],
        Lang::De => ["Download", "Datenschutz", "Impressum", "Lizenz"],
        Lang::It => ["Download", "Privacy", "Note legali", "Licenza"],
        Lang::Es => ["Descargar", "Privacidad", "Aviso legal", "Licencia"],
        Lang::Fr => ["Télécharger", "Confidentialité", "Mentions légales", "Licence"],
    }
}

/// Language switcher: links to the same path with each `?lang=`.
pub fn switcher(path: &str, cur: Lang, ui: Ui) -> String {
    let mut s = String::from("<nav class=\"lang\">");
    for l in Lang::all() {
        let on = if l == cur { " class=\"on\"" } else { "" };
        s.push_str(&format!(
            "<a href=\"{path}?lang={code}&amp;ui={u}\"{on}>{label}</a>",
            code = l.code(),
            u = ui.code(),
            label = l.code().to_uppercase(),
        ));
    }
    s.push_str("</nav>");
    // Three A's at rising sizes: the control demonstrates itself, so it needs no
    // word in five languages. The `title`/`aria-label` carry the meaning for
    // screen readers, which get nothing from a font size.
    s.push_str(&format!(
        "<nav class=\"uisize\" aria-label=\"{}\">",
        ui_aria(cur)
    ));
    for u in Ui::all() {
        let on = if u == ui { " on" } else { "" };
        s.push_str(&format!(
            "<a class=\"{size}{on}\" href=\"{path}?lang={code}&amp;ui={u2}\" title=\"{title}\">A</a>",
            size = u.code(),
            code = cur.code(),
            u2 = u.code(),
            title = ui_title(cur, u),
        ));
    }
    s.push_str("</nav>");
    s
}

/// The size control needs a name for screen readers; the three A's alone say
/// nothing when read out.
fn ui_aria(l: Lang) -> &'static str {
    match l {
        Lang::De => "Schriftgröße",
        Lang::It => "Dimensione del testo",
        Lang::Es => "Tamaño del texto",
        Lang::Fr => "Taille du texte",
        Lang::En => "Text size",
    }
}

fn ui_title(l: Lang, u: Ui) -> &'static str {
    match (l, u) {
        (Lang::De, Ui::Normal) => "Normal",
        (Lang::De, Ui::Large) => "Groß",
        (Lang::De, Ui::Larger) => "Sehr groß",
        (Lang::It, Ui::Normal) => "Normale",
        (Lang::It, Ui::Large) => "Grande",
        (Lang::It, Ui::Larger) => "Molto grande",
        (Lang::Es, Ui::Normal) => "Normal",
        (Lang::Es, Ui::Large) => "Grande",
        (Lang::Es, Ui::Larger) => "Muy grande",
        (Lang::Fr, Ui::Normal) => "Normale",
        (Lang::Fr, Ui::Large) => "Grande",
        (Lang::Fr, Ui::Larger) => "Très grande",
        (Lang::En, Ui::Normal) => "Normal",
        (Lang::En, Ui::Large) => "Large",
        (Lang::En, Ui::Larger) => "Extra large",
    }
}

// ── Pages ────────────────────────────────────────────────────────────────────

/// Primary "Get it from Microsoft Store" button with an inline Microsoft logo
/// (inline SVG → no external image, works under the page CSP).
fn store_badge(label: &str) -> String {
    format!(
        r##"<a class="dl store" href="{STORE_URL}"><svg width="18" height="18" viewBox="0 0 24 24" aria-hidden="true"><rect x="1" y="1" width="10" height="10" fill="#f25022"/><rect x="13" y="1" width="10" height="10" fill="#7fba00"/><rect x="1" y="13" width="10" height="10" fill="#00a4ef"/><rect x="13" y="13" width="10" height="10" fill="#ffb900"/></svg>{label}</a>"##
    )
}

/// The topology schematic that carries the home page. It draws the one thing
/// that makes this product what it is: a dashed star for control (every peer
/// talks to the signaling service) laid over a solid mesh for data (every peer
/// talks to every other peer directly). The two link styles are the argument —
/// audio never touches the centre.
///
/// The mesh and the peer dots carry Patina, the brand's colour for one data
/// series; the control star stays Steel. Solid versus dashed already says it,
/// so the schematic still reads with no colour at all.
fn topology_svg(t: &HomeText) -> String {
    // Peers on a shallow arc; signaling box centred above them.
    let peers = [(80, 176), (268, 222), (452, 222), (640, 176)];
    let mut mesh = String::new();
    for i in 0..peers.len() {
        for j in (i + 1)..peers.len() {
            mesh.push_str(&format!(
                r#"<line x1="{}" y1="{}" x2="{}" y2="{}"/>"#,
                peers[i].0, peers[i].1, peers[j].0, peers[j].1
            ));
        }
    }
    let mut ctrl = String::new();
    let mut dots = String::new();
    for (x, y) in peers {
        ctrl.push_str(&format!(r#"<line x1="360" y1="74" x2="{x}" y2="{y}"/>"#));
        dots.push_str(&format!(r#"<circle cx="{x}" cy="{y}" r="9"/>"#));
    }
    format!(
        r##"<figure class="diagram">
<svg viewBox="0 0 720 250" role="img" aria-label="{alt}">
<title>{alt}</title>
<g stroke="var(--accent-2)" stroke-width="2.5" stroke-linecap="round">{mesh}</g>
<g stroke="var(--dim)" stroke-width="1.5" stroke-dasharray="3 7" stroke-linecap="round" opacity=".7">{ctrl}</g>
<rect x="252" y="14" width="216" height="60" fill="var(--bg)" stroke="var(--dim)" stroke-width="1.5"/>
<text x="360" y="40" text-anchor="middle" fill="var(--ink)" font-size="16" font-family="IBM Plex Mono,ui-monospace,monospace">{srv}</text>
<text x="360" y="60" text-anchor="middle" fill="var(--dim)" font-size="12" font-family="IBM Plex Mono,ui-monospace,monospace">{srv_sub}</text>
<g fill="var(--accent-2)">{dots}</g>
</svg>
<figcaption>── {data} &nbsp;&nbsp; ┄┄ {ctrl_l}</figcaption>
</figure>"##,
        alt = t.dia_alt,
        srv = t.dia_server,
        srv_sub = t.dia_server_sub,
        data = t.dia_legend_data,
        ctrl_l = t.dia_legend_ctrl,
    )
}

/// Every string the home page needs, in one place per language. The layout below
/// exists exactly once, so a structural change cannot drift between languages.
struct HomeText {
    title: &'static str,
    eyebrow: &'static str,
    lede: &'static str,
    renamed: &'static str,
    dia_alt: &'static str,
    dia_server: &'static str,
    dia_server_sub: &'static str,
    dia_legend_data: &'static str,
    dia_legend_ctrl: &'static str,
    planes_eyebrow: &'static str,
    p2p_tag: &'static str,
    p2p_h: &'static str,
    p2p_b: &'static str,
    srv_tag: &'static str,
    srv_h: &'static str,
    srv_b: &'static str,
    spec_eyebrow: &'static str,
    spec_h: &'static str,
    spec_rows: [&'static str; 6],
    spec_seen: &'static str,
    spec_never: &'static str,
    steps_eyebrow: &'static str,
    steps_h: &'static str,
    steps: [&'static str; 3],
    get_eyebrow: &'static str,
    get_h: &'static str,
    store_btn: &'static str,
    store_note: &'static str,
    all_dl: &'static str,
    announce: &'static str,
    shots_eyebrow: &'static str,
    links_eyebrow: &'static str,
    l_fleet: &'static str,
    l_src: &'static str,
    l_legal: &'static str,
    l_priv: &'static str,
    l_lic: &'static str,
}

pub fn home(l: Lang, base: &str, shots: usize) -> (&'static str, String) {
    let t = home_text(l);
    let r = road_text(l);
    let lc = l.code();
    // No screenshots on disk → no gallery section at all, rather than a heading
    // over six broken images.
    let shots_section = match screenshots(l, shots) {
        s if s.is_empty() => String::new(),
        s => format!(
            "<section class=\"sec\">\n<p class=\"eyebrow\">{}</p>\n{s}\n</section>\n",
            t.shots_eyebrow
        ),
    };
    // First three rows are what the signaling service must see to broker a
    // connection; the last three are what it structurally cannot see.
    let spec: String = t
        .spec_rows
        .iter()
        .enumerate()
        .map(|(i, label)| {
            let (cls, val) = if i < 3 { ("yes", t.spec_seen) } else { ("no", t.spec_never) };
            format!(r#"<div><span class="k">{label}</span><span class="v {cls}">{val}</span></div>"#)
        })
        .collect();
    let steps: String = t.steps.iter().map(|s| format!("<li>{s}</li>")).collect();

    let body = format!(
        r#"<section class="sec hero">
<p class="eyebrow">{eyebrow}</p>
<h1>subraum</h1>
<p class="tagline">encrypted communication</p>
<p class="lede">{lede}</p>
<p class="muted prose">{renamed}</p>
<p class="prose"><a href="{status_href}">{hero_link}</a></p>
{diagram}
</section>

<section class="sec">
<p class="eyebrow">{planes_eyebrow}</p>
<div class="planes">
<div class="plane p2p"><span class="tag">{p2p_tag}</span><h3>{p2p_h}</h3><p>{p2p_b}</p></div>
<div class="plane srv"><span class="tag">{srv_tag}</span><h3>{srv_h}</h3><p>{srv_b}</p></div>
</div>
</section>

<section class="sec">
<p class="eyebrow">{spec_eyebrow}</p>
<h2>{spec_h}</h2>
<div class="spec prose">{spec}</div>
</section>

<section class="sec">
<p class="eyebrow">{steps_eyebrow}</p>
<h2>{steps_h}</h2>
<ol class="steps">{steps}</ol>
</section>

<section class="sec">
<p class="eyebrow">{get_eyebrow}</p>
<h2>{get_h}</h2>
<p>{store}</p>
<p class="muted prose">{store_note}</p>
<p><a class="dl" href="{base}/get">{all_dl}</a></p>
<p class="announce prose">{announce}</p>
</section>

{road}
{shots}
<section class="sec">
<p class="eyebrow">{links_eyebrow}</p>
<p class="links">
<a href="{RAUMDOCK_URL}">raumdock.org</a>
<a href="{FLEET_URL}">{l_fleet}</a>
<a href="{GITHUB_URL}">{l_src}</a>
</p>
<p class="muted"><a href="/privacy?lang={lc}">{l_priv}</a> · <a href="/legal?lang={lc}">{l_legal}</a> · <a href="/license?lang={lc}">{l_lic}</a></p>
{credits}
</section>"#,
        eyebrow = t.eyebrow,
        lede = t.lede,
        renamed = t.renamed,
        hero_link = r.hero_link,
        status_href = "#status",
        road = road_sections(&r),
        diagram = topology_svg(&t),
        planes_eyebrow = t.planes_eyebrow,
        p2p_tag = t.p2p_tag,
        p2p_h = t.p2p_h,
        p2p_b = t.p2p_b,
        srv_tag = t.srv_tag,
        srv_h = t.srv_h,
        srv_b = t.srv_b,
        spec_eyebrow = t.spec_eyebrow,
        spec_h = t.spec_h,
        spec = spec,
        steps_eyebrow = t.steps_eyebrow,
        steps_h = t.steps_h,
        steps = steps,
        get_eyebrow = t.get_eyebrow,
        get_h = t.get_h,
        store = store_badge(t.store_btn),
        store_note = t.store_note,
        all_dl = t.all_dl,
        announce = t.announce,
        shots = shots_section,
        links_eyebrow = t.links_eyebrow,
        l_fleet = t.l_fleet,
        l_src = t.l_src,
        l_priv = t.l_priv,
        l_legal = t.l_legal,
        l_lic = t.l_lic,
        credits = credits(l),
        base = base,
        lc = lc,
    );
    (t.title, body)
}

fn home_text(l: Lang) -> HomeText {
    match l {
        Lang::En => HomeText {
            title: "What is this?",
            eyebrow: "Serverless voice mesh · <b>warn-cap 12 · hard-cap 16</b>",
            lede: "Push-to-talk voice and chat for a small squad. Audio goes straight from player to player. No account, no recording, no media server in the middle.",
            renamed: "Previously released as SquadLink Lite. Renamed to subraum because an unrelated app already goes by \"SquadLink\". The rename rules out the confusion. Same app, same team.",
            dia_alt: "Four peers connected directly to each other for voice, each with a separate dashed control link to the signaling service.",
            dia_server: "InitConnection",
            dia_server_sub: "signaling only",
            dia_legend_data: "voice + chat, peer to peer (Opus, DTLS-SRTP)",
            dia_legend_ctrl: "control: SDP, ICE, roster, PIN",
            planes_eyebrow: "Two planes",
            p2p_tag: "Data plane",
            p2p_h: "Between players",
            p2p_b: "Every peer holds a direct encrypted link to every other peer. Voice and chat travel only there. One shared room key seals group audio. The app encodes and seals each frame once, then sends it to every peer.",
            srv_tag: "Control plane",
            srv_h: "One small service",
            srv_b: "InitConnection introduces peers to each other and keeps the roster and session PIN. It relays the handshake, then steps aside. It cannot decrypt what follows.",
            spec_eyebrow: "What crosses the centre",
            spec_h: "The signaling service sees exactly this",
            spec_rows: ["room name", "session PIN", "ICE candidates (IPs)", "voice audio", "chat messages", "room key"],
            spec_seen: "relayed",
            spec_never: "never leaves the peers",
            steps_eyebrow: "Getting a squad in",
            steps_h: "Three steps, no configuration",
            steps: [
                "The host creates a session in the app and gets a link and a 6-digit PIN.",
                "Mates open the link, install the app, enter code and PIN.",
                "The session stays alive while members are connected (max. 24&nbsp;hours).",
            ],
            get_eyebrow: "Install",
            get_h: "Get subraum",
            store_btn: "Get it from Microsoft Store",
            store_note: "Microsoft signs the Store version, so it shows no warning. The direct installer is unsigned → Windows SmartScreen warns: \"More info\" then \"Run anyway\".",
            all_dl: "All downloads &amp; checksums →",
            announce: "Now on <strong>Windows, Linux (incl. SteamOS / Steam&nbsp;Deck), macOS and Android</strong>. <strong>iOS</strong> is finished and runs on-device. Only the App&nbsp;Store release is blocked on the Apple developer licence. <a href=\"https://twitch.tv/JustCallMeDeimos\">Support the stream</a> to make it happen.",
            shots_eyebrow: "The app",
            links_eyebrow: "Elsewhere",
            l_fleet: "RDOC Fleet Manager",
            l_src: "Source on GitHub",
            l_legal: "Legal notice",
            l_priv: "Privacy",
            l_lic: "License",
        },
        Lang::De => HomeText {
            title: "Was ist das?",
            eyebrow: "Serverloses Voice-Mesh · <b>Warn-Cap 12 · Hard-Cap 16</b>",
            lede: "Push-to-Talk-Sprache und Chat für eine kleine Crew. Der Ton läuft direkt von Spieler zu Spieler. Ohne Account, ohne Aufnahme, ohne Medienserver dazwischen.",
            renamed: "Früher veröffentlicht als SquadLink Lite. Umbenannt in subraum, weil bereits eine andere App den Namen „SquadLink\" trägt. Die Umbenennung schließt Verwechslungen aus. Gleiche App, gleiches Team.",
            dia_alt: "Vier Teilnehmer sind für Sprache direkt miteinander verbunden, jeder zusätzlich über eine gestrichelte Steuerverbindung mit dem Signaling-Dienst.",
            dia_server: "InitConnection",
            dia_server_sub: "nur Signaling",
            dia_legend_data: "Sprache + Chat, direkt zwischen Peers (Opus, DTLS-SRTP)",
            dia_legend_ctrl: "Steuerung: SDP, ICE, Teilnehmerliste, PIN",
            planes_eyebrow: "Zwei Ebenen",
            p2p_tag: "Datenebene",
            p2p_h: "Zwischen den Spielern",
            p2p_b: "Jeder Teilnehmer hält eine direkte verschlüsselte Verbindung zu jedem anderen. Sprache und Chat laufen ausschließlich dort. Ein gemeinsamer Room-Key sichert die Gruppensprache. Die App kodiert und versiegelt jeden Frame einmal und schickt ihn dann an alle Teilnehmer.",
            srv_tag: "Steuerebene",
            srv_h: "Ein kleiner Dienst",
            srv_b: "InitConnection stellt die Teilnehmer einander vor und verwaltet Liste und Session-PIN. Er vermittelt den Handshake und tritt dann zur Seite. Was danach läuft, kann er nicht entschlüsseln.",
            spec_eyebrow: "Was durch die Mitte geht",
            spec_h: "Genau das sieht der Signaling-Dienst",
            spec_rows: ["Room-Name", "Session-PIN", "ICE-Kandidaten (IPs)", "Sprache", "Chat-Nachrichten", "Room-Key"],
            spec_seen: "wird vermittelt",
            spec_never: "verlässt die Peers nie",
            steps_eyebrow: "Crew reinholen",
            steps_h: "Drei Schritte, keine Konfiguration",
            steps: [
                "Host erstellt in der App eine Session und erhält einen Link und eine 6-stellige PIN.",
                "Mitspieler öffnen den Link, installieren die App, geben Code und PIN ein.",
                "Die Session bleibt bestehen, solange Teilnehmer verbunden sind (maximal 24&nbsp;Stunden).",
            ],
            get_eyebrow: "Installieren",
            get_h: "subraum holen",
            store_btn: "Im Microsoft Store holen",
            store_note: "Microsoft signiert die Store-Version, deshalb warnt sie nicht. Der direkte Installer ist unsigniert → Windows SmartScreen warnt: „Weitere Informationen\" → „Trotzdem ausführen\".",
            all_dl: "Alle Downloads &amp; Prüfsummen →",
            announce: "Jetzt für <strong>Windows, Linux (inkl. SteamOS / Steam&nbsp;Deck), macOS und Android</strong>. <strong>iOS</strong> ist fertig und läuft auf dem Gerät. Nur die Veröffentlichung im App&nbsp;Store scheitert aber noch an der Apple-Entwickler-Lizenz. <a href=\"https://twitch.tv/JustCallMeDeimos\">Unterstütze den Stream</a>, um das möglich zu machen.",
            shots_eyebrow: "Die App",
            links_eyebrow: "Weiterführend",
            l_fleet: "RDOC Fleetmanager",
            l_src: "Quellcode auf GitHub",
            l_legal: "Impressum",
            l_priv: "Datenschutz",
            l_lic: "Lizenz",
        },
        Lang::It => HomeText {
            title: "Che cos'è?",
            eyebrow: "Voice mesh senza server · <b>soglia 12 · limite 16</b>",
            lede: "Voce push-to-talk e chat per un piccolo gruppo. L'audio passa direttamente da giocatore a giocatore. Senza account, senza registrazioni, senza media server nel mezzo.",
            renamed: "Pubblicata in precedenza come SquadLink Lite. Rinominata in subraum perché esiste già un'altra app chiamata \"SquadLink\". Il cambio di nome evita ogni confusione. Stessa app, stesso team.",
            dia_alt: "Quattro partecipanti collegati direttamente tra loro per la voce, ciascuno con un collegamento di controllo tratteggiato verso il servizio di signaling.",
            dia_server: "InitConnection",
            dia_server_sub: "solo signaling",
            dia_legend_data: "voce + chat, da peer a peer (Opus, DTLS-SRTP)",
            dia_legend_ctrl: "controllo: SDP, ICE, elenco, PIN",
            planes_eyebrow: "Due piani",
            p2p_tag: "Piano dati",
            p2p_h: "Tra i giocatori",
            p2p_b: "Ogni partecipante mantiene un collegamento cifrato diretto con ogni altro. Voce e chat viaggiano solo lì. Una chiave di stanza condivisa protegge l'audio di gruppo. L'app codifica e sigilla ogni frame una volta sola, poi lo invia a tutti i partecipanti.",
            srv_tag: "Piano di controllo",
            srv_h: "Un piccolo servizio",
            srv_b: "InitConnection presenta i partecipanti tra loro e gestisce l'elenco e il PIN di sessione. Media l'handshake e poi si fa da parte. Non può decifrare ciò che segue.",
            spec_eyebrow: "Cosa passa dal centro",
            spec_h: "Il servizio di signaling vede esattamente questo",
            spec_rows: ["nome della stanza", "PIN di sessione", "candidati ICE (IP)", "audio della voce", "messaggi di chat", "chiave di stanza"],
            spec_seen: "viene mediato",
            spec_never: "non lascia mai i peer",
            steps_eyebrow: "Far entrare il gruppo",
            steps_h: "Tre passaggi, nessuna configurazione",
            steps: [
                "L'host crea una sessione nell'app e riceve un link e un PIN di 6 cifre.",
                "I compagni aprono il link, installano l'app, inseriscono codice e PIN.",
                "La sessione resta attiva finché ci sono partecipanti collegati (max 24&nbsp;ore).",
            ],
            get_eyebrow: "Installazione",
            get_h: "Ottieni subraum",
            store_btn: "Scarica dal Microsoft Store",
            store_note: "Microsoft firma la versione dello Store, quindi non mostra avvisi. L'installer diretto non è firmato → Windows SmartScreen avvisa: \"Ulteriori informazioni\" → \"Esegui comunque\".",
            all_dl: "Tutti i download e i checksum →",
            announce: "Ora su <strong>Windows, Linux (incl. SteamOS / Steam&nbsp;Deck), macOS e Android</strong>. <strong>iOS</strong> è pronto e gira sul dispositivo. Solo la pubblicazione sull'App&nbsp;Store è bloccata dalla licenza sviluppatore Apple. <a href=\"https://twitch.tv/JustCallMeDeimos\">Sostieni lo stream</a> per renderlo possibile.",
            shots_eyebrow: "L'app",
            links_eyebrow: "Altrove",
            l_fleet: "RDOC Fleet Manager",
            l_src: "Codice su GitHub",
            l_legal: "Note legali",
            l_priv: "Privacy",
            l_lic: "Licenza",
        },
        Lang::Es => HomeText {
            title: "¿Qué es esto?",
            eyebrow: "Malla de voz sin servidor · <b>aviso 12 · límite 16</b>",
            lede: "Voz por pulsar para hablar y chat para un grupo pequeño. El audio va directo de jugador a jugador. Sin cuenta, sin grabación, sin servidor de medios en medio.",
            renamed: "Publicada anteriormente como SquadLink Lite. Renombrada a subraum porque ya existe otra aplicación llamada \"SquadLink\". El cambio de nombre evita la confusión. La misma app, el mismo equipo.",
            dia_alt: "Cuatro participantes conectados directamente entre sí para la voz, cada uno con un enlace de control discontinuo hacia el servicio de señalización.",
            dia_server: "InitConnection",
            dia_server_sub: "solo señalización",
            dia_legend_data: "voz + chat, entre pares (Opus, DTLS-SRTP)",
            dia_legend_ctrl: "control: SDP, ICE, lista, PIN",
            planes_eyebrow: "Dos planos",
            p2p_tag: "Plano de datos",
            p2p_h: "Entre los jugadores",
            p2p_b: "Cada participante mantiene un enlace cifrado directo con todos los demás. La voz y el chat solo circulan ahí. Una clave de sala compartida protege el audio del grupo. La app codifica y sella cada trama una sola vez, luego la envía a todos los participantes.",
            srv_tag: "Plano de control",
            srv_h: "Un servicio pequeño",
            srv_b: "InitConnection presenta a los participantes entre sí y guarda la lista y el PIN de sesión. Media el saludo inicial y luego se aparta. No puede descifrar lo que sigue.",
            spec_eyebrow: "Qué pasa por el centro",
            spec_h: "El servicio de señalización ve exactamente esto",
            spec_rows: ["nombre de la sala", "PIN de sesión", "candidatos ICE (IP)", "audio de voz", "mensajes de chat", "clave de sala"],
            spec_seen: "se media",
            spec_never: "nunca sale de los pares",
            steps_eyebrow: "Meter al grupo",
            steps_h: "Tres pasos, sin configuración",
            steps: [
                "El anfitrión crea una sesión en la app y obtiene un enlace y un PIN de 6 dígitos.",
                "Los compañeros abren el enlace, instalan la app e introducen código y PIN.",
                "La sesión sigue activa mientras haya participantes conectados (máx. 24&nbsp;horas).",
            ],
            get_eyebrow: "Instalación",
            get_h: "Consigue subraum",
            store_btn: "Descargar de Microsoft Store",
            store_note: "Microsoft firma la versión de la Store, por eso no muestra avisos. El instalador directo no está firmado → Windows SmartScreen avisa: \"Más información\" → \"Ejecutar de todas formas\".",
            all_dl: "Todas las descargas y sumas de verificación →",
            announce: "Ya en <strong>Windows, Linux (incl. SteamOS / Steam&nbsp;Deck), macOS y Android</strong>. <strong>iOS</strong> está terminado y funciona en el dispositivo. Solo la publicación en la App&nbsp;Store depende de la licencia de desarrollador de Apple. <a href=\"https://twitch.tv/JustCallMeDeimos\">Apoya el stream</a> para hacerlo posible.",
            shots_eyebrow: "La app",
            links_eyebrow: "En otros sitios",
            l_fleet: "RDOC Fleet Manager",
            l_src: "Código en GitHub",
            l_legal: "Aviso legal",
            l_priv: "Privacidad",
            l_lic: "Licencia",
        },
        Lang::Fr => HomeText {
            title: "Qu'est-ce que c'est ?",
            eyebrow: "Maillage vocal sans serveur · <b>alerte 12 · limite 16</b>",
            lede: "Voix en push-to-talk et chat pour une petite équipe. L'audio va directement d'un joueur à l'autre. Sans compte, sans enregistrement, sans serveur média au milieu.",
            renamed: "Publiée auparavant sous le nom SquadLink Lite. Renommée subraum car une autre application porte déjà le nom « SquadLink ». Ce changement évite toute confusion. Même app, même équipe.",
            dia_alt: "Quatre participants reliés directement entre eux pour la voix, chacun avec une liaison de contrôle en pointillés vers le service de signalisation.",
            dia_server: "InitConnection",
            dia_server_sub: "signalisation seule",
            dia_legend_data: "voix + chat, de pair à pair (Opus, DTLS-SRTP)",
            dia_legend_ctrl: "contrôle : SDP, ICE, liste, PIN",
            planes_eyebrow: "Deux plans",
            p2p_tag: "Plan de données",
            p2p_h: "Entre les joueurs",
            p2p_b: "Chaque participant garde une liaison chiffrée directe avec tous les autres. La voix et le chat n'y circulent que là. Une clé de salon partagée protège l'audio de groupe. L'app encode et scelle chaque trame une seule fois, puis l'envoie à tous les participants.",
            srv_tag: "Plan de contrôle",
            srv_h: "Un petit service",
            srv_b: "InitConnection présente les participants entre eux et tient la liste et le code PIN de session. Il relaie la poignée de main puis s'efface. Il ne peut pas déchiffrer ce qui suit.",
            spec_eyebrow: "Ce qui passe par le centre",
            spec_h: "Le service de signalisation voit exactement ceci",
            spec_rows: ["nom du salon", "PIN de session", "candidats ICE (IP)", "audio de la voix", "messages de chat", "clé de salon"],
            spec_seen: "relayé",
            spec_never: "ne quitte jamais les pairs",
            steps_eyebrow: "Faire entrer l'équipe",
            steps_h: "Trois étapes, aucune configuration",
            steps: [
                "L'hôte crée une session dans l'app et obtient un lien et un code PIN à 6 chiffres.",
                "Les coéquipiers ouvrent le lien, installent l'app, saisissent le code et le PIN.",
                "La session reste active tant que des participants sont connectés (max. 24&nbsp;heures).",
            ],
            get_eyebrow: "Installation",
            get_h: "Obtenir subraum",
            store_btn: "Obtenir sur le Microsoft Store",
            store_note: "Microsoft signe la version du Store, elle n'affiche donc aucun avertissement. L'installeur direct n'est pas signé → Windows SmartScreen avertit : « Informations complémentaires » → « Exécuter quand même ».",
            all_dl: "Tous les téléchargements et sommes de contrôle →",
            announce: "Désormais sur <strong>Windows, Linux (dont SteamOS / Steam&nbsp;Deck), macOS et Android</strong>. <strong>iOS</strong> est prêt et tourne sur l'appareil. Seule la publication sur l'App&nbsp;Store est bloquée par la licence développeur Apple. <a href=\"https://twitch.tv/JustCallMeDeimos\">Soutiens le stream</a> pour rendre ça possible.",
            shots_eyebrow: "L'application",
            links_eyebrow: "Ailleurs",
            l_fleet: "RDOC Fleet Manager",
            l_src: "Code sur GitHub",
            l_legal: "Mentions légales",
            l_priv: "Confidentialité",
            l_lic: "Licence",
        },
    }
}

// ── Home page: development status and target picture ─────────────────────────

/// State of each row of the status table, as an index into `RoadText::states`
/// (released, in test, built, in progress, in design, planned). It lives here once and not per
/// language, so a translation cannot disagree about what is released.
const ROAD_STATE: [usize; 17] = [0, 2, 1, 1, 1, 1, 1, 1, 1, 1, 3, 4, 4, 4, 4, 5, 5];

/// Every string of the two sections "development status" and "target picture"
/// on the home page. The claims in it are bound by the project rules: voice is
/// never called end-to-end without naming the mode, and text is never called
/// encrypted without saying that the operator can read it.
struct RoadText {
    hero_link: &'static str,
    st_eyebrow: &'static str,
    st_h: &'static str,
    st_intro: &'static str,
    states: [&'static str; 6],
    rows: [(&'static str, &'static str); 17],
    now_h: &'static str,
    now: [(&'static str, &'static str); 4],
    vi_eyebrow: &'static str,
    vi_h: &'static str,
    vi_intro: &'static str,
    mesh_tag: &'static str,
    mesh_h: &'static str,
    mesh_b: &'static str,
    sg_tag: &'static str,
    sg_h: &'static str,
    sg_b: &'static str,
    dia_alt: &'static str,
    dia_server_sub: &'static str,
    dia_legend_data: &'static str,
    dia_legend_ctrl: &'static str,
    op_h: &'static str,
    op_intro: &'static str,
    op_rows: [(&'static str, &'static str); 6],
    vi_out: &'static str,
    in_eyebrow: &'static str,
    in_h: &'static str,
    in_notice: &'static str,
    in_intro: &'static str,
    in_steps: [&'static str; 6],
    in_notes: [(&'static str, &'static str); 4],
    in_more: &'static str,
}

/// The schematic of the server mode, drawn with the same parts as the mesh
/// schematic so the two can be compared: here every member has a link to the
/// server and none to another member. Solid is voice, dashed is control and
/// text; the two run side by side.
fn server_svg(t: &RoadText) -> String {
    let peers = [(80.0_f64, 176.0_f64), (268.0, 222.0), (452.0, 222.0), (640.0, 176.0)];
    let (sx, sy) = (360.0_f64, 74.0_f64);
    let mut voice = String::new();
    let mut ctrl = String::new();
    let mut dots = String::new();
    for (x, y) in peers {
        // Shift the two lines apart along the normal of the link.
        let (dx, dy) = (x - sx, y - sy);
        let len = (dx * dx + dy * dy).sqrt();
        let (nx, ny) = (-dy / len * 5.0, dx / len * 5.0);
        voice.push_str(&format!(
            r#"<line x1="{:.1}" y1="{:.1}" x2="{:.1}" y2="{:.1}"/>"#,
            sx + nx, sy + ny, x + nx, y + ny
        ));
        ctrl.push_str(&format!(
            r#"<line x1="{:.1}" y1="{:.1}" x2="{:.1}" y2="{:.1}"/>"#,
            sx - nx, sy - ny, x - nx, y - ny
        ));
        dots.push_str(&format!(r#"<circle cx="{x}" cy="{y}" r="9"/>"#));
    }
    format!(
        r##"<figure class="diagram">
<svg viewBox="0 0 720 250" role="img" aria-label="{alt}">
<title>{alt}</title>
<g stroke="var(--accent-2)" stroke-width="2.5" stroke-linecap="round">{voice}</g>
<g stroke="var(--dim)" stroke-width="1.5" stroke-dasharray="3 7" stroke-linecap="round" opacity=".7">{ctrl}</g>
<rect x="252" y="14" width="216" height="60" fill="var(--bg)" stroke="var(--dim)" stroke-width="1.5"/>
<text x="360" y="40" text-anchor="middle" fill="var(--ink)" font-size="16" font-family="IBM Plex Mono,ui-monospace,monospace">Singularity</text>
<text x="360" y="60" text-anchor="middle" fill="var(--dim)" font-size="12" font-family="IBM Plex Mono,ui-monospace,monospace">{sub}</text>
<g fill="var(--accent-2)">{dots}</g>
</svg>
<figcaption>── {data} &nbsp;&nbsp; ┄┄ {ctrl_l}</figcaption>
</figure>"##,
        alt = t.dia_alt,
        sub = t.dia_server_sub,
        data = t.dia_legend_data,
        ctrl_l = t.dia_legend_ctrl,
    )
}

/// The branch the installation guide builds from, and the operator guide in it.
const SERVER_BRANCH: &str = "main";

/// The commands of the installation guide, one block per step. They are the
/// same in every language and follow `deploy/singularity/README.md`.
fn install_commands() -> [String; 6] {
    [
        format!("git clone {GITHUB_URL}.git\ncd RDOC-SquadLinkLite\ngit checkout {SERVER_BRANCH}"),
        "cd deploy/singularity\ncp .env.example .env".to_string(),
        "docker compose up -d --build".to_string(),
        "docker compose logs singularity | grep &quot;TLS fingerprint&quot;".to_string(),
        "docker compose exec singularity subraum-singularity invite\n\nsubraum://s/&lt;host&gt;:8443/&lt;code&gt;?fp=&lt;sha256&gt;".to_string(),
        "docker compose exec singularity subraum-singularity owner-code".to_string(),
    ]
}

/// The three sections (status, target picture, installation), ready to place
/// in the home page.
fn road_sections(t: &RoadText) -> String {
    let rows: String = t
        .rows
        .iter()
        .zip(ROAD_STATE)
        .map(|((label, text), state)| {
            format!(
                r#"<div><span class="k">{label}</span><span class="st">{}</span><span class="v">{text}</span></div>"#,
                t.states[state]
            )
        })
        .collect();
    let op: String = t
        .op_rows
        .iter()
        .map(|(label, text)| format!(r#"<div><span class="k">{label}</span><span class="v">{text}</span></div>"#))
        .collect();
    let now: String = t
        .now
        .iter()
        .map(|(label, text)| format!(r#"<div><span class="k">{label}</span><span class="v">{text}</span></div>"#))
        .collect();
    let steps: String = t
        .in_steps
        .iter()
        .zip(install_commands())
        .map(|(text, cmd)| format!(r#"<li>{text}<pre class="cmd">{cmd}</pre></li>"#))
        .collect();
    let notes: String = t
        .in_notes
        .iter()
        .map(|(label, text)| format!(r#"<div><span class="k">{label}</span><span class="v">{text}</span></div>"#))
        .collect();
    format!(
        r#"<section class="sec" id="status">
<p class="eyebrow">{st_eyebrow}</p>
<h2>{st_h}</h2>
<p class="prose">{st_intro}</p>
<div class="spec road">{rows}</div>
<h3>{now_h}</h3>
<div class="spec road">{now}</div>
</section>

<section class="sec" id="target">
<p class="eyebrow">{vi_eyebrow}</p>
<h2>{vi_h}</h2>
<p class="prose">{vi_intro}</p>
<div class="planes">
<div class="plane"><span class="tag">{mesh_tag}</span><h3>{mesh_h}</h3><p>{mesh_b}</p></div>
<div class="plane p2p"><span class="tag">{sg_tag}</span><h3>{sg_h}</h3><p>{sg_b}</p></div>
</div>
{diagram}
<h3>{op_h}</h3>
<p class="prose">{op_intro}</p>
<div class="spec road">{op}</div>
<p class="muted prose">{vi_out}</p>
</section>

<section class="sec" id="server">
<p class="eyebrow">{in_eyebrow}</p>
<h2>{in_h}</h2>
<p class="prose note">{in_notice}</p>
<p class="prose">{in_intro}</p>
<ol class="steps">{steps}</ol>
<div class="spec road">{notes}</div>
<p class="prose"><a href="{GITHUB_URL}/blob/{SERVER_BRANCH}/deploy/singularity/README.md">{in_more}</a></p>
</section>
"#,
        now_h = t.now_h,
        in_eyebrow = t.in_eyebrow,
        in_h = t.in_h,
        in_notice = t.in_notice,
        in_intro = t.in_intro,
        in_more = t.in_more,
        st_eyebrow = t.st_eyebrow,
        st_h = t.st_h,
        st_intro = t.st_intro,
        vi_eyebrow = t.vi_eyebrow,
        vi_h = t.vi_h,
        vi_intro = t.vi_intro,
        mesh_tag = t.mesh_tag,
        mesh_h = t.mesh_h,
        mesh_b = t.mesh_b,
        sg_tag = t.sg_tag,
        sg_h = t.sg_h,
        sg_b = t.sg_b,
        diagram = server_svg(t),
        op_h = t.op_h,
        op_intro = t.op_intro,
        vi_out = t.vi_out,
    )
}

fn road_text(l: Lang) -> RoadText {
    match l {
        Lang::En => RoadText {
            hero_link: "In development: Singularity, a persistent server you host yourself. Status, target picture and installation ↓",
            st_eyebrow: "Development status · <b>25 December 2026</b>",
            st_h: "What exists and what we are building",
            st_intro: "The released app is version 0.4.0: the serverless mesh this page describes above. Since then we have been building Singularity next to it: a community server you host yourself, with channels, roles and history that stay when everyone is offline. None of it is released yet. “In test” means: it runs on our test server and in development builds of the app (0.5.0), as an experimental mode that is off by default. Large parts of the interface have only been checked by automated tests so far, not in daily use.",
            states: ["released", "in test", "built", "in progress", "in design", "planned"],
            rows: [
                ("Mesh mode", "Version 0.4.0. Voice and chat for up to 16 people on Windows, Linux, macOS and Android."),
                ("Talk keys per channel", "In the mesh: hold a key and only the chosen channels hear you. It changes the protocol, so everyone updates together with that release."),
                ("Server foundation", "Docker image, encrypted database, invite links, channel tree. Your identity is a key pair per server: no e-mail, no password account."),
                ("Voice on the server", "The server routes voice itself over UDP, with a WebSocket fallback. Push-to-talk only. Measured in the lab: 100 members in one channel all sending at once, 100&nbsp;% delivered, on two CPU cores."),
                ("Whisper and commander", "Whisper lists for persons or for channels, a commander per channel, a command circle per category. The server cannot listen in on whispers; it sees who whispers to whom."),
                ("Text channels", "History that survives restarts, Markdown, replies, edit and delete, and a chat for every voice channel. The operator of the server can read text."),
                ("Files, link preview, search, GIFs", "Share files in chat, also by drag and drop or paste. Previews for links, fetched by the server and never by your app. Search in the history. The GIF search goes directly to the provider KLIPY, which sees your IP address; you can switch it off per device."),
                ("Roles and moderation", "Roles with a rank, admin and moderator built in. Mute, kick, ban by key and by address, move members, server password, moderation log. Rights per channel and reporting do not exist yet."),
                ("Private channels", "Categories and channels only for certain roles or members. Who has no access learns nothing about them. Who may manage channels sees all of them."),
                ("Comfort in chat", "Mentions with @ and #, emoji picker, formatting bar, coloured code blocks, channel symbols. Unsent text survives a channel change and a lost connection."),
                ("Notifications, reactions, member column", "The next protocol step: a counter and a notice for mentions, emoji reactions, and a member column per channel, sorted by role. Its plan is being written now."),
                ("Forum", "Topics with a title, replies and attachments, in numbered pages. The questions are decided; the design is being reworked to match."),
                ("Community onboarding", "New members first accept the rules and choose interests that assign roles. Admins set it up in the app. Decided; the plan is missing."),
                ("Bots", "Programs that read and answer, always marked as a bot, through an interface of their own with a token. No bot in voice. The design is being reworked."),
                ("Screen sharing", "Share a screen or a single window into a voice channel, from 480p to 4K, with royalty-free codecs only. The operator limits quality and bandwidth. Experiments and measurements first, then the plan."),
                ("Invite links with a chosen name", "A short link of your own choice for your server instead of a random code. Registered; design open."),
                ("Federation", "Servers that allow each other share single text channels, and each keeps a copy. Voice stays on one server. Design open."),
            ],
            vi_eyebrow: "Target picture",
            vi_h: "Two ways to talk, one app",
            vi_intro: "subraum stays one app with two modes. The mesh is for tonight's session: no server, nothing stored. Singularity is for a community that wants a home: a server someone in the group runs, which keeps channels, roles and history.",
            mesh_tag: "Mesh · today",
            mesh_h: "Ad hoc",
            mesh_b: "Up to 16 people, connected directly. No identity, no history. The mesh stays as it is; Singularity does not replace it.",
            sg_tag: "Singularity · in development",
            sg_h: "Permanent",
            sg_b: "Categories with voice, text and forum channels. Up to 100 people per voice channel, and all of them may talk: there is no cap on speakers. One container, one volume. Anyone can run a server, and the app can be a member of several servers at once.",
            dia_alt: "Four members, each connected to the Singularity server by a solid link for voice and a dashed link for control and text. They are not connected to each other.",
            dia_server_sub: "self-hosted",
            dia_legend_data: "voice through the server (Opus, sealed once, UDP)",
            dia_legend_ctrl: "control + text (TLS WebSocket)",
            op_h: "What the operator of a server can see",
            op_intro: "With a server in the middle, less can be promised than in the mesh. So the app shows the mode of every channel, and so it is spelled out here:",
            op_rows: [
                ("Voice, encrypted mode", "The server cannot listen in. Each sender creates its own key, and the server passes sealed packets on."),
                ("Voice, standard mode", "The server issues the key and could listen in, as with TeamSpeak or Mumble."),
                ("Whisper", "Not the content. The server sees who whispers to whom."),
                ("Text and files", "The operator can read them. They are protected in transit and on disk, not from the operator."),
                ("Member list", "It comes from the server. Fingerprints let you check who really holds a key."),
                ("Private channels", "Private towards members, not towards the owner, admins and the operator."),
            ],
            vi_out: "What it will not become: an account system with e-mail and password, a camera video service, or a replacement for the mesh.",
            now_h: "What we are working on right now",
            now: [
                ("Next step", "The plan for mention notifications, reactions and the member column per channel."),
                ("Designs", "Forum, community onboarding, bots and screen sharing are being reworked after the decisions taken; then each gets a plan."),
                ("Hardening", "Findings from a review of architecture and security. Most recent: file transfers now use a bounded amount of memory on the server."),
                ("Before a release", "Check the interface on screen, test voice and whisper with several people on Windows, Linux and macOS, clean up the documentation."),
            ],
            in_eyebrow: "Host it yourself",
            in_h: "Set up a server with Docker",
            in_notice: "Singularity is not released yet. The released app 0.4.0 cannot connect to a server. This guide describes the development state: server and app must speak exactly the same protocol, so both must be built from the same state. Any update may convert the database, and only in one direction: back it up first.",
            in_intro: "You need a Linux host with Docker and Docker Compose, a public address, and port 8443 for both TCP and UDP.",
            in_steps: [
                "Get the source. The server is built from the repository; there is no ready-made image yet.",
                "Create the configuration and set <code>DATA_KEY</code> in the file <code>.env</code>: the key of the database, at least 16 characters. Without it the server does not start. If it is lost, the data is lost.",
                "Build and start the server. The data lives in the volume <code>singularity-data</code>.",
                "Read the fingerprint of the certificate. On its first start the server creates a certificate of its own; the fingerprint goes into the invite link.",
                "Create an invite and pass it on as a link. Joining works only with an invite.",
                "Join with the link in the app (Settings, Expert, switch on server mode), then fetch the owner code and enter it in the server menu. The code works once and never appears in the log.",
            ],
            in_notes: [
                ("Ports", "TCP 8443 for the connection, UDP 8443 for voice. UDP never passes a reverse proxy or a CDN proxy. If UDP is blocked, voice falls back to the normal connection and is slower."),
                ("Reverse proxy", "With <code>docker-compose.proxy.yml</code> Caddy sits in front and obtains a public certificate. The link then needs no fingerprint."),
                ("Backup", "Back up the volume and the <code>DATA_KEY</code> together. Database and files are encrypted on disk."),
                ("Responsibility", "As the operator you can read text and files and, in standard mode, listen to voice. Tell your members."),
            ],
            in_more: "All settings, voice, moderation and backup: the operator guide in the repository (German)",
        },
        Lang::De => RoadText {
            hero_link: "In Entwicklung: Singularity, ein dauerhafter Server zum Selbsthosten. Stand, Zielbild und Installation ↓",
            st_eyebrow: "Entwicklungsstand · <b>25. Dezember 2026</b>",
            st_h: "Was es gibt und woran wir bauen",
            st_intro: "Veröffentlicht ist Version 0.4.0: das serverlose Mesh, das diese Seite oben beschreibt. Seitdem bauen wir daneben Singularity: einen Community-Server zum Selbsthosten, mit Kanälen, Rollen und Verlauf, die bleiben, wenn alle offline sind. Davon ist noch nichts veröffentlicht. „Im Test“ heißt: Es läuft auf unserem Testserver und in Entwicklungs-Builds der App (0.5.0), als experimenteller Modus, der standardmäßig aus ist. Große Teile der Oberfläche sind bisher nur automatisch geprüft, nicht im Alltag.",
            states: ["veröffentlicht", "im Test", "gebaut", "in Arbeit", "im Entwurf", "geplant"],
            rows: [
                ("Mesh-Modus", "Version 0.4.0. Sprache und Chat für bis zu 16 Leute unter Windows, Linux, macOS und Android."),
                ("Sprechtasten je Kanal", "Im Mesh: Taste halten, und nur die gewählten Kanäle hören dich. Das ändert das Protokoll, deshalb aktualisieren mit diesem Release alle gemeinsam."),
                ("Server-Fundament", "Docker-Image, verschlüsselte Datenbank, Einladungslinks, Kanalbaum. Deine Identität ist ein Schlüsselpaar je Server: keine E-Mail, kein Passwort-Konto."),
                ("Funk über den Server", "Der Server leitet Sprache selbst weiter, über UDP mit Rückfall auf WebSocket. Nur Push-to-Talk. Im Labor gemessen: 100 Mitglieder in einem Kanal senden alle gleichzeitig, 100&nbsp;% zugestellt, auf zwei CPU-Kernen."),
                ("Flüstern und Commander", "Flüsterlisten für Personen oder für Kanäle, ein Commander je Kanal, ein Führungskreis je Kategorie. Flüstern kann der Server nicht mithören; er sieht, wer wem flüstert."),
                ("Textkanäle", "Verlauf, der Neustarts übersteht, Markdown, Antworten, Bearbeiten und Löschen, dazu ein Chat an jedem Funkkanal. Text kann der Betreiber des Servers lesen."),
                ("Dateien, Linkvorschau, Suche, GIFs", "Dateien im Chat teilen, auch per Ziehen und Einfügen. Vorschau für Links, die der Server abruft und nie deine App. Suche im Verlauf. Die GIF-Suche geht direkt an den Anbieter KLIPY, der dabei deine IP-Adresse sieht; sie lässt sich je Gerät abschalten."),
                ("Rollen und Moderation", "Rollen mit Rang, Admin und Moderator ab Werk. Stummschalten, Kick, Bann nach Schlüssel und nach Adresse, Mitglieder verschieben, Serverpasswort, Moderationsprotokoll. Rechte je Kanal und Melden gibt es noch nicht."),
                ("Private Kanäle", "Kategorien und Kanäle nur für bestimmte Rollen oder Mitglieder. Wer keinen Zugang hat, erfährt nichts von ihnen. Wer Kanäle verwalten darf, sieht alle."),
                ("Komfort im Chat", "Erwähnungen mit @ und #, Emoji-Auswahl, Formatierungsleiste, farbige Codeblöcke, Kanalsymbole. Angefangener Text bleibt bei Kanalwechsel und Verbindungsabriss erhalten."),
                ("Benachrichtigungen, Reaktionen, Mitgliederspalte", "Der nächste Protokollschritt: Zähler und Hinweis bei Erwähnungen, Reaktionen mit Emoji und eine Mitgliederspalte je Kanal, sortiert nach Rollen. Der Plan dafür entsteht gerade."),
                ("Forum", "Themen mit Titel, Antworten und Anhängen, in nummerierten Seiten. Die Fragen sind entschieden, der Entwurf wird darauf umgestellt."),
                ("Community-Einstieg", "Neue Mitglieder stimmen erst den Regeln zu und wählen Interessen, die Rollen vergeben. Admins stellen das in der App ein. Entschieden, der Plan fehlt."),
                ("Bots", "Programme, die mitlesen und antworten, immer als Bot erkennbar, über eine eigene Schnittstelle mit Token. Kein Bot im Funk. Der Entwurf wird umgearbeitet."),
                ("Bildschirmfreigabe", "Einen Bildschirm oder ein einzelnes Fenster in einen Funkkanal freigeben, von 480p bis 4K, nur mit lizenzfreien Codecs. Der Betreiber begrenzt Stufe und Bandbreite. Erst Versuche und Messung, dann der Plan."),
                ("Einladungslinks mit eigenem Namen", "Ein kurzer, selbst gewählter Link für den eigenen Server statt eines zufälligen Codes. Aufgenommen, Entwurf offen."),
                ("Föderation", "Server, die sich gegenseitig erlauben, teilen einzelne Textkanäle, und jeder hält eine Kopie. Funk bleibt auf einem Server. Entwurf offen."),
            ],
            vi_eyebrow: "Zielbild",
            vi_h: "Zwei Wege zu reden, eine App",
            vi_intro: "subraum bleibt eine App mit zwei Modi. Das Mesh ist für die Session heute Abend: kein Server, nichts wird gespeichert. Singularity ist für eine Community, die ein Zuhause will: ein Server, den jemand aus der Gruppe betreibt und der Kanäle, Rollen und Verlauf behält.",
            mesh_tag: "Mesh · heute",
            mesh_h: "Spontan",
            mesh_b: "Bis zu 16 Leute, direkt verbunden. Keine Identität, kein Verlauf. Das Mesh bleibt, wie es ist; Singularity ersetzt es nicht.",
            sg_tag: "Singularity · in Entwicklung",
            sg_h: "Dauerhaft",
            sg_b: "Kategorien mit Funk-, Text- und Forum-Kanälen. Bis zu 100 Leute je Funkkanal, und alle dürfen sprechen: Es gibt keine Obergrenze für Sprecher. Ein Container, ein Volume. Jeder kann einen Server betreiben, und die App kann in mehreren Servern zugleich Mitglied sein.",
            dia_alt: "Vier Mitglieder, jedes mit dem Singularity-Server verbunden: durchgezogen für Funk, gestrichelt für Steuerung und Text. Untereinander sind sie nicht verbunden.",
            dia_server_sub: "selbst gehostet",
            dia_legend_data: "Funk über den Server (Opus, einmal versiegelt, UDP)",
            dia_legend_ctrl: "Steuerung + Text (TLS-WebSocket)",
            op_h: "Was der Betreiber eines Servers sehen kann",
            op_intro: "Mit einem Server in der Mitte lässt sich weniger versprechen als im Mesh. Deshalb zeigt die App den Modus jedes Kanals an, und deshalb steht es hier genau:",
            op_rows: [
                ("Funk, verschlüsselter Modus", "Der Server kann nicht mithören. Jeder Sender erzeugt seinen Schlüssel selbst, und der Server reicht versiegelte Pakete durch."),
                ("Funk, Standard-Modus", "Der Server gibt den Schlüssel aus und könnte mithören, wie bei TeamSpeak oder Mumble."),
                ("Flüstern", "Den Inhalt nicht. Der Server sieht, wer wem flüstert."),
                ("Text und Dateien", "Kann der Betreiber lesen. Geschützt sind sie unterwegs und auf der Platte, nicht vor dem Betreiber."),
                ("Mitgliederliste", "Sie kommt vom Server. Über Fingerabdrücke prüfst du, wer wirklich hinter einem Schlüssel steht."),
                ("Private Kanäle", "Privat gegenüber Mitgliedern, nicht gegenüber Besitzer, Admins und Betreiber."),
            ],
            vi_out: "Was daraus nicht wird: ein Kontosystem mit E-Mail und Passwort, ein Dienst für Kamera-Video oder ein Ersatz für das Mesh.",
            now_h: "Woran wir gerade arbeiten",
            now: [
                ("Nächster Schritt", "Der Plan für Benachrichtigungen bei Erwähnungen, Reaktionen und die Mitgliederspalte je Kanal."),
                ("Entwürfe", "Forum, Community-Einstieg, Bots und Bildschirmfreigabe werden nach den getroffenen Entscheidungen umgearbeitet; danach bekommt jedes einen Plan."),
                ("Härtung", "Befunde aus einer Durchsicht von Architektur und Sicherheit. Zuletzt: Dateiübertragungen belegen auf dem Server nur noch begrenzt Arbeitsspeicher."),
                ("Vor einem Release", "Die Oberfläche am Bildschirm prüfen, Funk und Flüstern mit mehreren Leuten unter Windows, Linux und macOS testen, die Dokumentation bereinigen."),
            ],
            in_eyebrow: "Selbst hosten",
            in_h: "Einen Server mit Docker aufsetzen",
            in_notice: "Singularity ist noch nicht veröffentlicht. Die veröffentlichte App 0.4.0 kann sich nicht mit einem Server verbinden. Diese Anleitung beschreibt den Entwicklungsstand: Server und App müssen genau dasselbe Protokoll sprechen, also aus demselben Stand gebaut sein. Jedes Update kann die Datenbank umstellen, und zwar nur in eine Richtung: vorher sichern.",
            in_intro: "Du brauchst einen Linux-Host mit Docker und Docker Compose, eine öffentliche Adresse und den Port 8443, für TCP und für UDP.",
            in_steps: [
                "Quelltext holen. Der Server wird aus dem Repository gebaut; ein fertiges Image gibt es noch nicht.",
                "Konfiguration anlegen und in der Datei <code>.env</code> den Wert <code>DATA_KEY</code> setzen: den Schlüssel der Datenbank, mindestens 16 Zeichen. Ohne ihn startet der Server nicht. Geht er verloren, sind die Daten verloren.",
                "Server bauen und starten. Die Daten liegen im Volume <code>singularity-data</code>.",
                "Fingerabdruck des Zertifikats ablesen. Der Server erzeugt beim ersten Start ein eigenes Zertifikat; der Fingerabdruck gehört in den Einladungslink.",
                "Eine Einladung erzeugen und als Link weitergeben. Beitreten geht nur mit Einladung.",
                "In der App mit dem Link beitreten (Einstellungen, Experte, Server-Modus einschalten), dann den Besitzer-Code holen und im Server-Menü eingeben. Der Code gilt einmal und steht nie im Log.",
            ],
            in_notes: [
                ("Ports", "TCP 8443 für die Verbindung, UDP 8443 für Funk. UDP geht nie durch einen Reverse-Proxy und nie durch einen CDN-Proxy. Ist UDP gesperrt, läuft Funk langsamer über die normale Verbindung."),
                ("Reverse-Proxy", "Mit <code>docker-compose.proxy.yml</code> steht Caddy davor und holt ein öffentliches Zertifikat. Der Link braucht dann keinen Fingerabdruck."),
                ("Sicherung", "Das Volume und den <code>DATA_KEY</code> zusammen sichern. Datenbank und Dateien sind auf dem Datenträger verschlüsselt."),
                ("Verantwortung", "Als Betreiber kannst du Text und Dateien lesen und im Standard-Modus den Funk mithören. Sag das deinen Mitgliedern."),
            ],
            in_more: "Alle Einstellungen, Funk, Moderation und Sicherung: die Betreiber-Anleitung im Repository",
        },
        Lang::It => RoadText {
            hero_link: "In sviluppo: Singularity, un server permanente da ospitare in proprio. Stato, obiettivo e installazione ↓",
            st_eyebrow: "Stato dello sviluppo · <b>25 dicembre 2026</b>",
            st_h: "Cosa esiste e cosa stiamo costruendo",
            st_intro: "La versione pubblicata è la 0.4.0: la mesh senza server descritta qui sopra. Da allora costruiamo accanto Singularity: un server per community da ospitare in proprio, con canali, ruoli e cronologia che restano quando tutti sono offline. Niente di tutto questo è ancora pubblicato. «In test» significa: gira sul nostro server di test e nelle build di sviluppo dell'app (0.5.0), come modalità sperimentale disattivata per impostazione predefinita. Gran parte dell'interfaccia è stata finora verificata solo con test automatici, non nell'uso quotidiano.",
            states: ["pubblicato", "in test", "costruito", "in corso", "in progetto", "previsto"],
            rows: [
                ("Modalità mesh", "Versione 0.4.0. Voce e chat fino a 16 persone su Windows, Linux, macOS e Android."),
                ("Tasti di trasmissione per canale", "Nella mesh: tieni premuto un tasto e ti sentono solo i canali scelti. Cambia il protocollo, quindi con quella versione aggiornano tutti insieme."),
                ("Fondamenta del server", "Immagine Docker, database cifrato, link di invito, albero dei canali. La tua identità è una coppia di chiavi per server: niente e-mail, niente account con password."),
                ("Voce tramite il server", "Il server instrada la voce da sé via UDP, con ripiego su WebSocket. Solo push-to-talk. Misurato in laboratorio: 100 membri in un canale trasmettono tutti insieme, 100&nbsp;% consegnato, su due core."),
                ("Sussurro e commander", "Liste di sussurro per persone o per canali, un commander per canale, un circolo di comando per categoria. Il server non può ascoltare i sussurri; vede chi sussurra a chi."),
                ("Canali di testo", "Cronologia che sopravvive ai riavvii, Markdown, risposte, modifica ed eliminazione, più una chat per ogni canale vocale. Il gestore del server può leggere il testo."),
                ("File, anteprima dei link, ricerca, GIF", "Condividere file in chat, anche trascinandoli o incollandoli. Anteprime dei link, recuperate dal server e mai dalla tua app. Ricerca nella cronologia. La ricerca di GIF va direttamente al fornitore KLIPY, che vede il tuo indirizzo IP; si può disattivare per dispositivo."),
                ("Ruoli e moderazione", "Ruoli con un rango, admin e moderatore già presenti. Silenziare, espellere, bandire per chiave e per indirizzo, spostare i membri, password del server, registro di moderazione. Diritti per canale e segnalazioni non esistono ancora."),
                ("Canali privati", "Categorie e canali solo per certi ruoli o membri. Chi non ha accesso non ne sa nulla. Chi può gestire i canali li vede tutti."),
                ("Comodità in chat", "Menzioni con @ e #, selettore di emoji, barra di formattazione, blocchi di codice colorati, simboli dei canali. Il testo non inviato resta al cambio di canale e alla perdita della connessione."),
                ("Notifiche, reazioni, colonna dei membri", "Il prossimo passo del protocollo: contatore e avviso per le menzioni, reazioni con emoji e una colonna dei membri per canale, ordinata per ruolo. Il piano è in scrittura."),
                ("Forum", "Argomenti con titolo, risposte e allegati, in pagine numerate. Le questioni sono decise; il progetto viene adeguato."),
                ("Ingresso nella community", "I nuovi membri accettano prima le regole e scelgono interessi che assegnano ruoli. Gli admin lo impostano nell'app. Deciso; manca il piano."),
                ("Bot", "Programmi che leggono e rispondono, sempre riconoscibili come bot, tramite un'interfaccia propria con token. Nessun bot nella voce. Il progetto viene rielaborato."),
                ("Condivisione dello schermo", "Condividere uno schermo o una singola finestra in un canale vocale, da 480p a 4K, solo con codec senza royalty. Il gestore limita qualità e banda. Prima prove e misure, poi il piano."),
                ("Link di invito con un nome scelto", "Un link breve scelto da te per il tuo server al posto di un codice casuale. Registrato; progetto aperto."),
                ("Federazione", "Server che si autorizzano a vicenda condividono singoli canali di testo, e ognuno ne tiene una copia. La voce resta su un solo server. Progetto aperto."),
            ],
            vi_eyebrow: "Obiettivo",
            vi_h: "Due modi di parlare, una sola app",
            vi_intro: "subraum resta una sola app con due modalità. La mesh è per la sessione di stasera: nessun server, niente viene salvato. Singularity è per una community che vuole una casa: un server gestito da qualcuno del gruppo, che conserva canali, ruoli e cronologia.",
            mesh_tag: "Mesh · oggi",
            mesh_h: "Al volo",
            mesh_b: "Fino a 16 persone, collegate direttamente. Nessuna identità, nessuna cronologia. La mesh resta com'è; Singularity non la sostituisce.",
            sg_tag: "Singularity · in sviluppo",
            sg_h: "Permanente",
            sg_b: "Categorie con canali vocali, di testo e forum. Fino a 100 persone per canale vocale, e tutte possono parlare: non c'è un limite a chi parla. Un container, un volume. Chiunque può gestire un server, e l'app può essere membro di più server insieme.",
            dia_alt: "Quattro membri, ciascuno collegato al server Singularity con una linea continua per la voce e una tratteggiata per controllo e testo. Tra loro non sono collegati.",
            dia_server_sub: "in proprio",
            dia_legend_data: "voce tramite il server (Opus, sigillata una volta, UDP)",
            dia_legend_ctrl: "controllo + testo (WebSocket TLS)",
            op_h: "Cosa può vedere il gestore di un server",
            op_intro: "Con un server nel mezzo si può promettere meno che nella mesh. Per questo l'app mostra la modalità di ogni canale, e per questo qui è scritto con precisione:",
            op_rows: [
                ("Voce, modalità cifrata", "Il server non può ascoltare. Ogni mittente crea la propria chiave e il server inoltra pacchetti sigillati."),
                ("Voce, modalità standard", "Il server rilascia la chiave e potrebbe ascoltare, come con TeamSpeak o Mumble."),
                ("Sussurro", "Non il contenuto. Il server vede chi sussurra a chi."),
                ("Testo e file", "Il gestore può leggerli. Sono protetti in transito e su disco, non dal gestore."),
                ("Elenco dei membri", "Arriva dal server. Con le impronte verifichi chi possiede davvero una chiave."),
                ("Canali privati", "Privati verso i membri, non verso il proprietario, gli admin e il gestore."),
            ],
            vi_out: "Cosa non diventerà: un sistema di account con e-mail e password, un servizio di video da webcam o un sostituto della mesh.",
            now_h: "A cosa lavoriamo in questo momento",
            now: [
                ("Prossimo passo", "Il piano per le notifiche delle menzioni, le reazioni e la colonna dei membri per canale."),
                ("Progetti", "Forum, ingresso nella community, bot e condivisione dello schermo vengono rielaborati secondo le decisioni prese; poi ognuno riceve un piano."),
                ("Consolidamento", "Rilievi di una revisione di architettura e sicurezza. Il più recente: i trasferimenti di file occupano sul server una quantità limitata di memoria."),
                ("Prima di una versione", "Verificare l'interfaccia a schermo, provare voce e sussurro con più persone su Windows, Linux e macOS, riordinare la documentazione."),
            ],
            in_eyebrow: "Ospitalo tu",
            in_h: "Installare un server con Docker",
            in_notice: "Singularity non è ancora pubblicato. L'app pubblicata 0.4.0 non può collegarsi a un server. Questa guida descrive lo stato di sviluppo: server e app devono parlare esattamente lo stesso protocollo, quindi vanno costruiti dallo stesso stato. Ogni aggiornamento può convertire il database, e in una sola direzione: prima fai una copia.",
            in_intro: "Ti serve un host Linux con Docker e Docker Compose, un indirizzo pubblico e la porta 8443, per TCP e per UDP.",
            in_steps: [
                "Scarica il codice sorgente. Il server si costruisce dal repository; non esiste ancora un'immagine pronta.",
                "Crea la configurazione e imposta <code>DATA_KEY</code> nel file <code>.env</code>: la chiave del database, almeno 16 caratteri. Senza di essa il server non parte. Se va persa, i dati sono persi.",
                "Costruisci e avvia il server. I dati stanno nel volume <code>singularity-data</code>.",
                "Leggi l'impronta del certificato. Al primo avvio il server crea un proprio certificato; l'impronta va nel link di invito.",
                "Crea un invito e passalo come link. Si entra solo con un invito.",
                "Entra con il link nell'app (Impostazioni, Esperto, attiva la modalità server), poi richiedi il codice del proprietario e inseriscilo nel menu del server. Il codice vale una volta e non compare mai nel log.",
            ],
            in_notes: [
                ("Porte", "TCP 8443 per la connessione, UDP 8443 per la voce. L'UDP non passa mai da un reverse proxy né da un proxy CDN. Se l'UDP è bloccato, la voce ripiega sulla connessione normale ed è più lenta."),
                ("Reverse proxy", "Con <code>docker-compose.proxy.yml</code> Caddy sta davanti e ottiene un certificato pubblico. Il link allora non ha bisogno dell'impronta."),
                ("Copia di sicurezza", "Salva insieme il volume e il <code>DATA_KEY</code>. Database e file sono cifrati su disco."),
                ("Responsabilità", "Come gestore puoi leggere testo e file e, in modalità standard, ascoltare la voce. Dillo ai tuoi membri."),
            ],
            in_more: "Tutte le impostazioni, voce, moderazione e copie: la guida per i gestori nel repository (in tedesco)",
        },
        Lang::Es => RoadText {
            hero_link: "En desarrollo: Singularity, un servidor permanente que alojas tú mismo. Estado, objetivo e instalación ↓",
            st_eyebrow: "Estado del desarrollo · <b>25 de diciembre de 2026</b>",
            st_h: "Qué existe y qué estamos construyendo",
            st_intro: "La versión publicada es la 0.4.0: la malla sin servidor que esta página describe arriba. Desde entonces construimos junto a ella Singularity: un servidor de comunidad que alojas tú mismo, con canales, roles e historial que permanecen cuando todos están desconectados. Nada de eso está publicado todavía. «En pruebas» significa: funciona en nuestro servidor de pruebas y en compilaciones de desarrollo de la app (0.5.0), como modo experimental desactivado por defecto. Gran parte de la interfaz solo se ha comprobado hasta ahora con pruebas automáticas, no en el uso diario.",
            states: ["publicado", "en pruebas", "construido", "en curso", "en diseño", "previsto"],
            rows: [
                ("Modo malla", "Versión 0.4.0. Voz y chat para hasta 16 personas en Windows, Linux, macOS y Android."),
                ("Teclas de habla por canal", "En la malla: mantén una tecla y solo te oyen los canales elegidos. Cambia el protocolo, así que con esa versión todos actualizan a la vez."),
                ("Base del servidor", "Imagen Docker, base de datos cifrada, enlaces de invitación, árbol de canales. Tu identidad es un par de claves por servidor: sin correo, sin cuenta con contraseña."),
                ("Voz a través del servidor", "El servidor encamina la voz él mismo por UDP, con WebSocket como respaldo. Solo pulsar para hablar. Medido en laboratorio: 100 miembros en un canal emitiendo todos a la vez, 100&nbsp;% entregado, con dos núcleos."),
                ("Susurro y commander", "Listas de susurro para personas o para canales, un commander por canal, un círculo de mando por categoría. El servidor no puede escuchar los susurros; ve quién susurra a quién."),
                ("Canales de texto", "Historial que sobrevive a los reinicios, Markdown, respuestas, editar y borrar, y un chat en cada canal de voz. El operador del servidor puede leer el texto."),
                ("Archivos, vista previa de enlaces, búsqueda, GIF", "Compartir archivos en el chat, también arrastrando o pegando. Vistas previas de enlaces, que obtiene el servidor y nunca tu app. Búsqueda en el historial. La búsqueda de GIF va directamente al proveedor KLIPY, que ve tu dirección IP; se puede desactivar por dispositivo."),
                ("Roles y moderación", "Roles con rango, admin y moderador de serie. Silenciar, expulsar, vetar por clave y por dirección, mover miembros, contraseña del servidor, registro de moderación. Los permisos por canal y las denuncias aún no existen."),
                ("Canales privados", "Categorías y canales solo para ciertos roles o miembros. Quien no tiene acceso no sabe nada de ellos. Quien puede gestionar canales los ve todos."),
                ("Comodidad en el chat", "Menciones con @ y #, selector de emoji, barra de formato, bloques de código en color, símbolos de canal. El texto sin enviar se conserva al cambiar de canal y al perder la conexión."),
                ("Avisos, reacciones, columna de miembros", "El siguiente paso del protocolo: contador y aviso de menciones, reacciones con emoji y una columna de miembros por canal, ordenada por rol. Su plan se está escribiendo."),
                ("Foro", "Temas con título, respuestas y adjuntos, en páginas numeradas. Las cuestiones están decididas; el diseño se está adaptando."),
                ("Entrada a la comunidad", "Los miembros nuevos aceptan primero las normas y eligen intereses que asignan roles. Los admins lo configuran en la app. Decidido; falta el plan."),
                ("Bots", "Programas que leen y responden, siempre marcados como bot, mediante una interfaz propia con token. Ningún bot en la voz. El diseño se está rehaciendo."),
                ("Compartir pantalla", "Compartir una pantalla o una sola ventana en un canal de voz, de 480p a 4K, solo con códecs libres de regalías. El operador limita la calidad y el ancho de banda. Primero pruebas y mediciones, después el plan."),
                ("Enlaces de invitación con nombre propio", "Un enlace corto elegido por ti para tu servidor en lugar de un código aleatorio. Registrado; diseño abierto."),
                ("Federación", "Servidores que se autorizan entre sí comparten canales de texto concretos, y cada uno guarda una copia. La voz se queda en un servidor. Diseño abierto."),
            ],
            vi_eyebrow: "Objetivo",
            vi_h: "Dos formas de hablar, una app",
            vi_intro: "subraum sigue siendo una sola app con dos modos. La malla es para la sesión de esta noche: sin servidor, no se guarda nada. Singularity es para una comunidad que quiere un hogar: un servidor que lleva alguien del grupo y que conserva canales, roles e historial.",
            mesh_tag: "Malla · hoy",
            mesh_h: "Sobre la marcha",
            mesh_b: "Hasta 16 personas, conectadas directamente. Sin identidad, sin historial. La malla se queda como está; Singularity no la sustituye.",
            sg_tag: "Singularity · en desarrollo",
            sg_h: "Permanente",
            sg_b: "Categorías con canales de voz, de texto y de foro. Hasta 100 personas por canal de voz, y todas pueden hablar: no hay límite de hablantes. Un contenedor, un volumen. Cualquiera puede llevar un servidor, y la app puede ser miembro de varios a la vez.",
            dia_alt: "Cuatro miembros, cada uno conectado al servidor Singularity con una línea continua para la voz y una discontinua para control y texto. Entre ellos no están conectados.",
            dia_server_sub: "autoalojado",
            dia_legend_data: "voz a través del servidor (Opus, sellada una vez, UDP)",
            dia_legend_ctrl: "control + texto (WebSocket TLS)",
            op_h: "Qué puede ver el operador de un servidor",
            op_intro: "Con un servidor en medio se puede prometer menos que en la malla. Por eso la app muestra el modo de cada canal, y por eso aquí está escrito con exactitud:",
            op_rows: [
                ("Voz, modo cifrado", "El servidor no puede escuchar. Cada emisor crea su propia clave y el servidor reenvía paquetes sellados."),
                ("Voz, modo estándar", "El servidor entrega la clave y podría escuchar, como en TeamSpeak o Mumble."),
                ("Susurro", "El contenido no. El servidor ve quién susurra a quién."),
                ("Texto y archivos", "El operador puede leerlos. Están protegidos en tránsito y en disco, no frente al operador."),
                ("Lista de miembros", "Viene del servidor. Con las huellas compruebas quién tiene de verdad una clave."),
                ("Canales privados", "Privados frente a los miembros, no frente al propietario, los admins y el operador."),
            ],
            vi_out: "En qué no se convertirá: un sistema de cuentas con correo y contraseña, un servicio de vídeo de cámara ni un sustituto de la malla.",
            now_h: "En qué trabajamos ahora mismo",
            now: [
                ("Siguiente paso", "El plan para los avisos de menciones, las reacciones y la columna de miembros por canal."),
                ("Diseños", "Foro, entrada a la comunidad, bots y compartir pantalla se rehacen según las decisiones tomadas; después cada uno recibe un plan."),
                ("Refuerzo", "Hallazgos de una revisión de arquitectura y seguridad. El más reciente: las transferencias de archivos ocupan en el servidor una cantidad limitada de memoria."),
                ("Antes de una versión", "Comprobar la interfaz en pantalla, probar la voz y el susurro con varias personas en Windows, Linux y macOS, ordenar la documentación."),
            ],
            in_eyebrow: "Alójalo tú mismo",
            in_h: "Instalar un servidor con Docker",
            in_notice: "Singularity aún no está publicado. La app publicada 0.4.0 no puede conectarse a un servidor. Esta guía describe el estado de desarrollo: servidor y app deben hablar exactamente el mismo protocolo, así que ambos se compilan desde el mismo estado. Cualquier actualización puede convertir la base de datos, y solo en un sentido: haz antes una copia.",
            in_intro: "Necesitas un host Linux con Docker y Docker Compose, una dirección pública y el puerto 8443, para TCP y para UDP.",
            in_steps: [
                "Obtén el código fuente. El servidor se compila desde el repositorio; todavía no hay una imagen lista.",
                "Crea la configuración y define <code>DATA_KEY</code> en el archivo <code>.env</code>: la clave de la base de datos, al menos 16 caracteres. Sin ella el servidor no arranca. Si se pierde, los datos se pierden.",
                "Compila e inicia el servidor. Los datos están en el volumen <code>singularity-data</code>.",
                "Lee la huella del certificado. En su primer arranque el servidor crea un certificado propio; la huella va en el enlace de invitación.",
                "Crea una invitación y pásala como enlace. Solo se entra con invitación.",
                "Entra con el enlace en la app (Ajustes, Experto, activa el modo servidor), luego obtén el código de propietario e introdúcelo en el menú del servidor. El código vale una vez y nunca aparece en el registro.",
            ],
            in_notes: [
                ("Puertos", "TCP 8443 para la conexión, UDP 8443 para la voz. El UDP nunca pasa por un proxy inverso ni por un proxy CDN. Si el UDP está bloqueado, la voz recurre a la conexión normal y es más lenta."),
                ("Proxy inverso", "Con <code>docker-compose.proxy.yml</code> Caddy va delante y obtiene un certificado público. El enlace ya no necesita la huella."),
                ("Copia de seguridad", "Guarda juntos el volumen y el <code>DATA_KEY</code>. La base de datos y los archivos están cifrados en disco."),
                ("Responsabilidad", "Como operador puedes leer el texto y los archivos y, en modo estándar, escuchar la voz. Díselo a tus miembros."),
            ],
            in_more: "Todos los ajustes, voz, moderación y copias: la guía del operador en el repositorio (en alemán)",
        },
        Lang::Fr => RoadText {
            hero_link: "En développement : Singularity, un serveur permanent à héberger soi-même. État, objectif et installation ↓",
            st_eyebrow: "État du développement · <b>25 décembre 2026</b>",
            st_h: "Ce qui existe et ce que nous construisons",
            st_intro: "La version publiée est la 0.4.0 : le maillage sans serveur que cette page décrit plus haut. Depuis, nous construisons à côté Singularity : un serveur de communauté à héberger soi-même, avec des canaux, des rôles et un historique qui restent quand tout le monde est hors ligne. Rien de cela n'est encore publié. « En test » signifie : cela tourne sur notre serveur de test et dans des builds de développement de l'app (0.5.0), comme mode expérimental désactivé par défaut. Une grande partie de l'interface n'a été vérifiée jusqu'ici que par des tests automatiques, pas dans l'usage quotidien.",
            states: ["publié", "en test", "construit", "en cours", "en conception", "prévu"],
            rows: [
                ("Mode maillage", "Version 0.4.0. Voix et chat pour 16 personnes au plus, sous Windows, Linux, macOS et Android."),
                ("Touches de parole par canal", "Dans le maillage : maintiens une touche et seuls les canaux choisis t'entendent. Cela change le protocole, donc tout le monde met à jour avec cette version."),
                ("Socle du serveur", "Image Docker, base de données chiffrée, liens d'invitation, arbre des canaux. Ton identité est une paire de clés par serveur : pas d'e-mail, pas de compte à mot de passe."),
                ("Voix par le serveur", "Le serveur achemine lui-même la voix en UDP, avec repli sur WebSocket. Push-to-talk uniquement. Mesuré en laboratoire : 100 membres dans un canal émettent tous en même temps, 100&nbsp;% livré, sur deux cœurs."),
                ("Chuchotement et commander", "Listes de chuchotement pour des personnes ou pour des canaux, un commander par canal, un cercle de commandement par catégorie. Le serveur ne peut pas écouter les chuchotements ; il voit qui chuchote à qui."),
                ("Canaux de texte", "Un historique qui survit aux redémarrages, Markdown, réponses, modification et suppression, et un chat pour chaque canal vocal. L'exploitant du serveur peut lire le texte."),
                ("Fichiers, aperçu des liens, recherche, GIF", "Partager des fichiers dans le chat, aussi par glisser-déposer ou collage. Des aperçus de liens, récupérés par le serveur et jamais par ton app. Recherche dans l'historique. La recherche de GIF s'adresse directement au fournisseur KLIPY, qui voit ton adresse IP ; elle se désactive par appareil."),
                ("Rôles et modération", "Des rôles avec un rang, admin et modérateur fournis. Rendre muet, expulser, bannir par clé et par adresse, déplacer des membres, mot de passe du serveur, journal de modération. Les droits par canal et les signalements n'existent pas encore."),
                ("Canaux privés", "Des catégories et des canaux réservés à certains rôles ou membres. Qui n'y a pas accès n'en apprend rien. Qui peut gérer les canaux les voit tous."),
                ("Confort dans le chat", "Mentions avec @ et #, sélecteur d'emoji, barre de mise en forme, blocs de code en couleur, symboles de canal. Le texte non envoyé est conservé lors d'un changement de canal et d'une perte de connexion."),
                ("Notifications, réactions, colonne des membres", "La prochaine étape du protocole : compteur et avis pour les mentions, réactions par emoji et une colonne des membres par canal, triée par rôle. Son plan est en cours d'écriture."),
                ("Forum", "Des sujets avec un titre, des réponses et des pièces jointes, en pages numérotées. Les questions sont tranchées ; la conception est adaptée."),
                ("Accueil dans la communauté", "Les nouveaux membres acceptent d'abord les règles et choisissent des centres d'intérêt qui attribuent des rôles. Les admins le règlent dans l'app. Décidé ; le plan manque."),
                ("Bots", "Des programmes qui lisent et répondent, toujours signalés comme bot, par une interface propre avec jeton. Aucun bot dans la voix. La conception est reprise."),
                ("Partage d'écran", "Partager un écran ou une seule fenêtre dans un canal vocal, de 480p à 4K, uniquement avec des codecs libres de droits. L'exploitant limite la qualité et le débit. D'abord des essais et des mesures, puis le plan."),
                ("Liens d'invitation au nom choisi", "Un lien court que tu choisis pour ton serveur à la place d'un code aléatoire. Enregistré ; conception ouverte."),
                ("Fédération", "Des serveurs qui s'autorisent mutuellement partagent certains canaux de texte, et chacun en garde une copie. La voix reste sur un seul serveur. Conception ouverte."),
            ],
            vi_eyebrow: "Cible",
            vi_h: "Deux façons de parler, une seule app",
            vi_intro: "subraum reste une seule app avec deux modes. Le maillage est pour la session de ce soir : pas de serveur, rien n'est conservé. Singularity est pour une communauté qui veut un chez-soi : un serveur tenu par quelqu'un du groupe, qui garde canaux, rôles et historique.",
            mesh_tag: "Maillage · aujourd'hui",
            mesh_h: "À la volée",
            mesh_b: "Jusqu'à 16 personnes, reliées directement. Pas d'identité, pas d'historique. Le maillage reste tel qu'il est ; Singularity ne le remplace pas.",
            sg_tag: "Singularity · en développement",
            sg_h: "Permanent",
            sg_b: "Des catégories avec des canaux vocaux, de texte et de forum. Jusqu'à 100 personnes par canal vocal, et toutes peuvent parler : il n'y a pas de limite au nombre d'orateurs. Un conteneur, un volume. Chacun peut tenir un serveur, et l'app peut être membre de plusieurs serveurs à la fois.",
            dia_alt: "Quatre membres, chacun relié au serveur Singularity par une liaison pleine pour la voix et une liaison en pointillés pour le contrôle et le texte. Ils ne sont pas reliés entre eux.",
            dia_server_sub: "auto-hébergé",
            dia_legend_data: "voix par le serveur (Opus, scellée une fois, UDP)",
            dia_legend_ctrl: "contrôle + texte (WebSocket TLS)",
            op_h: "Ce que l'exploitant d'un serveur peut voir",
            op_intro: "Avec un serveur au milieu, on peut promettre moins que dans le maillage. C'est pourquoi l'app affiche le mode de chaque canal, et pourquoi c'est écrit ici précisément :",
            op_rows: [
                ("Voix, mode chiffré", "Le serveur ne peut pas écouter. Chaque émetteur crée sa propre clé et le serveur transmet des paquets scellés."),
                ("Voix, mode standard", "Le serveur délivre la clé et pourrait écouter, comme avec TeamSpeak ou Mumble."),
                ("Chuchotement", "Pas le contenu. Le serveur voit qui chuchote à qui."),
                ("Texte et fichiers", "L'exploitant peut les lire. Ils sont protégés en transit et sur le disque, pas contre l'exploitant."),
                ("Liste des membres", "Elle vient du serveur. Les empreintes permettent de vérifier qui détient vraiment une clé."),
                ("Canaux privés", "Privés vis-à-vis des membres, pas vis-à-vis du propriétaire, des admins et de l'exploitant."),
            ],
            vi_out: "Ce que cela ne deviendra pas : un système de comptes avec e-mail et mot de passe, un service de vidéo par caméra ou un remplaçant du maillage.",
            now_h: "Ce sur quoi nous travaillons en ce moment",
            now: [
                ("Prochaine étape", "Le plan pour les notifications de mentions, les réactions et la colonne des membres par canal."),
                ("Conceptions", "Forum, accueil dans la communauté, bots et partage d'écran sont repris d'après les décisions prises ; chacun reçoit ensuite un plan."),
                ("Durcissement", "Les constats d'une revue d'architecture et de sécurité. Le plus récent : les transferts de fichiers occupent sur le serveur une quantité de mémoire limitée."),
                ("Avant une version", "Vérifier l'interface à l'écran, tester la voix et le chuchotement à plusieurs sous Windows, Linux et macOS, mettre de l'ordre dans la documentation."),
            ],
            in_eyebrow: "Héberge-le toi-même",
            in_h: "Installer un serveur avec Docker",
            in_notice: "Singularity n'est pas encore publié. L'app publiée 0.4.0 ne peut pas se connecter à un serveur. Ce guide décrit l'état de développement : le serveur et l'app doivent parler exactement le même protocole, donc être construits à partir du même état. Toute mise à jour peut convertir la base de données, et dans un seul sens : fais d'abord une sauvegarde.",
            in_intro: "Il te faut un hôte Linux avec Docker et Docker Compose, une adresse publique et le port 8443, en TCP et en UDP.",
            in_steps: [
                "Récupère le code source. Le serveur se construit à partir du dépôt ; il n'existe pas encore d'image toute prête.",
                "Crée la configuration et définis <code>DATA_KEY</code> dans le fichier <code>.env</code> : la clé de la base de données, 16 caractères au moins. Sans elle le serveur ne démarre pas. Si elle est perdue, les données sont perdues.",
                "Construis et démarre le serveur. Les données sont dans le volume <code>singularity-data</code>.",
                "Relève l'empreinte du certificat. À son premier démarrage le serveur crée son propre certificat ; l'empreinte va dans le lien d'invitation.",
                "Crée une invitation et transmets-la sous forme de lien. On ne rejoint qu'avec une invitation.",
                "Rejoins avec le lien dans l'app (Réglages, Expert, active le mode serveur), puis récupère le code de propriétaire et saisis-le dans le menu du serveur. Le code sert une fois et n'apparaît jamais dans le journal.",
            ],
            in_notes: [
                ("Ports", "TCP 8443 pour la connexion, UDP 8443 pour la voix. L'UDP ne traverse jamais un proxy inverse ni un proxy CDN. Si l'UDP est bloqué, la voix se replie sur la connexion normale et est plus lente."),
                ("Proxy inverse", "Avec <code>docker-compose.proxy.yml</code>, Caddy se place devant et obtient un certificat public. Le lien n'a alors plus besoin de l'empreinte."),
                ("Sauvegarde", "Sauvegarde ensemble le volume et le <code>DATA_KEY</code>. La base de données et les fichiers sont chiffrés sur le disque."),
                ("Responsabilité", "En tant qu'exploitant tu peux lire le texte et les fichiers et, en mode standard, écouter la voix. Dis-le à tes membres."),
            ],
            in_more: "Tous les réglages, voix, modération et sauvegarde : le guide de l'exploitant dans le dépôt (en allemand)",
        },
    }
}

/// Tester + author credits, appended to the home page.
fn credits(l: Lang) -> String {
    let (tested, concept, ai) = match l {
        Lang::En => ("Tested by", "Concept &amp; programming by", "Yes, we used AI."),
        Lang::De => ("Getestet von", "Konzept &amp; Programmierung von", "Ja, wir haben KI benutzt."),
        Lang::It => ("Testato da", "Ideazione e programmazione di", "Sì, abbiamo usato l'IA."),
        Lang::Es => ("Probado por", "Concepto y programación de", "Sí, usamos IA."),
        Lang::Fr => ("Testé par", "Conception et programmation par", "Oui, nous avons utilisé l'IA."),
    };
    format!(
        r#"<p class="eyebrow" style="margin-top:2rem">{tested}</p>
<p class="links">
<a href="https://twitch.tv/smorxel">twitch.tv/smorxel</a>
<a href="https://twitch.tv/JerichoRamirez">twitch.tv/JerichoRamirez</a>
<a href="https://twitch.tv/JustCallMeDeimos">twitch.tv/JustCallMeDeimos</a>
<a href="https://twitch.tv/stormp00per89">twitch.tv/stormp00per89</a>
<a href="https://twitch.tv/x_jazzz_x">twitch.tv/x_jazzz_x</a>
<span>head87x</span>
</p>
<p class="muted">{concept} JustCallMeDeimos &amp; xhead87x (Claude Code &amp; Codex for crosstesting). {ai}</p>"#
    )
}

// ── Download page (/get) ──────────────────────────────────────────────────────

/// One downloadable artifact, parsed from the mirror's manifest.json.
pub struct Artifact {
    pub platform: String, // "windows" | "linux" | "macos" | "android" | "streamdeck"
    pub arch: String,     // "x64" | "amd64" | "arm64" | "armv7" | "x86_64" | "universal"
    pub file: String,
    pub size: u64,
    pub sha256: String,
}

/// Minimal HTML escape for values interpolated into the page (defense in depth;
/// manifest values are CI-controlled but never trust blindly).
fn esc(s: &str) -> String {
    s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;")
}

/// Human-readable byte size, e.g. 10973184 → "10.5 MB".
fn human_size(bytes: u64) -> String {
    let mb = bytes as f64 / 1_048_576.0;
    if mb >= 1.0 {
        format!("{mb:.1} MB")
    } else {
        format!("{:.0} KB", bytes as f64 / 1024.0)
    }
}

struct DlText {
    title: &'static str,
    intro: &'static str,
    store_btn: &'static str,
    store_note: &'static str,
    win: &'static str,
    win_note: &'static str,
    linux: &'static str,
    linux_note: &'static str,
    android: &'static str,
    android_note: &'static str,
    macos: &'static str,
    macos_note: &'static str,
    deck: &'static str,
    deck_note: &'static str,
    verify: &'static str,
    none: &'static str,
}

fn dl_text(l: Lang) -> DlText {
    match l {
        Lang::En => DlText {
            title: "Downloads",
            intro: "Recommended: Microsoft code-signs the Store build, so it installs without a warning. The direct downloads below are unsigned. Verify the SHA-256 after downloading.",
            store_btn: "Get it from Microsoft Store",
            store_note: "The Store version updates automatically and shows no SmartScreen warning.",
            win: "Windows",
            win_note: "Unsigned. Windows SmartScreen warns: \"More info\" then \"Run anyway\".",
            linux: "Linux",
            linux_note: "Unsigned .deb / .rpm / .AppImage, plus Flatpak for SteamOS / Steam Deck (flatpak install ./subraum.flatpak). Make AppImages executable: chmod +x.",
            android: "Android",
            android_note: "Debug-signed APK for sideloading (testing). Enable \"install unknown apps\".",
            macos: "macOS",
            macos_note: "Unsigned .dmg (Apple Silicon + Intel). First launch: right-click the app, then Open.",
            deck: "Stream Deck",
            deck_note: "Plugin for the Elgato Stream Deck (6.4 or newer): hold-to-talk, mute, channels, volume. The keys show live status. Double-click the file to install it. It needs a running subraum 0.3 or newer.",
            verify: "SHA-256:",
            none: "No builds available yet. Check back after the next release.",
        },
        Lang::De => DlText {
            title: "Downloads",
            intro: "Empfohlen: Microsoft signiert die Store-Version, sie installiert ohne Warnung. Die direkten Downloads unten sind unsigniert. Prüfe nach dem Download die SHA-256.",
            store_btn: "Im Microsoft Store holen",
            store_note: "Die Store-Version aktualisiert sich automatisch und zeigt keine SmartScreen-Warnung.",
            win: "Windows",
            win_note: "Unsigniert. Windows SmartScreen warnt: „Weitere Informationen\" → „Trotzdem ausführen\".",
            linux: "Linux",
            linux_note: "Unsigniertes .deb / .rpm / .AppImage, dazu Flatpak für SteamOS / Steam Deck (flatpak install ./subraum.flatpak). AppImage ausführbar machen: chmod +x.",
            android: "Android",
            android_note: "Debug-signierte APK zum Sideloaden (Test). „Unbekannte Apps installieren\" erlauben.",
            macos: "macOS",
            macos_note: "Unsigniertes .dmg (Apple Silicon + Intel). Erster Start: Rechtsklick auf die App → Öffnen.",
            deck: "Stream Deck",
            deck_note: "Plugin für das Elgato Stream Deck (ab 6.4): Push-to-Talk halten, Mikro, Kanäle, Lautstärke. Die Tasten zeigen den Live-Status. Doppelklick auf die Datei installiert das Plugin. Es braucht ein laufendes subraum ab 0.3.",
            verify: "SHA-256:",
            none: "Noch keine Builds verfügbar. Schau nach dem nächsten Release wieder vorbei.",
        },
        Lang::It => DlText {
            title: "Download",
            intro: "Consigliato: Microsoft firma la versione dello Store, quindi si installa senza avvisi. I download diretti qui sotto non sono firmati. Verifica lo SHA-256 dopo il download.",
            store_btn: "Scarica dal Microsoft Store",
            store_note: "La versione dello Store si aggiorna da sola e non mostra avvisi SmartScreen.",
            win: "Windows",
            win_note: "Non firmato. Windows SmartScreen avvisa: \"Ulteriori informazioni\" → \"Esegui comunque\".",
            linux: "Linux",
            linux_note: ".deb / .rpm / .AppImage non firmati, più Flatpak per SteamOS / Steam Deck (flatpak install ./subraum.flatpak). Rendi eseguibile l'AppImage: chmod +x.",
            android: "Android",
            android_note: "APK con firma di debug per il sideload (test). Abilita \"installa app sconosciute\".",
            macos: "macOS",
            macos_note: ".dmg non firmato (Apple Silicon + Intel). Primo avvio: clic destro sull'app → Apri.",
            deck: "Stream Deck",
            deck_note: "Plugin per Elgato Stream Deck (da 6.4): push-to-talk, microfono, canali, volume. I tasti mostrano lo stato live. Fai doppio clic sul file per installarlo. Richiede subraum 0.3 o successivo in esecuzione.",
            verify: "SHA-256:",
            none: "Nessuna build disponibile. Torna dopo la prossima release.",
        },
        Lang::Es => DlText {
            title: "Descargas",
            intro: "Recomendado: Microsoft firma la versión de la Store, así que se instala sin avisos. Las descargas directas de abajo no están firmadas. Verifica el SHA-256 tras descargar.",
            store_btn: "Descargar de Microsoft Store",
            store_note: "La versión de la Store se actualiza sola y no muestra avisos de SmartScreen.",
            win: "Windows",
            win_note: "Sin firmar. Windows SmartScreen avisa: \"Más información\" → \"Ejecutar de todas formas\".",
            linux: "Linux",
            linux_note: ".deb / .rpm / .AppImage sin firmar, más Flatpak para SteamOS / Steam Deck (flatpak install ./subraum.flatpak). Haz ejecutable el AppImage: chmod +x.",
            android: "Android",
            android_note: "APK firmada en depuración para instalación manual (pruebas). Activa \"instalar apps desconocidas\".",
            macos: "macOS",
            macos_note: ".dmg sin firmar (Apple Silicon + Intel). Primer inicio: clic derecho en la app → Abrir.",
            deck: "Stream Deck",
            deck_note: "Plugin para Elgato Stream Deck (desde 6.4): pulsar para hablar, micrófono, canales, volumen. Las teclas muestran el estado en vivo. Haz doble clic en el archivo para instalarlo. Requiere subraum 0.3 o posterior en ejecución.",
            verify: "SHA-256:",
            none: "Aún no hay compilaciones. Vuelve tras la próxima versión.",
        },
        Lang::Fr => DlText {
            title: "Téléchargements",
            intro: "Recommandé : Microsoft signe la version du Store, elle s'installe donc sans avertissement. Les téléchargements directs ci-dessous ne sont pas signés. Vérifiez le SHA-256 après téléchargement.",
            store_btn: "Obtenir sur le Microsoft Store",
            store_note: "La version du Store se met à jour automatiquement et n'affiche aucun avertissement SmartScreen.",
            win: "Windows",
            win_note: "Non signé. Windows SmartScreen avertit : « Informations complémentaires » → « Exécuter quand même ».",
            linux: "Linux",
            linux_note: ".deb / .rpm / .AppImage non signés, plus Flatpak pour SteamOS / Steam Deck (flatpak install ./subraum.flatpak). Rendez l'AppImage exécutable : chmod +x.",
            android: "Android",
            android_note: "APK signé en debug pour le sideload (test). Activez « installer des applis inconnues ».",
            macos: "macOS",
            macos_note: ".dmg non signé (Apple Silicon + Intel). Premier lancement : clic droit sur l'app → Ouvrir.",
            deck: "Stream Deck",
            deck_note: "Plugin pour l'Elgato Stream Deck (à partir de 6.4) : appuyer-pour-parler, micro, canaux, volume. Les touches affichent l'état en direct. Double-cliquez sur le fichier pour l'installer. Il faut un subraum 0.3 ou plus récent en cours d'exécution.",
            verify: "SHA-256 :",
            none: "Aucune version disponible pour l'instant. Revenez après la prochaine release.",
        },
    }
}

/// One platform section: heading + note + a list of artifact rows. Empty string
/// when no artifact matches `platform`, so the section is omitted entirely.
fn dl_section(base: &str, head: &str, note: &str, verify: &str, platform: &str, arts: &[Artifact]) -> String {
    let rows: String = arts
        .iter()
        .filter(|a| a.platform == platform)
        .map(|a| {
            format!(
                r#"<li><a class="file" href="{base}/download/{file}">{file}</a>
<span class="meta">{size} · {arch}</span>
<span class="sha">{verify} {sha}</span></li>"#,
                base = base,
                file = esc(&a.file),
                size = human_size(a.size),
                arch = esc(&a.arch),
                verify = verify,
                sha = esc(&a.sha256),
            )
        })
        .collect();
    if rows.is_empty() {
        String::new()
    } else {
        format!(
            "<section class=\"sec\">\n<p class=\"eyebrow\">{head}</p>\n<p class=\"muted prose\">{note}</p>\n<ul class=\"arts\">{rows}</ul>\n</section>\n"
        )
    }
}

/// Localized download page: MS Store badge + per-platform artifact lists with
/// SHA-256, fed by the mirror's manifest.json (`arts`). `version` is shown in
/// the heading when known.
pub fn downloads(l: Lang, base: &str, version: Option<&str>, arts: &[Artifact]) -> (&'static str, String) {
    let t = dl_text(l);
    let ver = version.map(|v| format!("v{}", esc(v))).unwrap_or_else(|| "n/a".into());
    let mut body = format!(
        // Platform names and "SHA-256" are proper nouns, so the eyebrow needs no
        // translation — only the version varies.
        r#"<section class="sec hero">
<p class="eyebrow">Windows · Linux · macOS · Android · Stream Deck · SHA-256 · <b>{ver}</b></p>
<h1>{title}</h1>
<p class="lede">{intro}</p>
<p>{store}</p>
<p class="muted prose">{store_note}</p>
</section>
"#,
        ver = ver,
        title = t.title,
        intro = t.intro,
        store = store_badge(t.store_btn),
        store_note = t.store_note,
    );
    if arts.is_empty() {
        body.push_str(&format!("<section class=\"sec\"><p class=\"muted\">{}</p></section>", t.none));
        return (t.title, body);
    }
    body.push_str(&dl_section(base, t.win, t.win_note, t.verify, "windows", arts));
    body.push_str(&dl_section(base, t.linux, t.linux_note, t.verify, "linux", arts));
    body.push_str(&dl_section(base, t.macos, t.macos_note, t.verify, "macos", arts));
    body.push_str(&dl_section(base, t.android, t.android_note, t.verify, "android", arts));
    body.push_str(&dl_section(base, t.deck, t.deck_note, t.verify, "streamdeck", arts));
    (t.title, body)
}

/// Wraps a static document body in the page's section/measure structure. Keeping
/// this here means the legal texts stay plain HTML in one language each — the
/// layout is applied once instead of being duplicated into fifteen constants.
pub fn doc(body: &str) -> String {
    format!("<section class=\"sec hero\"><div class=\"prose\">{body}</div></section>")
}

pub fn privacy(l: Lang) -> (&'static str, String) {
    match l {
        Lang::En => ("Privacy", doc(PRIVACY_EN)),
        Lang::De => ("Datenschutz", doc(PRIVACY_DE)),
        Lang::It => ("Privacy", doc(PRIVACY_IT)),
        Lang::Es => ("Privacidad", doc(PRIVACY_ES)),
        Lang::Fr => ("Confidentialité", doc(PRIVACY_FR)),
    }
}

pub fn legal(l: Lang) -> (&'static str, String) {
    match l {
        Lang::En => ("Legal notice", doc(LEGAL_EN)),
        Lang::De => ("Impressum", doc(LEGAL_DE)),
        Lang::It => ("Note legali", doc(LEGAL_IT)),
        Lang::Es => ("Aviso legal", doc(LEGAL_ES)),
        Lang::Fr => ("Mentions légales", doc(LEGAL_FR)),
    }
}

pub fn license(l: Lang) -> (&'static str, String) {
    let body = |intro: &str, h: &str, b1: &str, b2: &str, b3: &str, b4: &str, ch: &str, ct: &str, mail: &str, sumh: &str, full: &str, foot: &str| {
        format!(
            r#"<h1>{intro}</h1>
<p>subraum: <b>PolyForm Noncommercial License 1.0.0</b>.</p>
<h2>{h}</h2>
<ul><li>{b1}</li><li>{b2}</li><li>{b3}</li><li>{b4}</li></ul>
<h2>{ch}</h2>
<p>{ct}</p>
<p>{mail}: <a href="mailto:commercialusage@raumdock.org">commercialusage@raumdock.org</a></p>
<p>{sumh}</p>
<p><a class="dl" href="{GITHUB_URL}/blob/main/LICENSE">{full}</a></p>
<p class="muted">© head87x &amp; justcallmedeimos. {foot}</p>"#
        )
    };
    let body = |a, b, c, d, e, f, g, h, i, j, k, m| doc(&body(a, b, c, d, e, f, g, h, i, j, k, m));
    match l {
        Lang::En => ("License", body(
            "License: non-commercial", "In short",
            "Use, copy, modify, share: for any non-commercial purpose (private, community, education, research).",
            "No commercial use without a separate license.",
            "Keep the license and copyright notices.",
            "Provided as is, without warranty or liability.",
            "Commercial use", "Commercial use requires a separate commercial license: selling, sublicensing, hosting as a paid service, integrating into commercial products, or use in revenue-generating activities.",
            "Inquiries", "This is a summary. The full license text is binding:", "View the full license (LICENSE)", "PolyForm Noncommercial License 1.0.0, see polyformproject.org.")),
        Lang::De => ("Lizenz", body(
            "Lizenz: nicht-kommerziell", "Kurz gesagt",
            "Nutzen, kopieren, ändern, weitergeben: für jeden nicht-kommerziellen Zweck (privat, Community, Bildung, Forschung).",
            "Keine kommerzielle Nutzung ohne gesonderte Lizenz.",
            "Lizenz- und Urhebervermerke beibehalten.",
            "Ohne Gewähr / ohne Haftung.",
            "Kommerzielle Nutzung", "Kommerzielle Nutzung erfordert eine separate kommerzielle Lizenz: Verkauf, Unterlizenzierung, Betrieb als bezahlter Dienst, Integration in kommerzielle Produkte oder Nutzung in umsatzgenerierenden Aktivitäten.",
            "Anfragen", "Dies ist eine Zusammenfassung. Verbindlich ist der vollständige Lizenztext:", "Vollständige Lizenz (LICENSE) ansehen", "PolyForm Noncommercial License 1.0.0, siehe polyformproject.org.")),
        Lang::It => ("Licenza", body(
            "Licenza: non commerciale", "In breve",
            "Usare, copiare, modificare, condividere: per qualsiasi scopo non commerciale (privato, community, istruzione, ricerca).",
            "Nessun uso commerciale senza una licenza separata.",
            "Mantenere gli avvisi di licenza e copyright.",
            "Fornito così com'è, senza garanzie né responsabilità.",
            "Uso commerciale", "L'uso commerciale richiede una licenza commerciale separata: vendita, sublicenza, hosting come servizio a pagamento, integrazione in prodotti commerciali o uso in attività che generano ricavi.",
            "Richieste", "Questo è un riassunto. Fa fede il testo completo della licenza:", "Vedi la licenza completa (LICENSE)", "PolyForm Noncommercial License 1.0.0, vedi polyformproject.org.")),
        Lang::Es => ("Licencia", body(
            "Licencia: no comercial", "En resumen",
            "Usar, copiar, modificar, compartir: para cualquier fin no comercial (privado, comunidad, educación, investigación).",
            "Sin uso comercial sin una licencia aparte.",
            "Conservar los avisos de licencia y copyright.",
            "Se ofrece tal cual, sin garantía ni responsabilidad.",
            "Uso comercial", "El uso comercial requiere una licencia comercial aparte: venta, sublicencia, alojamiento como servicio de pago, integración en productos comerciales o uso en actividades que generan ingresos.",
            "Consultas", "Esto es un resumen. El texto completo de la licencia es vinculante:", "Ver la licencia completa (LICENSE)", "PolyForm Noncommercial License 1.0.0, ver polyformproject.org.")),
        Lang::Fr => ("Licence", body(
            "Licence : non commerciale", "En bref",
            "Utiliser, copier, modifier, partager : pour tout usage non commercial (privé, communauté, éducation, recherche).",
            "Aucun usage commercial sans licence distincte.",
            "Conserver les mentions de licence et de droit d'auteur.",
            "Fourni en l'état, sans garantie ni responsabilité.",
            "Usage commercial", "L'usage commercial nécessite une licence commerciale distincte : vente, sous-licence, hébergement en service payant, intégration dans des produits commerciaux ou usage dans des activités génératrices de revenus.",
            "Demandes", "Ceci est un résumé. Le texte complet de la licence fait foi :", "Voir la licence complète (LICENSE)", "PolyForm Noncommercial License 1.0.0, voir polyformproject.org.")),
    }
}

/// Share-link landing in the chosen language (`code` is already HTML-escaped).
pub fn landing(l: Lang, base: &str, code: &str) -> String {
    // (intro, codelbl, step_install, step2, store_btn, unsigned_btn, ss_note, foot)
    let (intro, codelbl, step1, step2, store_btn, unsigned_btn, ss_note, foot) = match l {
        Lang::En => ("You have been invited to a voice session.", "Session code:", "Install the app. We recommend the Microsoft Store version.", "Open the app → Join → enter the code + the 6-digit PIN (from the host).", "Get it from Microsoft Store", "Direct download (unsigned installer)", "The direct installer is not code-signed, so Windows SmartScreen shows a warning. To install anyway: click \u{201c}More info\u{201d} \u{2192} \u{201c}Run anyway\u{201d}. The Microsoft Store version shows no warning.", "Audio runs directly peer-to-peer (encrypted). The server only brokers."),
        Lang::De => ("Du wurdest zu einer Voice-Session eingeladen.", "Session-Code:", "App installieren. Wir empfehlen die Microsoft-Store-Version.", "App \u{f6}ffnen \u{2192} Beitreten \u{2192} Code + die 6-stellige PIN (vom Host) eingeben.", "Im Microsoft Store holen", "Direkter Download (unsigniertes Installationsprogramm)", "Der direkte Installer ist nicht signiert, daher warnt Windows SmartScreen. Trotzdem installieren: auf \u{201e}Weitere Informationen\u{201c} \u{2192} \u{201e}Trotzdem ausf\u{fc}hren\u{201c} klicken. Die Microsoft-Store-Version warnt nicht.", "Audio l\u{e4}uft direkt Peer-zu-Peer (verschl\u{fc}sselt). Der Server vermittelt nur."),
        Lang::It => ("Sei stato invitato a una sessione vocale.", "Codice sessione:", "Installa l'app. Consigliamo la versione del Microsoft Store.", "Apri l'app \u{2192} Partecipa \u{2192} inserisci il codice + il PIN di 6 cifre (dall'host).", "Scarica dal Microsoft Store", "Download diretto (installer non firmato)", "L'installer diretto non \u{e8} firmato, quindi Windows SmartScreen mostra un avviso. Per installare comunque: \u{201c}Ulteriori informazioni\u{201d} \u{2192} \u{201c}Esegui comunque\u{201d}. La versione del Microsoft Store non mostra avvisi.", "L'audio \u{e8} diretto peer-to-peer (cifrato). Il server fa solo da tramite."),
        Lang::Es => ("Te han invitado a una sesi\u{f3}n de voz.", "C\u{f3}digo de sesi\u{f3}n:", "Instala la app. Recomendamos la versión de Microsoft Store.", "Abre la app \u{2192} Unirse \u{2192} introduce el c\u{f3}digo + el PIN de 6 d\u{ed}gitos (del anfitri\u{f3}n).", "Descargar de Microsoft Store", "Descarga directa (instalador sin firmar)", "El instalador directo no est\u{e1} firmado, por lo que Windows SmartScreen muestra una advertencia. Para instalar igualmente: \u{201c}M\u{e1}s informaci\u{f3}n\u{201d} \u{2192} \u{201c}Ejecutar de todas formas\u{201d}. La versi\u{f3}n de Microsoft Store no muestra advertencias.", "El audio es directo peer-to-peer (cifrado). El servidor solo intermedia."),
        Lang::Fr => ("Vous avez \u{e9}t\u{e9} invit\u{e9} \u{e0} une session vocale.", "Code de session :", "Installez l'app. Nous recommandons la version du Microsoft Store.", "Ouvrez l'app \u{2192} Rejoindre \u{2192} saisissez le code + le PIN \u{e0} 6 chiffres (de l'h\u{f4}te).", "Obtenir sur le Microsoft Store", "T\u{e9}l\u{e9}chargement direct (installeur non sign\u{e9})", "L'installeur direct n'est pas sign\u{e9}, donc Windows SmartScreen affiche un avertissement. Pour installer quand m\u{ea}me : \u{ab} Informations compl\u{e9}mentaires \u{bb} \u{2192} \u{ab} Ex\u{e9}cuter quand m\u{ea}me \u{bb}. La version du Microsoft Store n'affiche aucun avertissement.", "L'audio est direct pair-\u{e0}-pair (chiffr\u{e9}). Le serveur ne fait que l'interm\u{e9}diaire."),
    };
    // The code is the reason the visitor is here, so it leads — headline first,
    // then the two steps that turn it into a working session.
    format!(
        r#"<section class="sec hero">
<p class="eyebrow">{codelbl}</p>
<p class="code">{code}</p>
<h1>subraum</h1>
<p class="tagline">encrypted communication</p>
<p class="lede">{intro}</p>
</section>

<section class="sec">
<ol class="steps">
<li>{step1}</li>
<li>{step2}</li>
</ol>
<p><a class="dl store" href="{STORE_URL}">{store_btn}</a></p>
<p><a class="dl" href="{base}/download/">{unsigned_btn}</a></p>
<p class="muted prose">{ss_note}</p>
<p class="muted prose">{foot}</p>
</section>"#
    )
}

// ── Long page bodies kept as constants for readability ───────────────────────

const PRIVACY_EN: &str = r#"<h1>Privacy</h1>
<p class="muted">subraum is built for data minimisation.</p>
<p>This page covers the website, conversations without a server of your own (mesh) and the public test server of the beta. The test server stores more than the mesh does: see <a href="/privacy?lang=en#beta">Beta and public test server</a>.</p>
<h2>Website and mesh: what does NOT happen</h2>
<ul>
<li><b>No audio/chat recording.</b> Voice and text are peer-to-peer (DTLS-SRTP / encrypted DataChannel) and are stored nowhere.</li>
<li><b>No accounts</b>, no login, no tracking, no ads, <b>no tracking cookies</b>.</li>
<li>The brokering server <b>never sees media</b>. Voice and chat never pass through it.</li>
</ul>
<h2>Website and mesh: what is processed</h2>
<ul>
<li><b>Signaling</b>: to connect, the apps exchange connection data via the server (SDP/ICE candidates, chosen display name, room/session mapping). This lives only <b>in memory</b> and is dropped once the room is empty (within 24&nbsp;h at most).</li>
<li><b>Session brokering</b>: a random code + 6-digit PIN are held temporarily in memory (max 24&nbsp;h) to let mates join without configuration.</li>
<li><b>Connection metadata</b>: like any internet service the server technically sees IP addresses on connect; they are not persistently logged.</li>
<li><b>TURN relay (fallback only)</b>: if no direct path is possible, encrypted audio may pass through a relay. It forwards only <b>encrypted bytes</b> and cannot decrypt them.</li>
<li><b>Text size</b>: picking a larger size on this site sets exactly one cookie, <code>subraum_ui</code>, holding nothing but <code>md</code>, <code>lg</code> or <code>xl</code>. It expires after a year, goes to nobody else and identifies no one. Without it the size resets on your next visit; browser zoom (Ctrl&nbsp;+) does the same job with no cookie at all.</li>
</ul>
<h2>Third parties</h2>
<p>Installers are served via GitHub Releases (GitHub's privacy terms apply to the download). The app asks GitHub for new versions; GitHub sees your IP address when it does. STUN/TURN may use public STUN servers for NAT discovery.</p>
<h2 id="beta">Beta and public test server</h2>
<p>The beta app connects to servers that store members, messages and files permanently. We are the controller for the public test server <code>singularity.raumdock.org</code>. For any other server it is that server's operator.</p>
<h3>What the test server stores</h3>
<ul>
<li><b>Membership</b>: display name, your app's public keys, time of joining and of your last visit, roles, your answers to the questions on joining, and settings such as whisper blocks. We do not ask for your real name or email address.</li>
<li><b>Messages, reactions and files</b>, including earlier versions of edited messages. Storage is encrypted, but not end-to-end: <b>as the operator we can read text and files.</b></li>
<li><b>Consent to rules</b>: public key, fingerprint, version and time.</li>
<li><b>Moderation</b>: a log of actions such as kicks, bans and mutes. A ban can also block the IP address, which is then stored. Otherwise the server stores no IP addresses; it only processes them while you are connected.</li>
</ul>
<h3>Voice</h3>
<p>Voice passes through the test server and is <b>not recorded</b>. In standard channels the operator could technically listen in; in end-to-end encrypted channels it cannot.</p>
<h3>How long</h3>
<ul>
<li>Messages and files stay until you or a moderator delete them or we reset the test server. Deleting also removes the earlier versions.</li>
<li>If you leave the server, your display name, public keys and messages stay stored. Roles and answers are deleted at once. We delete the rest on request.</li>
<li>The proof of your consent is deleted one year after you leave.</li>
<li>The moderation log and bans stay as long as the test server exists, or until the ban is lifted.</li>
<li>Deleted data can remain in backups for up to 7 days.</li>
</ul>
<h3>Who else receives data</h3>
<ul>
<li>Other members see your name, your roles and what you write in channels they can see.</li>
<li><b>KLIPY</b> (GIFs): when you search for a GIF or your app shows one, it loads it directly from KLIPY. KLIPY sees your IP address and your search terms.</li>
<li><b>Link previews</b>: our server fetches the preview, not your app. The linked site does not see your IP address through it.</li>
<li><b>GitHub</b>: the beta app checks for updates there and downloads them. GitHub sees your IP address.</li>
<li>The test server runs on a machine at a hosting provider.</li>
</ul>
<h3>Legal basis</h3>
<p>We process the data to provide the test server to you (Art.&nbsp;6(1)(b) GDPR). Moderation, bans, backups and the proof of consent rest on our legitimate interest in running it safely (Art.&nbsp;6(1)(f) GDPR).</p>
<h2>Your rights</h2>
<p>You can request access, correction, deletion, restriction and a copy of your data, and object to its processing. Write to <a href="mailto:tower@raumdock.org">tower@raumdock.org</a>. For data on the test server, give your display name and the fingerprint shown in the app so that we can find you. You can also complain to a data protection authority.</p>
<h2>Contact</h2>
<p>Controller: see the <a href="/legal?lang=en">legal notice</a>. Requests to <a href="mailto:tower@raumdock.org">tower@raumdock.org</a>.</p>"#;

const PRIVACY_DE: &str = r#"<h1>Datenschutz&shy;erklärung</h1>
<p class="muted">subraum ist auf Datensparsamkeit ausgelegt.</p>
<p>Diese Seite gilt für die Website, für Gespräche ohne eigenen Server (Mesh) und für den öffentlichen Testserver der Beta. Auf dem Testserver wird mehr gespeichert als im Mesh: siehe <a href="/privacy?lang=de#beta">Beta und öffentlicher Testserver</a>.</p>
<h2>Website und Mesh: was NICHT passiert</h2>
<ul>
<li><b>Keine Audio-/Chat-Aufzeichnung.</b> Sprache und Text laufen Peer-to-Peer (DTLS-SRTP bzw. verschlüsselter DataChannel) und werden nirgends gespeichert.</li>
<li><b>Keine Benutzerkonten</b>, kein Login, kein Tracking, keine Werbung, <b>keine Tracking-Cookies</b>.</li>
<li>Der Vermittlungsserver <b>sieht den Medieninhalt nicht</b>. Stimme und Chat fließen nie über ihn.</li>
</ul>
<h2>Website und Mesh: was verarbeitet wird</h2>
<ul>
<li><b>Signaling</b>: Beim Verbinden tauschen die Apps über den Server Verbindungsdaten aus (SDP/ICE-Kandidaten, Anzeigename, Raum-/Session-Zuordnung). Diese liegen nur <b>flüchtig im Arbeitsspeicher</b> und werden gelöscht, sobald der Raum leer ist (spätestens nach 24&nbsp;h).</li>
<li><b>Session-Vermittlung</b>: Ein zufälliger Code + 6-stellige PIN werden temporär im Speicher gehalten (max. 24&nbsp;h).</li>
<li><b>Verbindungs-Metadaten</b>: Wie bei jedem Internetdienst sind dem Server beim Verbinden IP-Adressen technisch bekannt; sie werden nicht dauerhaft protokolliert.</li>
<li><b>TURN-Relay (nur Fallback)</b>: Falls keine direkte Verbindung möglich ist, kann verschlüsselter Audioverkehr über einen Relay laufen. Der Relay leitet nur <b>verschlüsselte Bytes</b> weiter.</li>
<li><b>Schriftgröße</b>: Wer auf dieser Seite eine größere Darstellung wählt, bekommt genau einen Cookie, <code>subraum_ui</code>, mit nichts darin außer <code>md</code>, <code>lg</code> oder <code>xl</code>. Er läuft nach einem Jahr ab, geht an niemanden sonst und identifiziert niemanden. Ohne ihn steht die Größe beim nächsten Besuch wieder auf normal; der Browser-Zoom (Strg&nbsp;+) leistet dasselbe ganz ohne Cookie.</li>
</ul>
<h2>Drittanbieter</h2>
<p>Installer werden über GitHub Releases bereitgestellt (beim Download gelten die Bestimmungen von GitHub). Die App fragt bei GitHub nach neuen Versionen; GitHub sieht dabei deine IP-Adresse. STUN/TURN kann öffentliche STUN-Server zur NAT-Erkennung nutzen.</p>
<h2 id="beta">Beta und öffentlicher Testserver</h2>
<p>Die Beta-App verbindet sich mit Servern, die Mitglieder, Nachrichten und Dateien dauerhaft speichern. Für den öffentlichen Testserver <code>singularity.raumdock.org</code> sind wir verantwortlich. Für jeden anderen Server ist es dessen Betreiber.</p>
<h3>Was der Testserver speichert</h3>
<ul>
<li><b>Mitgliedschaft</b>: Anzeigename, öffentliche Schlüssel deiner App, Zeit des Beitritts und des letzten Besuchs, Rollen, deine Antworten auf Fragen beim Beitritt und Einstellungen wie Flüstersperren. Klarname und E-Mail-Adresse fragen wir nicht ab.</li>
<li><b>Nachrichten, Reaktionen und Dateien</b>, auch frühere Fassungen bearbeiteter Nachrichten. Die Speicherung ist verschlüsselt, aber nicht Ende-zu-Ende: <b>Text und Dateien können wir als Betreiber lesen.</b></li>
<li><b>Zustimmung zu Regeln</b>: öffentlicher Schlüssel, Fingerabdruck, Fassung und Zeit.</li>
<li><b>Moderation</b>: ein Protokoll über Eingriffe wie Kick, Bann oder Stummschalten. Bei einem Bann kann zusätzlich die IP-Adresse gesperrt und dafür gespeichert werden. Sonst speichert der Server keine IP-Adressen; er verarbeitet sie nur während der Verbindung.</li>
</ul>
<h3>Sprache</h3>
<p>Sprache läuft über den Testserver und wird <b>nicht aufgezeichnet</b>. In Standard-Kanälen könnte der Betreiber technisch mithören, in Ende-zu-Ende-verschlüsselten Kanälen nicht.</p>
<h3>Wie lange</h3>
<ul>
<li>Nachrichten und Dateien bleiben, bis du oder ein Moderator sie löscht oder wir den Testserver zurücksetzen. Beim Löschen werden auch die früheren Fassungen entfernt.</li>
<li>Verlässt du den Server, bleiben Anzeigename, öffentliche Schlüssel und deine Nachrichten gespeichert. Rollen und Antworten werden sofort gelöscht. Den Rest löschen wir auf Anfrage.</li>
<li>Der Nachweis deiner Zustimmung wird ein Jahr nach deinem Austritt gelöscht.</li>
<li>Moderationsprotokoll und Banne bleiben, solange der Testserver besteht oder bis der Bann aufgehoben wird.</li>
<li>In Sicherungen können gelöschte Daten noch bis zu 7 Tage stehen.</li>
</ul>
<h3>Wer noch Daten bekommt</h3>
<ul>
<li>Andere Mitglieder sehen deinen Namen, deine Rollen und was du in Kanälen schreibst, die sie sehen dürfen.</li>
<li><b>KLIPY</b> (GIFs): Suchst du ein GIF oder zeigt deine App eines an, lädt sie es direkt bei KLIPY. KLIPY sieht dabei deine IP-Adresse und deine Suchwörter.</li>
<li><b>Linkvorschau</b>: Die Vorschau ruft unser Server ab, nicht deine App. Die verlinkte Seite sieht deine IP-Adresse dadurch nicht.</li>
<li><b>GitHub</b>: Die Beta-App fragt dort nach Updates und lädt sie herunter. GitHub sieht dabei deine IP-Adresse.</li>
<li>Der Testserver läuft auf einem Server bei einem Hosting-Anbieter.</li>
</ul>
<h3>Rechtsgrundlage</h3>
<p>Wir verarbeiten die Daten, um dir den Testserver bereitzustellen (Art.&nbsp;6 Abs.&nbsp;1 lit.&nbsp;b DSGVO). Moderation, Banne, Sicherungen und der Nachweis der Zustimmung beruhen auf unserem berechtigten Interesse an einem sicheren Betrieb (Art.&nbsp;6 Abs.&nbsp;1 lit.&nbsp;f DSGVO).</p>
<h2>Deine Rechte</h2>
<p>Du kannst Auskunft, Berichtigung, Löschung, Einschränkung und Herausgabe deiner Daten verlangen und der Verarbeitung widersprechen. Schreib uns dafür an <a href="mailto:tower@raumdock.org">tower@raumdock.org</a>. Nenne bei Daten auf dem Testserver deinen Anzeigenamen und den Fingerabdruck aus der App, damit wir dich finden. Du kannst dich auch bei einer Datenschutz-Aufsichtsbehörde beschweren.</p>
<h2>Kontakt</h2>
<p>Verantwortlich: siehe <a href="/legal?lang=de">Impressum</a>. Anfragen an <a href="mailto:tower@raumdock.org">tower@raumdock.org</a>.</p>"#;

const PRIVACY_IT: &str = r#"<h1>Privacy</h1>
<p class="muted">subraum è progettato per la minimizzazione dei dati.</p>
<p>Questa pagina riguarda il sito, le conversazioni senza un proprio server (mesh) e il server di prova pubblico della beta. Il server di prova memorizza più dati del mesh: vedi <a href="/privacy?lang=it#beta">Beta e server di prova pubblico</a>.</p>
<h2>Sito e mesh: cosa NON accade</h2>
<ul>
<li><b>Nessuna registrazione audio/chat.</b> Voce e testo sono peer-to-peer (DTLS-SRTP / DataChannel cifrato) e non vengono memorizzati da nessuna parte.</li>
<li><b>Nessun account</b>, nessun login, nessun tracciamento, nessuna pubblicità, <b>nessun cookie di tracciamento</b>.</li>
<li>Il server di intermediazione <b>non vede i contenuti multimediali</b>.</li>
</ul>
<h2>Sito e mesh: cosa viene trattato</h2>
<ul>
<li><b>Signaling</b>: per connettersi, le app scambiano dati di connessione tramite il server (candidati SDP/ICE, nome visualizzato, associazione stanza/sessione). Restano solo <b>in memoria</b> e vengono eliminati quando la stanza è vuota (entro 24&nbsp;h).</li>
<li><b>Intermediazione sessione</b>: un codice casuale + PIN di 6 cifre sono tenuti temporaneamente in memoria (max 24&nbsp;h).</li>
<li><b>Metadati di connessione</b>: come ogni servizio internet, gli indirizzi IP sono tecnicamente noti alla connessione; non vengono registrati in modo persistente.</li>
<li><b>Relay TURN (solo fallback)</b>: se non è possibile una via diretta, l'audio cifrato può passare per un relay, che inoltra solo <b>byte cifrati</b>.</li>
<li><b>Dimensione del testo</b>: scegliendo una dimensione più grande su questo sito viene impostato esattamente un cookie, <code>subraum_ui</code>, che contiene solo <code>md</code>, <code>lg</code> o <code>xl</code>. Scade dopo un anno, non va a nessun altro e non identifica nessuno. Senza di esso la dimensione torna normale alla visita successiva; lo zoom del browser (Ctrl&nbsp;+) fa lo stesso senza alcun cookie.</li>
</ul>
<h2>Terze parti</h2>
<p>Gli installer sono distribuiti via GitHub Releases. L'app chiede a GitHub se ci sono nuove versioni; GitHub vede il tuo indirizzo IP. STUN/TURN può usare server STUN pubblici per il rilevamento NAT.</p>
<h2 id="beta">Beta e server di prova pubblico</h2>
<p>L'app beta si collega a server che memorizzano in modo permanente membri, messaggi e file. Per il server di prova pubblico <code>singularity.raumdock.org</code> il titolare del trattamento siamo noi. Per ogni altro server lo è il suo gestore.</p>
<h3>Cosa memorizza il server di prova</h3>
<ul>
<li><b>Iscrizione</b>: nome visualizzato, chiavi pubbliche della tua app, data di ingresso e dell'ultima visita, ruoli, le tue risposte alle domande d'ingresso e impostazioni come i blocchi dei sussurri. Non chiediamo il nome reale né l'indirizzo e-mail.</li>
<li><b>Messaggi, reazioni e file</b>, comprese le versioni precedenti dei messaggi modificati. I dati memorizzati sono cifrati, ma non end-to-end: <b>come gestori possiamo leggere testi e file.</b></li>
<li><b>Consenso alle regole</b>: chiave pubblica, impronta, versione e ora.</li>
<li><b>Moderazione</b>: un registro di interventi come espulsioni, ban e silenziamenti. Un ban può bloccare anche l'indirizzo IP, che in quel caso viene memorizzato. Altrimenti il server non memorizza indirizzi IP; li tratta solo durante la connessione.</li>
</ul>
<h3>Voce</h3>
<p>La voce passa per il server di prova e <b>non viene registrata</b>. Nei canali standard il gestore potrebbe tecnicamente ascoltare, nei canali cifrati end-to-end no.</p>
<h3>Per quanto tempo</h3>
<ul>
<li>Messaggi e file restano finché tu o un moderatore li eliminate o finché non azzeriamo il server di prova. L'eliminazione rimuove anche le versioni precedenti.</li>
<li>Se lasci il server, il nome visualizzato, le chiavi pubbliche e i tuoi messaggi restano memorizzati. Ruoli e risposte vengono eliminati subito. Il resto lo eliminiamo su richiesta.</li>
<li>La prova del tuo consenso viene eliminata un anno dopo la tua uscita.</li>
<li>Il registro di moderazione e i ban restano finché esiste il server di prova o finché il ban non viene revocato.</li>
<li>I dati eliminati possono restare nei backup fino a 7 giorni.</li>
</ul>
<h3>Chi altro riceve dati</h3>
<ul>
<li>Gli altri membri vedono il tuo nome, i tuoi ruoli e ciò che scrivi nei canali a cui hanno accesso.</li>
<li><b>KLIPY</b> (GIF): quando cerchi una GIF o la tua app ne mostra una, la carica direttamente da KLIPY. KLIPY vede il tuo indirizzo IP e i termini di ricerca.</li>
<li><b>Anteprime dei link</b>: le scarica il nostro server, non la tua app. Il sito collegato non vede così il tuo indirizzo IP.</li>
<li><b>GitHub</b>: l'app beta vi cerca gli aggiornamenti e li scarica. GitHub vede il tuo indirizzo IP.</li>
<li>Il server di prova gira su una macchina presso un fornitore di hosting.</li>
</ul>
<h3>Base giuridica</h3>
<p>Trattiamo i dati per fornirti il server di prova (art.&nbsp;6, par.&nbsp;1, lett.&nbsp;b GDPR). Moderazione, ban, backup e prova del consenso si basano sul nostro legittimo interesse a un esercizio sicuro (art.&nbsp;6, par.&nbsp;1, lett.&nbsp;f GDPR).</p>
<h2>I tuoi diritti</h2>
<p>Puoi chiedere accesso, rettifica, cancellazione, limitazione e una copia dei tuoi dati e opporti al trattamento. Scrivi a <a href="mailto:tower@raumdock.org">tower@raumdock.org</a>. Per i dati sul server di prova indica il nome visualizzato e l'impronta mostrata nell'app, così possiamo trovarti. Puoi anche presentare reclamo a un'autorità per la protezione dei dati.</p>
<h2>Contatto</h2>
<p>Titolare: vedi <a href="/legal?lang=it">note legali</a>. Richieste a <a href="mailto:tower@raumdock.org">tower@raumdock.org</a>.</p>"#;

const PRIVACY_ES: &str = r#"<h1>Privacidad</h1>
<p class="muted">subraum está diseñado para minimizar los datos.</p>
<p>Esta página se aplica al sitio web, a las conversaciones sin servidor propio (mesh) y al servidor de pruebas público de la beta. El servidor de pruebas almacena más datos que el mesh: ver <a href="/privacy?lang=es#beta">Beta y servidor de pruebas público</a>.</p>
<h2>Sitio web y mesh: lo que NO ocurre</h2>
<ul>
<li><b>Sin grabación de audio/chat.</b> La voz y el texto son peer-to-peer (DTLS-SRTP / DataChannel cifrado) y no se almacenan en ningún sitio.</li>
<li><b>Sin cuentas</b>, sin inicio de sesión, sin seguimiento, sin anuncios, <b>sin cookies de seguimiento</b>.</li>
<li>El servidor de intermediación <b>nunca ve el contenido multimedia</b>.</li>
</ul>
<h2>Sitio web y mesh: qué se procesa</h2>
<ul>
<li><b>Señalización</b>: para conectar, las apps intercambian datos de conexión a través del servidor (candidatos SDP/ICE, nombre mostrado, asignación de sala/sesión). Solo permanecen <b>en memoria</b> y se eliminan cuando la sala queda vacía (en 24&nbsp;h como máximo).</li>
<li><b>Intermediación de sesión</b>: un código aleatorio + PIN de 6 dígitos se guardan temporalmente en memoria (máx. 24&nbsp;h).</li>
<li><b>Metadatos de conexión</b>: como cualquier servicio de internet, las direcciones IP se conocen técnicamente al conectar; no se registran de forma persistente.</li>
<li><b>Relay TURN (solo respaldo)</b>: si no hay ruta directa, el audio cifrado puede pasar por un relay, que solo reenvía <b>bytes cifrados</b>.</li>
<li><b>Tamaño del texto</b>: elegir un tamaño mayor en este sitio establece exactamente una cookie, <code>subraum_ui</code>, que contiene solo <code>md</code>, <code>lg</code> o <code>xl</code>. Caduca al cabo de un año, no se envía a nadie más y no identifica a nadie. Sin ella el tamaño vuelve a normal en la próxima visita; el zoom del navegador (Ctrl&nbsp;+) hace lo mismo sin ninguna cookie.</li>
</ul>
<h2>Terceros</h2>
<p>Los instaladores se sirven vía GitHub Releases. La app consulta a GitHub si hay versiones nuevas; GitHub ve entonces tu dirección IP. STUN/TURN puede usar servidores STUN públicos para la detección de NAT.</p>
<h2 id="beta">Beta y servidor de pruebas público</h2>
<p>La app beta se conecta a servidores que almacenan de forma permanente miembros, mensajes y archivos. Del servidor de pruebas público <code>singularity.raumdock.org</code> somos responsables nosotros. De cualquier otro servidor lo es su operador.</p>
<h3>Qué almacena el servidor de pruebas</h3>
<ul>
<li><b>Membresía</b>: nombre mostrado, claves públicas de tu app, momento de ingreso y de la última visita, roles, tus respuestas a las preguntas de ingreso y ajustes como los bloqueos de susurros. No pedimos tu nombre real ni tu correo electrónico.</li>
<li><b>Mensajes, reacciones y archivos</b>, también las versiones anteriores de mensajes editados. El almacenamiento está cifrado, pero no de extremo a extremo: <b>como operadores podemos leer textos y archivos.</b></li>
<li><b>Aceptación de las reglas</b>: clave pública, huella, versión y hora.</li>
<li><b>Moderación</b>: un registro de acciones como expulsiones, vetos y silenciamientos. Un veto también puede bloquear la dirección IP, que entonces se almacena. Por lo demás, el servidor no almacena direcciones IP; solo las procesa durante la conexión.</li>
</ul>
<h3>Voz</h3>
<p>La voz pasa por el servidor de pruebas y <b>no se graba</b>. En los canales estándar el operador podría técnicamente escuchar; en los canales cifrados de extremo a extremo, no.</p>
<h3>Durante cuánto tiempo</h3>
<ul>
<li>Los mensajes y archivos permanecen hasta que tú o un moderador los borréis o hasta que reiniciemos el servidor de pruebas. Al borrarlos se eliminan también las versiones anteriores.</li>
<li>Si abandonas el servidor, tu nombre mostrado, tus claves públicas y tus mensajes siguen almacenados. Los roles y las respuestas se borran de inmediato. El resto lo borramos si lo solicitas.</li>
<li>La prueba de tu aceptación se borra un año después de tu salida.</li>
<li>El registro de moderación y los vetos permanecen mientras exista el servidor de pruebas o hasta que se levante el veto.</li>
<li>Los datos borrados pueden permanecer en copias de seguridad hasta 7 días.</li>
</ul>
<h3>Quién más recibe datos</h3>
<ul>
<li>Los demás miembros ven tu nombre, tus roles y lo que escribes en los canales a los que tienen acceso.</li>
<li><b>KLIPY</b> (GIF): cuando buscas un GIF o tu app muestra uno, lo carga directamente de KLIPY. KLIPY ve tu dirección IP y tus términos de búsqueda.</li>
<li><b>Vista previa de enlaces</b>: la obtiene nuestro servidor, no tu app. El sitio enlazado no ve así tu dirección IP.</li>
<li><b>GitHub</b>: la app beta busca allí actualizaciones y las descarga. GitHub ve tu dirección IP.</li>
<li>El servidor de pruebas funciona en una máquina de un proveedor de alojamiento.</li>
</ul>
<h3>Base jurídica</h3>
<p>Tratamos los datos para ofrecerte el servidor de pruebas (art.&nbsp;6.1.b RGPD). La moderación, los vetos, las copias de seguridad y la prueba de aceptación se basan en nuestro interés legítimo en un funcionamiento seguro (art.&nbsp;6.1.f RGPD).</p>
<h2>Tus derechos</h2>
<p>Puedes solicitar acceso, rectificación, supresión, limitación y una copia de tus datos, y oponerte a su tratamiento. Escribe a <a href="mailto:tower@raumdock.org">tower@raumdock.org</a>. Para los datos del servidor de pruebas, indica tu nombre mostrado y la huella que aparece en la app para que podamos encontrarte. También puedes reclamar ante una autoridad de protección de datos.</p>
<h2>Contacto</h2>
<p>Responsable: ver <a href="/legal?lang=es">aviso legal</a>. Solicitudes a <a href="mailto:tower@raumdock.org">tower@raumdock.org</a>.</p>"#;

const PRIVACY_FR: &str = r#"<h1>Confidentialité</h1>
<p class="muted">subraum est conçu pour la minimisation des données.</p>
<p>Cette page concerne le site web, les conversations sans serveur à soi (mesh) et le serveur de test public de la bêta. Le serveur de test conserve plus de données que le mesh : voir <a href="/privacy?lang=fr#beta">Bêta et serveur de test public</a>.</p>
<h2>Site et mesh : ce qui n'arrive PAS</h2>
<ul>
<li><b>Aucun enregistrement audio/chat.</b> La voix et le texte sont pair-à-pair (DTLS-SRTP / DataChannel chiffré) et ne sont stockés nulle part.</li>
<li><b>Aucun compte</b>, pas de connexion, pas de suivi, pas de publicité, <b>pas de cookies de suivi</b>.</li>
<li>Le serveur d'intermédiation <b>ne voit jamais le contenu multimédia</b>.</li>
</ul>
<h2>Site et mesh : ce qui est traité</h2>
<ul>
<li><b>Signalisation</b> : pour se connecter, les apps échangent des données de connexion via le serveur (candidats SDP/ICE, nom affiché, association salle/session). Elles restent uniquement <b>en mémoire</b> et sont supprimées dès que la salle est vide (sous 24&nbsp;h au plus).</li>
<li><b>Intermédiation de session</b> : un code aléatoire + PIN à 6 chiffres sont conservés temporairement en mémoire (max 24&nbsp;h).</li>
<li><b>Métadonnées de connexion</b> : comme tout service internet, les adresses IP sont techniquement connues à la connexion ; elles ne sont pas journalisées durablement.</li>
<li><b>Relais TURN (repli uniquement)</b> : si aucune voie directe n'est possible, l'audio chiffré peut transiter par un relais, qui ne relaie que des <b>octets chiffrés</b>.</li>
<li><b>Taille du texte</b> : choisir une taille plus grande sur ce site dépose exactement un cookie, <code>subraum_ui</code>, qui ne contient que <code>md</code>, <code>lg</code> ou <code>xl</code>. Il expire au bout d'un an, n'est transmis à personne et n'identifie personne. Sans lui, la taille revient à la normale à la prochaine visite ; le zoom du navigateur (Ctrl&nbsp;+) fait la même chose sans aucun cookie.</li>
</ul>
<h2>Tiers</h2>
<p>Les installeurs sont distribués via GitHub Releases. L'app demande à GitHub s'il existe de nouvelles versions ; GitHub voit alors ton adresse IP. STUN/TURN peut utiliser des serveurs STUN publics pour la découverte NAT.</p>
<h2 id="beta">Bêta et serveur de test public</h2>
<p>L'app bêta se connecte à des serveurs qui conservent durablement les membres, les messages et les fichiers. Nous sommes responsables du serveur de test public <code>singularity.raumdock.org</code>. Pour tout autre serveur, c'est son exploitant.</p>
<h3>Ce que le serveur de test conserve</h3>
<ul>
<li><b>Adhésion</b> : nom affiché, clés publiques de ton app, date d'arrivée et de dernière visite, rôles, tes réponses aux questions d'arrivée et des réglages comme les blocages de chuchotement. Nous ne demandons ni ton vrai nom ni ton adresse e-mail.</li>
<li><b>Messages, réactions et fichiers</b>, y compris les versions antérieures des messages modifiés. Le stockage est chiffré, mais pas de bout en bout : <b>en tant qu'exploitants, nous pouvons lire les textes et les fichiers.</b></li>
<li><b>Acceptation des règles</b> : clé publique, empreinte, version et heure.</li>
<li><b>Modération</b> : un journal des actions comme les expulsions, les bannissements et les mises en sourdine. Un bannissement peut aussi bloquer l'adresse IP, qui est alors conservée. Sinon, le serveur ne conserve pas d'adresses IP ; il ne les traite que pendant la connexion.</li>
</ul>
<h3>Voix</h3>
<p>La voix passe par le serveur de test et <b>n'est pas enregistrée</b>. Dans les canaux standard, l'exploitant pourrait techniquement écouter ; dans les canaux chiffrés de bout en bout, non.</p>
<h3>Combien de temps</h3>
<ul>
<li>Les messages et fichiers restent jusqu'à ce que toi ou un modérateur les supprimiez ou que nous réinitialisions le serveur de test. La suppression efface aussi les versions antérieures.</li>
<li>Si tu quittes le serveur, ton nom affiché, tes clés publiques et tes messages restent conservés. Les rôles et les réponses sont supprimés immédiatement. Nous supprimons le reste sur demande.</li>
<li>La preuve de ton acceptation est supprimée un an après ton départ.</li>
<li>Le journal de modération et les bannissements restent tant que le serveur de test existe ou jusqu'à la levée du bannissement.</li>
<li>Des données supprimées peuvent rester jusqu'à 7 jours dans les sauvegardes.</li>
</ul>
<h3>Qui d'autre reçoit des données</h3>
<ul>
<li>Les autres membres voient ton nom, tes rôles et ce que tu écris dans les canaux auxquels ils ont accès.</li>
<li><b>KLIPY</b> (GIF) : quand tu cherches un GIF ou que ton app en affiche un, elle le charge directement chez KLIPY. KLIPY voit ton adresse IP et tes termes de recherche.</li>
<li><b>Aperçus de liens</b> : c'est notre serveur qui les récupère, pas ton app. Le site lié ne voit donc pas ton adresse IP.</li>
<li><b>GitHub</b> : l'app bêta y cherche les mises à jour et les télécharge. GitHub voit ton adresse IP.</li>
<li>Le serveur de test tourne sur une machine chez un hébergeur.</li>
</ul>
<h3>Base juridique</h3>
<p>Nous traitons ces données pour te fournir le serveur de test (art.&nbsp;6, par.&nbsp;1, point b) du RGPD). La modération, les bannissements, les sauvegardes et la preuve d'acceptation reposent sur notre intérêt légitime à un fonctionnement sûr (art.&nbsp;6, par.&nbsp;1, point f) du RGPD).</p>
<h2>Tes droits</h2>
<p>Tu peux demander l'accès, la rectification, l'effacement, la limitation et une copie de tes données, et t'opposer à leur traitement. Écris à <a href="mailto:tower@raumdock.org">tower@raumdock.org</a>. Pour les données du serveur de test, indique ton nom affiché et l'empreinte visible dans l'app afin que nous puissions te retrouver. Tu peux aussi déposer une plainte auprès d'une autorité de protection des données.</p>
<h2>Contact</h2>
<p>Responsable : voir les <a href="/legal?lang=fr">mentions légales</a>. Demandes à <a href="mailto:tower@raumdock.org">tower@raumdock.org</a>.</p>"#;

const LEGAL_EN: &str = r#"<h1>Legal notice</h1>
<p>subraum is a non-commercial community project (<a href="https://raumdock.org">raumdock.org</a>).</p>
<h2>Authors</h2>
<p>head87x &amp; justcallmedeimos</p>
<h2>Provider</h2>
<p><b>Responsible for the content:</b><br>JustCallMeDeimos, Torsten Ennenbach<br>c/o Online-Impressum.de #4910<br>Europaring 90<br>53757 Sankt Augustin<br>Germany</p>
<p>Email: <a href="mailto:tower@raumdock.org">tower@raumdock.org</a></p>
<h2>Liability</h2>
<p>The software is provided "as is", without warranty or liability (see the <a href="/license?lang=en">license</a>). The operators of linked external sites are responsible for their content.</p>"#;

const LEGAL_DE: &str = r#"<h1>Impressum / Rechtliches</h1>
<p>subraum ist ein nicht-kommerzielles Community-Projekt (<a href="https://raumdock.org">raumdock.org</a>).</p>
<h2>Autoren</h2>
<p>head87x &amp; justcallmedeimos</p>
<h2>Angaben gemäß §&nbsp;5 DDG</h2>
<p><b>Verantwortlich für den Inhalt:</b><br>JustCallMeDeimos, Torsten Ennenbach<br>c/o Online-Impressum.de #4910<br>Europaring 90<br>53757 Sankt Augustin<br>Deutschland</p>
<p>E-Mail: <a href="mailto:tower@raumdock.org">tower@raumdock.org</a></p>
<h2>Haftung</h2>
<p>Die Software wird „wie besehen", ohne Gewähr und ohne Haftung bereitgestellt (siehe <a href="/license?lang=de">Lizenz</a>). Für Inhalte verlinkter externer Seiten sind deren Betreiber verantwortlich.</p>"#;

const LEGAL_IT: &str = r#"<h1>Note legali</h1>
<p>subraum è un progetto di community non commerciale (<a href="https://raumdock.org">raumdock.org</a>).</p>
<h2>Autori</h2>
<p>head87x &amp; justcallmedeimos</p>
<h2>Fornitore</h2>
<p><b>Responsabile dei contenuti:</b><br>JustCallMeDeimos, Torsten Ennenbach<br>c/o Online-Impressum.de #4910<br>Europaring 90<br>53757 Sankt Augustin<br>Germania</p>
<p>E-mail: <a href="mailto:tower@raumdock.org">tower@raumdock.org</a></p>
<h2>Responsabilità</h2>
<p>Il software è fornito "così com'è", senza garanzie né responsabilità (vedi <a href="/license?lang=it">licenza</a>). I gestori dei siti esterni collegati sono responsabili dei loro contenuti.</p>"#;

const LEGAL_ES: &str = r#"<h1>Aviso legal</h1>
<p>subraum es un proyecto comunitario no comercial (<a href="https://raumdock.org">raumdock.org</a>).</p>
<h2>Autores</h2>
<p>head87x &amp; justcallmedeimos</p>
<h2>Proveedor</h2>
<p><b>Responsable del contenido:</b><br>JustCallMeDeimos, Torsten Ennenbach<br>c/o Online-Impressum.de #4910<br>Europaring 90<br>53757 Sankt Augustin<br>Alemania</p>
<p>Correo electrónico: <a href="mailto:tower@raumdock.org">tower@raumdock.org</a></p>
<h2>Responsabilidad</h2>
<p>El software se ofrece "tal cual", sin garantía ni responsabilidad (ver <a href="/license?lang=es">licencia</a>). Los operadores de los sitios externos enlazados son responsables de su contenido.</p>"#;

const LEGAL_FR: &str = r#"<h1>Mentions légales</h1>
<p>subraum est un projet communautaire non commercial (<a href="https://raumdock.org">raumdock.org</a>).</p>
<h2>Auteurs</h2>
<p>head87x &amp; justcallmedeimos</p>
<h2>Fournisseur</h2>
<p><b>Responsable du contenu:</b><br>JustCallMeDeimos, Torsten Ennenbach<br>c/o Online-Impressum.de #4910<br>Europaring 90<br>53757 Sankt Augustin<br>Allemagne</p>
<p>E-mail: <a href="mailto:tower@raumdock.org">tower@raumdock.org</a></p>
<h2>Responsabilité</h2>
<p>Le logiciel est fourni « en l'état », sans garantie ni responsabilité (voir la <a href="/license?lang=fr">licence</a>). Les exploitants des sites externes liés sont responsables de leur contenu.</p>"#;

#[cfg(test)]
mod tests {
    use super::*;

    // ── Language / display-size selection ────────────────────────────────────

    #[test]
    fn legal_pages_name_the_provider_and_the_test_server_in_every_language() {
        for l in Lang::all() {
            let (_, imprint) = legal(l);
            for part in ["Torsten Ennenbach", "Europaring 90", "53757 Sankt Augustin", "mailto:tower@raumdock.org"] {
                assert!(imprint.contains(part), "{}: imprint lacks {part}", l.code());
            }
            assert!(!imprint.contains("TODO"), "{}", l.code());
            let (_, policy) = privacy(l);
            for part in ["id=\"beta\"", "#beta\">", "singularity.raumdock.org", "KLIPY", "mailto:tower@raumdock.org"] {
                assert!(policy.contains(part), "{}: privacy lacks {part}", l.code());
            }
            assert_eq!(policy.matches("<li>").count(), policy.matches("</li>").count(), "{}", l.code());
        }
    }

    #[test]
    fn lang_codes_round_trip_and_are_distinct() {
        let codes: Vec<&str> = Lang::all().iter().map(|l| l.code()).collect();
        assert_eq!(codes, ["en", "de", "it", "es", "fr"]);
        for l in Lang::all() {
            assert_eq!(Lang::parse(l.code()), Some(l));
        }
    }

    #[test]
    fn lang_parse_takes_the_primary_subtag_case_insensitively() {
        assert_eq!(Lang::parse("de-DE"), Some(Lang::De));
        assert_eq!(Lang::parse("  FR_ca "), Some(Lang::Fr));
        assert_eq!(Lang::parse("ES"), Some(Lang::Es));
        assert_eq!(Lang::parse("it-IT;q=0.9"), Some(Lang::It));
        assert_eq!(Lang::parse("xx"), None);
        assert_eq!(Lang::parse("d"), None, "one char cannot name a language");
        assert_eq!(Lang::parse(""), None);
    }

    #[test]
    fn query_lang_beats_accept_language() {
        assert_eq!(Lang::detect(Some("de"), Some("fr")), Lang::De);
        assert_eq!(Lang::detect(Some("it-CH"), Some("de-DE,de;q=0.9")), Lang::It);
    }

    #[test]
    fn unknown_query_lang_falls_through_to_accept_language() {
        assert_eq!(Lang::detect(Some("xx"), Some("es")), Lang::Es);
        assert_eq!(Lang::detect(Some(""), Some("fr")), Lang::Fr);
    }

    #[test]
    fn accept_language_uses_the_first_supported_tag_in_order() {
        // Order in the header is the client's preference order; q-values are
        // not re-sorted (browsers already emit the list sorted).
        assert_eq!(Lang::detect(None, Some("fr-CH, fr;q=0.9, en;q=0.8")), Lang::Fr);
        assert_eq!(Lang::detect(None, Some("xx, zz;q=0.9, it;q=0.5")), Lang::It);
        assert_eq!(Lang::detect(None, Some("de-DE")), Lang::De);
        assert_eq!(Lang::detect(None, Some("*")), Lang::En);
        assert_eq!(Lang::detect(None, Some("")), Lang::En);
    }

    #[test]
    fn no_hint_at_all_means_english() {
        assert_eq!(Lang::detect(None, None), Lang::En);
        assert_eq!(Lang::detect(Some("klingon"), Some("tlh")), Lang::En);
    }

    #[test]
    fn ui_codes_round_trip_and_detect_prefers_query_over_cookie() {
        let codes: Vec<&str> = Ui::all().iter().map(|u| u.code()).collect();
        assert_eq!(codes, ["md", "lg", "xl"]);
        for u in Ui::all() {
            assert_eq!(Ui::parse(u.code()), Some(u));
        }
        assert_eq!(Ui::parse(" xl "), Some(Ui::Larger));
        assert_eq!(Ui::parse("XL"), None, "size codes are lowercase only");
        assert_eq!(Ui::detect(Some("lg"), Some("xl")), Ui::Large);
        assert_eq!(Ui::detect(Some("bogus"), Some("xl")), Ui::Larger, "bad query falls back to cookie");
        assert_eq!(Ui::detect(None, Some("lg")), Ui::Large);
        assert_eq!(Ui::detect(None, Some("junk")), Ui::Normal);
        assert_eq!(Ui::detect(None, None), Ui::Normal);
    }

    // ── Every language carries every string ──────────────────────────────────

    #[test]
    fn meta_desc_is_a_safe_single_line_in_every_language() {
        let mut seen = std::collections::HashSet::new();
        for l in Lang::all() {
            let d = meta_desc(l);
            assert!(!d.is_empty(), "{}", l.code());
            assert!(!d.contains('"') && !d.contains('<') && !d.contains('\n'), "{}: {d}", l.code());
            assert!(seen.insert(d), "{} reuses another description", l.code());
        }
    }

    #[test]
    fn nav_has_four_non_empty_labels_per_language() {
        for l in Lang::all() {
            for label in nav(l) {
                assert!(!label.trim().is_empty(), "{}", l.code());
            }
        }
    }

    #[test]
    fn ui_aria_and_titles_are_set_for_every_language_and_size() {
        for l in Lang::all() {
            assert!(!ui_aria(l).is_empty());
            let titles: Vec<&str> = Ui::all().iter().map(|u| ui_title(l, *u)).collect();
            assert!(titles.iter().all(|t| !t.is_empty()));
            assert_ne!(titles[0], titles[1]);
            assert_ne!(titles[1], titles[2]);
        }
    }

    #[test]
    fn home_renders_every_language_with_shared_structure() {
        for l in Lang::all() {
            let (title, body) = home(l, "https://x.test", 6);
            assert!(!title.is_empty());
            // The structure every language must carry.
            assert!(body.contains("<h1>subraum</h1>"), "{}", l.code());
            assert!(body.contains(STORE_URL), "{}", l.code());
            assert!(body.contains(GITHUB_URL) && body.contains(FLEET_URL) && body.contains(RAUMDOCK_URL));
            assert!(body.contains("https://x.test/get"), "{}: downloads link uses base", l.code());
            assert!(body.contains(&format!("/privacy?lang={}", l.code())), "{}", l.code());
            assert_eq!(body.matches("<figure class=\"diagram\">").count(), 2, "{}: mesh and server schematic", l.code());
            assert!(body.contains("href=\"#status\"") && body.contains("id=\"status\"") && body.contains("id=\"target\""), "{}", l.code());
            assert_eq!(body.matches("class=\"st\"").count(), ROAD_STATE.len(), "{}: one state per status row", l.code());
            assert_eq!(body.matches("<li>").count(), 9, "{}: three steps to talk, six to install a server", l.code());
            assert!(body.contains("id=\"server\"") && body.contains("docker compose up -d --build"), "{}: the installation guide", l.code());
            assert_eq!(body.matches("<pre class=\"cmd\">").count(), 6, "{}: one command block per installation step", l.code());
            assert_eq!(body.matches("class=\"v yes\"").count(), 3, "{}: three visible spec rows", l.code());
            assert_eq!(body.matches("class=\"v no\"").count(), 3, "{}: three never-seen spec rows", l.code());
            assert_eq!(body.matches("<figure class=\"shot\">").count(), 6, "{}", l.code());
            assert_eq!(body.matches("<div class=\"shots\">").count(), 2, "{}: the mesh and the server mode apart", l.code());
            assert!(!body.contains('{'), "{}: unexpanded placeholder", l.code());
        }
    }

    #[test]
    fn home_pages_differ_between_languages() {
        let bodies: Vec<String> = Lang::all().iter().map(|l| home(*l, "b", 0).1).collect();
        for i in 0..bodies.len() {
            for j in (i + 1)..bodies.len() {
                assert_ne!(bodies[i], bodies[j], "two languages render identical pages");
            }
        }
    }

    #[test]
    fn home_without_screenshots_has_no_gallery_section() {
        let (_, body) = home(Lang::En, "b", 0);
        assert!(!body.contains("class=\"shots\""));
        assert!(!body.contains("<figure class=\"shot\">"));
        assert!(body.contains("<figure"), "the topology schematic figure stays");
    }

    #[test]
    fn screenshots_are_capped_at_the_caption_count_and_relative() {
        assert_eq!(screenshots(Lang::De, 0), "");
        let two = screenshots(Lang::De, 2);
        assert_eq!(two.matches("<figure").count(), 2);
        assert!(two.contains("src=\"/assets/shot/1\"") && two.contains("src=\"/assets/shot/2\""));
        assert!(!two.contains("/assets/shot/3"));
        let many = screenshots(Lang::En, 50);
        assert_eq!(many.matches("<figure").count(), 6, "only six captions exist");
        assert_eq!(screenshots(Lang::En, 3).matches("<h3>").count(), 1, "no heading over an empty group");
        for l in Lang::all() {
            let s = screenshots(l, 6);
            assert!(s.contains("loading=\"lazy\""));
            assert!(!s.contains("alt=\"\""), "{}: empty caption", l.code());
        }
    }

    #[test]
    fn switcher_links_every_language_and_size_and_marks_the_current_ones() {
        let s = switcher("/get", Lang::De, Ui::Large);
        for l in Lang::all() {
            assert!(s.contains(&format!("href=\"/get?lang={}&amp;ui=lg\"", l.code())), "{}", l.code());
        }
        assert!(s.contains("href=\"/get?lang=de&amp;ui=lg\" class=\"on\">DE</a>"));
        assert_eq!(s.matches(" class=\"on\"").count(), 1, "exactly one language is current");
        for u in Ui::all() {
            assert!(s.contains(&format!("href=\"/get?lang=de&amp;ui={}\"", u.code())));
        }
        assert!(s.contains("class=\"lg on\""));
        assert!(!s.contains("class=\"md on\"") && !s.contains("class=\"xl on\""));
        assert!(s.contains(&format!("aria-label=\"{}\"", ui_aria(Lang::De))));
    }

    #[test]
    fn static_documents_exist_in_every_language_and_are_wrapped() {
        for l in Lang::all() {
            for (what, (title, body)) in [("privacy", privacy(l)), ("legal", legal(l)), ("license", license(l))] {
                assert!(!title.is_empty(), "{what} {}", l.code());
                assert!(body.starts_with("<section class=\"sec hero\"><div class=\"prose\">"), "{what} {}", l.code());
                assert!(body.ends_with("</div></section>"), "{what} {}", l.code());
                assert!(body.contains("<h1>"), "{what} {}", l.code());
            }
            let (_, lic) = license(l);
            assert!(lic.contains("PolyForm Noncommercial License 1.0.0"));
            assert!(lic.contains("commercialusage@raumdock.org"));
            assert!(lic.contains(&format!("{GITHUB_URL}/blob/main/LICENSE")));
        }
    }

    #[test]
    fn doc_wraps_the_body_verbatim() {
        assert_eq!(doc("<p>x</p>"), "<section class=\"sec hero\"><div class=\"prose\"><p>x</p></div></section>");
    }

    #[test]
    fn landing_leads_with_the_code_and_links_both_install_paths() {
        for l in Lang::all() {
            let html = landing(l, "https://x.test", "abcd2345");
            assert!(html.contains("<p class=\"code\">abcd2345</p>"), "{}", l.code());
            assert!(html.contains(STORE_URL));
            assert!(html.contains("href=\"https://x.test/download/\""));
            assert_eq!(html.matches("<li>").count(), 2, "{}: two steps", l.code());
            assert!(!html.contains('{'), "{}: unexpanded placeholder", l.code());
        }
        // The code is inserted as given: callers escape it (main.rs does).
        assert!(landing(Lang::En, "b", "&lt;x&gt;").contains("<p class=\"code\">&lt;x&gt;</p>"));
    }

    // ── Download page ────────────────────────────────────────────────────────

    fn art(platform: &str, file: &str, size: u64) -> Artifact {
        Artifact { platform: platform.into(), arch: "x64".into(), file: file.into(), size, sha256: "ab".repeat(32) }
    }

    #[test]
    fn downloads_without_artifacts_shows_the_empty_notice_only() {
        for l in Lang::all() {
            let (title, body) = downloads(l, "https://x.test", None, &[]);
            assert!(!title.is_empty());
            assert!(body.contains("<b>n/a</b>"), "{}: version unknown", l.code());
            assert!(body.contains(STORE_URL));
            assert!(!body.contains("class=\"arts\""), "{}", l.code());
            assert!(body.contains(dl_text(l).none), "{}", l.code());
        }
    }

    #[test]
    fn downloads_groups_artifacts_by_platform_in_fixed_order() {
        let arts = [
            art("android", "subraum.apk", 5 * 1_048_576),
            art("windows", "subraum.exe", 10973184),
            art("streamdeck", "subraum.streamDeckPlugin", 2048),
            art("linux", "subraum.deb", 1_048_576),
            art("macos", "subraum.dmg", 3_000_000),
            art("ios", "nope.ipa", 1), // unknown platform: never listed
        ];
        let (_, body) = downloads(Lang::En, "https://x.test", Some("0.4.0"), &arts);
        assert!(body.contains("<b>v0.4.0</b>"));
        let pos = |s: &str| body.find(s).unwrap_or_else(|| panic!("missing {s}"));
        assert!(pos("subraum.exe") < pos("subraum.deb"));
        assert!(pos("subraum.deb") < pos("subraum.dmg"));
        assert!(pos("subraum.dmg") < pos("subraum.apk"));
        assert!(pos("subraum.apk") < pos("subraum.streamDeckPlugin"));
        assert!(!body.contains("nope.ipa"));
        assert!(body.contains("href=\"https://x.test/download/subraum.exe\""));
        assert!(body.contains("10.5 MB · x64"));
        assert!(body.contains("2 KB · x64"));
        assert!(body.contains(&"ab".repeat(32)));
        assert_eq!(body.matches("<section class=\"sec\">").count(), 5);
    }

    #[test]
    fn downloads_escapes_manifest_values() {
        let mut a = art("windows", "evil<script>.exe", 1);
        a.arch = "x\"64".into();
        a.sha256 = "<sha>".into();
        let (_, body) = downloads(Lang::En, "b", Some("1<2"), &[a]);
        assert!(body.contains("evil&lt;script&gt;.exe"));
        assert!(!body.contains("<script>"));
        assert!(body.contains("x&quot;64"));
        assert!(body.contains("&lt;sha&gt;"));
        assert!(body.contains("<b>v1&lt;2</b>"));
    }

    #[test]
    fn dl_section_is_empty_when_no_artifact_matches_the_platform() {
        let arts = [art("linux", "a.deb", 1)];
        assert_eq!(dl_section("b", "Windows", "note", "SHA-256:", "windows", &arts), "");
        let s = dl_section("b", "Linux", "note", "SHA-256:", "linux", &arts);
        assert!(s.contains("<p class=\"eyebrow\">Linux</p>"));
        assert!(s.contains("SHA-256: "));
        assert_eq!(s.matches("<li>").count(), 1);
    }

    #[test]
    fn dl_text_is_complete_for_every_language() {
        for l in Lang::all() {
            let t = dl_text(l);
            for (name, s) in [
                ("title", t.title), ("intro", t.intro), ("store_btn", t.store_btn), ("store_note", t.store_note),
                ("win", t.win), ("win_note", t.win_note), ("linux", t.linux), ("linux_note", t.linux_note),
                ("android", t.android), ("android_note", t.android_note), ("macos", t.macos), ("macos_note", t.macos_note),
                ("deck", t.deck), ("deck_note", t.deck_note), ("verify", t.verify), ("none", t.none),
            ] {
                assert!(!s.trim().is_empty(), "{}: {name} empty", l.code());
            }
        }
    }

    #[test]
    fn human_size_switches_units_at_one_mebibyte() {
        assert_eq!(human_size(10973184), "10.5 MB");
        assert_eq!(human_size(1_048_576), "1.0 MB");
        assert_eq!(human_size(1_048_575), "1024 KB");
        assert_eq!(human_size(2048), "2 KB");
        assert_eq!(human_size(1536), "2 KB", "rounds, does not truncate");
        assert_eq!(human_size(0), "0 KB");
    }

    #[test]
    fn esc_neutralises_markup_and_quotes() {
        assert_eq!(esc(r#"<a href="x">&</a>"#), "&lt;a href=&quot;x&quot;&gt;&amp;&lt;/a&gt;");
        assert_eq!(esc("plain"), "plain");
    }

    #[test]
    fn store_badge_links_the_store_with_the_label() {
        let b = store_badge("Get it");
        assert!(b.starts_with(&format!("<a class=\"dl store\" href=\"{STORE_URL}\">")));
        assert!(b.ends_with("Get it</a>"));
        assert!(b.contains("<svg"));
    }

    #[test]
    fn credits_name_the_testers_in_every_language() {
        for l in Lang::all() {
            let c = credits(l);
            assert!(c.contains("twitch.tv/JustCallMeDeimos"));
            assert!(c.contains("xhead87x"));
            assert!(!c.contains('{'));
        }
    }
}
