//! Headless driver for the Singularity client core, used by `e2e/singularity.sh`
//! and for poking a real deployment. Each run prints exactly one JSON line to
//! stdout (public data only: never keys or the passphrase) and exits 0 on
//! success, 1 on failure (message on stderr), 2 on bad usage.

use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};

use singularity_client::conn::ConnectError;
use singularity_client::keystore::MemKeystore;
use singularity_client::manager::{ClientEvent, ConnState, Manager, ServerView, SgError, TrustSpec, WhisperList};
use singularity_client::voice::{VoiceEvent, VoiceIo};
use singularity_protocol::{Access, AccessTarget, ChannelKind, ClientMsg, QuestionDraft, RulesAsk, ServerMsg, Snapshot};

const USAGE: &str = "\
usage: sg-smoke --dir <vault dir> [--pass <passphrase>] <command> [options]

The passphrase comes from --pass, or from the environment variable SG_PASS
when --pass is absent. The vault is created on first use, otherwise unlocked.

commands:
  join            --url <wss://host:port/ws> [--fp <sha256 hex>] --invite <code> --name <name>
                  without --fp the certificate is validated against the web PKI;
                  a self-signed server then fails with \"untrusted certificate\"
                  and the observed fingerprint is printed to stderr
  claim           --code <owner code>
  create-category --name <name>
  create-channel  --category <category name> --kind voice|text|forum --name <name>
                  [--only-roles <role>[,<role>…]] [--only-users <member>[,<member>…]]
                  with one of the two the channel is created visible only to
                  the holders of those roles and to those members (an empty
                  value: to nobody but who manages channels); without them
                  it is seen like its category
  set-access      --channel <channel name> | --category <category name>
                  --to everyone|inherit|only [--only-roles …] [--only-users …]
                  who sees it: everyone, like its category (a channel only),
                  or only the roles and members named
  get-access      --channel <channel name> | --category <category name>
                  print {target,access} (only for who manages channels)
  set-e2e         --channel <voice channel name> --on true|false
                  switch the channel's voice end-to-end encryption
  say             --channel <text or voice channel name> --text <text> [--reply <message id>] [--file <path>]
                  write a message (the server can read it), with --reply as an
                  answer to a message of that channel, with --file with that
                  file attached (uploaded first); prints the stored
                  message {origin,id,channel_id,seq,author,at,edited_at,text,reply,
                  files,previews,gif,reactions,mentions}; mentions is what the
                  server honoured of the role and everyone mentions in the text
                  (a member is mentioned as <@user-id>, a role as <@&role-id>,
                  everyone as <@everyone>)
  fetch           --channel <name> --file <file id> --out <path>
                  download a file of a message; prints {\"bytes\":n}
  search          --query <text> [--channel <name>]
                  print {messages,more}: the messages I may read that contain
                  the text, newest first
                  For say, fetch, search, history, edit, unsay, react,
                  unreact, react-remove, mentions-read and viewers a channel may be given
                  as id:<channel id> instead of its name: that asks the
                  server about a channel my snapshot does not show
  history         --channel <name> [--limit <n>]
                  print {messages,more}: the newest messages, oldest first,
                  each with its reactions ([{emoji,users}], users as ids) and
                  the honoured mentions ({everyone,roles})
  edit            --channel <name> --id <message id> --text <text>
  unsay           --channel <name> --id <message id>
                  delete a message; both print {\"ok\":true}
  react           --channel <name> --id <message id> --emoji <emoji>
  unreact         --channel <name> --id <message id> --emoji <emoji>
                  add my reaction to a message or take it back; both print
                  {\"ok\":true} (also when nothing changed)
  react-remove    --channel <name> --id <message id> --emoji <emoji>
                  as a moderator: remove that reaction of the members below
                  me from a message; prints {\"ok\":true}
  set-roles       --member <member> --roles <role>[,<role>…]
                  give the member exactly these roles (a role by name or
                  id, an empty value: none but \"member\"); prints {\"ok\":true}
  create-role     --name <name> [--perms <bits>] [--rank <n>]
                  create a role (default: no rights, rank 0); prints {\"id\":…}
  mark-role       --role <role> --on | --off
                  whether members may give themselves this role (a role by
                  name or id); prints {\"ok\":true}
  questions       print {rev,questions,chosen}: the server's questions and
                  the ids of my answers
  set-questions   --file <path> [--rev <n>]
                  replace all questions with the JSON array in the file:
                  [{\"id\":null,\"title\",\"hint\",\"multi\",\"at_join\",
                  \"answers\":[{\"id\":null,\"title\",\"hint\",\"roles\":[<role id>]}]}]
                  (id null or left out: a new one). Without --rev the current
                  revision is asked for first. Prints {\"ok\":true}
  set-answers     --answer <answer id>[,<answer id>…] [--answer …]
                  my whole choice (an empty value: none); prints {\"ok\":true}
  rules           print {welcome,rules,mine}: the welcome text, the rules in
                  force (null without any) and my consents
  accept-rules    [--version <n>]
                  agree to the rules; without --version to the ones in force.
                  Prints {\"ok\":true}
  publish-rules   --file <path> [--ask-days <n>]
                  publish the text of the file as the new rules; with
                  --ask-days every member must consent within n days (0: at
                  once), else only new members; prints {\"ok\":true}
  onboarding      print {welcome,start_channel,pending_days,versions,accepted,
                  waiting,members}: the admission settings and counts (for who
                  manages the admission; start_channel as stored, null: Standard)
  set-onboarding  [--welcome <text>] [--start <channel name>] [--days <n>]
                  change the admission settings; what is not given stays as
                  it is (asked for first). --start \"\" is the default start
                  channel. Prints {\"ok\":true}
  consents        --user <user id> | --fp <fingerprint>
                  print {fingerprint,consents}: the proof of consent of a
                  member, or of a key by its fingerprint (\"XXXX XXXX XXXX
                  XXXX XXXX\", former members too)
  watch           --secs <S>
                  stay connected for S seconds and print {events:[…]}: every
                  message the server sent me in that time, as it came
  mentions        print {mentions:[{channel,channel_id,direct,broad}]}: my
                  unread mentions per channel as the snapshot has them
                  (direct: by name; broad: through a role or everyone)
  mentions-read   --channel <name> --upto <sequence number>
                  tell the server I read the channel up to that message;
                  prints what is left, {channel_id,direct,broad}
  viewers         --channel <channel name>
                  print {channel_id,users,names}: who sees the channel (ids
                  sorted; names from my snapshot, in the same order)
  snapshot        print the snapshot of the single server in the vault, with
                  pending (whether I wait for my admission) and
                  start_channel (its name, null without one) added; join and
                  the commands that print the snapshot do the same
  leave           leave the single server in the vault (removes this member on the
                  server and the vault entry); prints {\"left\":\"<server_id>\"}
  voice           --channel <voice channel name> --secs <S>
                  [--send channel | direct:<name>[,<name>…] | announce:<channel>[,…] | circle]
                  [--send-after <s>] [--commander true] [--appoint <name>[,<name>…]]
                  [--block <name>] [--unblock <name>] [--echo true]
                  a headless member in a voice channel for S seconds, with the
                  real voice core but no audio device. --send transmits a frame
                  every 20 ms from --send-after (default 4) to one second
                  before the end: into the channel, to a whisper list of
                  persons or of channels (slot 1), or to the command circle.
                  --commander takes the commander status of the channel,
                  --appoint makes other members (already in voice) commanders,
                  --block / --unblock sets my block of that member's direct
                  whisper. --echo whispers every frame I hear back to its
                  speaker two seconds later (real audio: the speaker hears
                  itself). A member is named by display name or, when that
                  is not unique, as fp:<fingerprint prefix>. Members and
                  channels named here are waited for up to 15 s. Prints {name,channel,udp,sent,heard,whispers,
                  key_missing,targets,commander,left}: heard = frames played
                  per speaker name, whispers = who whispered to me and how,
                  targets = per slot everyone my whisper reached at some
                  point of the run (released) and everyone who was held
                  back (with the reason)
  status          print {server_id,server_name,conn,members,categories,channels,
                  has_owner,saved,channel_e2e,voice}; exit 0 only when the server
                  is Online (channel_e2e: [{name,e2e}] per voice channel; voice:
                  who is in which voice channel)

Prints one JSON line on stdout. Exit codes: 0 ok, 1 failure, 2 usage.";

const ONLINE_WAIT: Duration = Duration::from_secs(15);
const SETTLE_WAIT: Duration = Duration::from_secs(5);

enum Failure {
    Usage(String),
    Run(String),
}

impl<E: std::fmt::Display> From<E> for Failure {
    fn from(e: E) -> Failure {
        Failure::Run(e.to_string())
    }
}

fn usage<T>(msg: impl Into<String>) -> Result<T, Failure> {
    Err(Failure::Usage(msg.into()))
}

fn run_err<T>(msg: impl Into<String>) -> Result<T, Failure> {
    Err(Failure::Run(msg.into()))
}

struct Args {
    dir: PathBuf,
    pass: String,
    cmd: String,
    opts: Vec<(String, String)>,
}

impl Args {
    fn opt(&self, name: &str) -> Option<&str> {
        self.opts.iter().find(|(k, _)| k == name).map(|(_, v)| v.as_str())
    }

    /// Every value of an option that may be given more than once.
    fn all<'a>(&'a self, name: &'a str) -> impl Iterator<Item = &'a str> {
        self.opts.iter().filter(move |(k, _)| k == name).map(|(_, v)| v.as_str())
    }

    fn need(&self, name: &str) -> Result<&str, Failure> {
        match self.opt(name) {
            Some(v) => Ok(v),
            None => usage(format!("{} needs --{name}", self.cmd)),
        }
    }
}

fn allowed(cmd: &str) -> Option<&'static [&'static str]> {
    Some(match cmd {
        "join" => &["url", "fp", "invite", "name"],
        "claim" => &["code"],
        "create-category" => &["name"],
        "create-channel" => &["category", "kind", "name", "only-roles", "only-users"],
        "set-access" => &["channel", "category", "to", "only-roles", "only-users"],
        "get-access" => &["channel", "category"],
        "set-e2e" => &["channel", "on"],
        "voice" => &["channel", "secs", "send", "send-after", "commander", "appoint", "block", "unblock", "echo"],
        "say" => &["channel", "text", "reply", "file"],
        "fetch" => &["channel", "file", "out"],
        "search" => &["query", "channel"],
        "history" => &["channel", "limit"],
        "edit" => &["channel", "id", "text"],
        "unsay" => &["channel", "id"],
        "react" | "unreact" | "react-remove" => &["channel", "id", "emoji"],
        "set-roles" => &["member", "roles"],
        "watch" => &["secs"],
        "create-role" => &["name", "perms", "rank"],
        "mark-role" => &["role", "on", "off"],
        "questions" => &[],
        "set-questions" => &["file", "rev"],
        "set-answers" => &["answer"],
        "rules" => &[],
        "accept-rules" => &["version"],
        "publish-rules" => &["file", "ask-days"],
        "consents" => &["user", "fp"],
        "onboarding" => &[],
        "set-onboarding" => &["welcome", "start", "days"],
        "mentions" => &[],
        "mentions-read" => &["channel", "upto"],
        "viewers" => &["channel"],
        "snapshot" | "status" | "leave" => &[],
        _ => return None,
    })
}

fn parse(argv: Vec<String>) -> Result<Args, Failure> {
    let (mut dir, mut pass, mut cmd) = (None, None, None);
    let mut opts: Vec<(String, String)> = Vec::new();
    let mut it = argv.into_iter();
    while let Some(a) = it.next() {
        if let Some(name) = a.strip_prefix("--") {
            // `mark-role --on` and `--off` are the only options without a value.
            let flag = cmd.as_deref() == Some("mark-role") && matches!(name, "on" | "off");
            let value = if flag { Some(String::new()) } else { it.next() };
            let Some(value) = value else { return usage(format!("--{name} needs a value")) };
            match name {
                "dir" => dir = Some(value),
                "pass" => pass = Some(value),
                _ if name != "answer" && opts.iter().any(|(k, _)| k == name) => return usage(format!("--{name} given twice")),
                _ => opts.push((name.to_string(), value)),
            }
        } else if cmd.is_none() {
            cmd = Some(a);
        } else {
            return usage(format!("unexpected argument {a:?}"));
        }
    }
    let Some(cmd) = cmd else { return usage("no command given") };
    let Some(keys) = allowed(&cmd) else { return usage(format!("unknown command {cmd:?}")) };
    if let Some((k, _)) = opts.iter().find(|(k, _)| !keys.contains(&k.as_str())) {
        return usage(format!("unknown option --{k} for {cmd}"));
    }
    let Some(dir) = dir else { return usage("--dir is required") };
    let pass = match pass.or_else(|| std::env::var("SG_PASS").ok()).filter(|p| !p.is_empty()) {
        Some(p) => p,
        None => return usage("a passphrase is required: --pass or SG_PASS"),
    };
    Ok(Args { dir: dir.into(), pass, cmd, opts })
}

/// Polls the single server's view until `ok` holds; returns the matching view.
async fn wait_view(m: &Manager, within: Duration, what: &str, ok: impl Fn(&ServerView) -> bool) -> Result<ServerView, Failure> {
    let end = Instant::now() + within;
    loop {
        let views = m.state();
        match views.as_slice() {
            [] => return run_err("the vault holds no server (join first)"),
            [v] => {
                if ok(v) {
                    return Ok(v.clone());
                }
                if let ConnState::Stopped { code } = &v.conn {
                    return run_err(format!("connection stopped: {code}"));
                }
                if let ConnState::CertChanged { expected, presented } = &v.conn {
                    return run_err(format!("certificate changed (expected {expected}, presented {presented})"));
                }
            }
            _ => return run_err("the vault holds more than one server"),
        }
        if Instant::now() >= end {
            return run_err(format!("timed out after {} s waiting for {what}", within.as_secs()));
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
}

fn online(v: &ServerView) -> bool {
    matches!(v.conn, ConnState::Online) && v.snapshot.is_some()
}

fn snap(v: &ServerView) -> &Snapshot {
    v.snapshot.as_ref().expect("online views carry a snapshot")
}

async fn send(m: &Manager, server_id: &str, msg: ClientMsg) -> Result<(), Failure> {
    match m.request(server_id, msg).await {
        Ok(ServerMsg::Ok { .. }) => Ok(()),
        Ok(other) => run_err(format!("unexpected reply: {other:?}")),
        Err(SgError::Server { code, text }) => run_err(format!("server refused: {code} ({text})")),
        Err(e) => Err(e.into()),
    }
}

fn print_json<T: serde::Serialize>(v: &T) -> Result<(), Failure> {
    println!("{}", serde_json::to_string(v)?);
    Ok(())
}

/// The snapshot as `snapshot` prints it: its own fields in their order, and
/// behind them what a script would otherwise have to dig out.
#[derive(serde::Serialize)]
struct SnapshotOut<'a> {
    #[serde(flatten)]
    snapshot: &'a Snapshot,
    /// I wait for my admission.
    pending: bool,
    /// The name of the start channel.
    start_channel: Option<&'a str>,
}

impl<'a> SnapshotOut<'a> {
    fn of(s: &'a Snapshot) -> SnapshotOut<'a> {
        let start = s.onboarding.start_channel.as_ref();
        SnapshotOut {
            snapshot: s,
            pending: s.members.iter().any(|x| x.user_id == s.me && x.pending),
            start_channel: s.channels.iter().find(|c| Some(&c.id) == start).map(|c| c.name.as_str()),
        }
    }
}

/// What `voice --send` transmits to.
enum SendTo {
    Channel,
    Direct(Vec<String>),
    Announce(Vec<String>),
    Circle,
}

fn parse_send(v: &str) -> Result<SendTo, Failure> {
    let names = |s: &str| -> Vec<String> { s.split(',').map(str::trim).filter(|x| !x.is_empty()).map(str::to_string).collect() };
    match v.split_once(':') {
        None if v == "channel" => Ok(SendTo::Channel),
        None if v == "circle" => Ok(SendTo::Circle),
        Some(("direct", rest)) if !names(rest).is_empty() => Ok(SendTo::Direct(names(rest))),
        Some(("announce", rest)) if !names(rest).is_empty() => Ok(SendTo::Announce(names(rest))),
        _ => usage(format!("--send must be channel, direct:<names>, announce:<channels> or circle, not {v:?}")),
    }
}

const NAME_WAIT: Duration = Duration::from_secs(15);
/// The whisper list `voice --send direct:/announce:` uses.
const SMOKE_SLOT: u8 = 1;
/// The whisper list `--echo` answers on.
const ECHO_SLOT: u8 = 2;
const ECHO_DELAY: Duration = Duration::from_secs(2);
const CIRCLE_SLOT: u8 = 9;

/// The fingerprint of a snapshot member, as the app shows it.
fn fingerprint_of(x: &singularity_protocol::Member) -> Option<String> {
    use base64::Engine;
    let b64 = base64::engine::general_purpose::STANDARD;
    Some(singularity_protocol::member_fingerprint(&b64.decode(&x.sign_pub).ok()?, &b64.decode(&x.kem_pub).ok()?))
}

/// The whisper setup of a voice run: every person of a list is pinned to
/// the fingerprint it showed when it was first chosen, and lists and pins
/// are handed over together.
#[derive(Default)]
struct Setup {
    rev: u64,
    pins: std::collections::HashMap<String, String>,
}

impl Setup {
    async fn apply(&mut self, m: &Manager, sid: &str, lists: Vec<WhisperList>) -> Result<(), SgError> {
        let state = m.state();
        let snapshot = state.iter().find(|v| v.server_id == sid).and_then(|v| v.snapshot.as_ref());
        for user in lists.iter().flat_map(|l| &l.users) {
            if !self.pins.contains_key(user) {
                // Without a fingerprint: one that matches nobody.
                let fp = snapshot.and_then(|s| s.members.iter().find(|x| &x.user_id == user)).and_then(fingerprint_of).unwrap_or_else(|| "00".into());
                self.pins.insert(user.clone(), fp);
            }
        }
        let expected = lists.iter().flat_map(|l| &l.users).filter_map(|u| self.pins.get(u).map(|fp| (u.clone(), fp.clone()))).collect();
        self.rev += 1;
        m.voice_set_trust(sid, TrustSpec { rev: self.rev, lists, expected }).await.map(|_| ())
    }
}

/// Which members `who` selects. `fp:<hex>` selects by fingerprint (a
/// prefix, spaces and case ignored); anything else is a display name.
fn members_matching(s: &Snapshot, who: &str) -> Vec<String> {
    match who.strip_prefix("fp:") {
        Some(hex) => {
            let want: String = hex.chars().filter(|c| !c.is_whitespace()).collect::<String>().to_uppercase();
            s.members.iter().filter(|x| !want.is_empty() && fingerprint_of(x).is_some_and(|f| f.replace(' ', "").starts_with(&want))).map(|x| x.user_id.clone()).collect()
        }
        None => s.members.iter().filter(|x| x.name == who).map(|x| x.user_id.clone()).collect(),
    }
}

/// A display name does not identify a member: two members may carry the
/// same one. A selector that matches more than one member is refused, with
/// the fingerprints to choose from.
async fn member_id(m: &Manager, who: &str) -> Result<String, Failure> {
    let v = wait_view(m, NAME_WAIT, &format!("member {who:?}"), |v| v.snapshot.as_ref().is_some_and(|s| !members_matching(s, who).is_empty())).await?;
    let s = snap(&v);
    let ids = members_matching(s, who);
    if ids.len() > 1 {
        let fps: Vec<String> = s.members.iter().filter(|x| ids.contains(&x.user_id)).map(|x| fingerprint_of(x).unwrap_or_else(|| "?".into())).collect();
        return Err(Failure::Run(format!("{who:?} matches {} members; select one with fp:<fingerprint> ({})", ids.len(), fps.join(" | "))));
    }
    Ok(ids.into_iter().next().unwrap_or_default())
}

async fn voice_channel_id(m: &Manager, name: &str) -> Result<String, Failure> {
    let is = |s: &Snapshot| s.channels.iter().any(|c| c.kind == ChannelKind::Voice && c.name == name);
    let v = wait_view(m, NAME_WAIT, &format!("voice channel {name:?}"), |v| v.snapshot.as_ref().is_some_and(is)).await?;
    Ok(snap(&v).channels.iter().find(|c| c.kind == ChannelKind::Voice && c.name == name).map(|c| c.id.clone()).unwrap_or_default())
}

/// The id of the text channel, or voice channel (its chat), called `name`
/// in my snapshot. `id:<channel id>` is taken as it stands: the server is
/// then asked about a channel whether my snapshot shows it or not.
fn text_channel_id(v: &ServerView, name: &str) -> Result<String, Failure> {
    if let Some(id) = name.strip_prefix("id:") {
        return Ok(id.to_string());
    }
    match snap(v).channels.iter().find(|c| c.kind != ChannelKind::Forum && c.name == name) {
        Some(c) => Ok(c.id.clone()),
        None => run_err(format!("no text or voice channel named {name:?}")),
    }
}

/// The id of the channel of any kind called `name` in my snapshot, or
/// `id:<channel id>` as it stands.
fn any_channel_id(v: &ServerView, name: &str) -> Result<String, Failure> {
    if let Some(id) = name.strip_prefix("id:") {
        return Ok(id.to_string());
    }
    match snap(v).channels.iter().find(|c| c.name == name) {
        Some(c) => Ok(c.id.clone()),
        None => run_err(format!("no channel named {name:?}")),
    }
}

/// The id of the role named `name` (by name or id) in my snapshot.
fn role_id(v: &ServerView, name: &str) -> Result<String, Failure> {
    let found: Vec<&singularity_protocol::Role> = snap(v).roles.iter().filter(|r| r.name == name || r.id == name).collect();
    match found.as_slice() {
        [one] => Ok(one.id.clone()),
        [] => run_err(format!("no role named {name:?}")),
        _ => run_err(format!("{name:?} matches {} roles; name one by its id", found.len())),
    }
}

/// `Access::Only` from comma-separated role names and member selectors
/// (a member as for `voice`: a display name, or `fp:<fingerprint>` when the
/// name is not unique). A role name must be unique too.
async fn only(m: &Manager, v: &ServerView, roles: Option<&str>, users: Option<&str>) -> Result<Access, Failure> {
    let list = |s: Option<&str>| -> Vec<String> { s.unwrap_or("").split(',').map(str::trim).filter(|x| !x.is_empty()).map(str::to_string).collect() };
    let mut role_ids = Vec::new();
    for name in list(roles) {
        role_ids.push(role_id(v, &name)?);
    }
    let mut user_ids = Vec::new();
    for who in list(users) {
        user_ids.push(member_id(m, &who).await?);
    }
    Ok(Access::Only { roles: role_ids, users: user_ids })
}

fn server_err(e: SgError) -> Failure {
    match e {
        SgError::Server { code, text } => Failure::Run(format!("server refused: {code} ({text})")),
        e => e.into(),
    }
}

/// `voice`: a headless member in a voice channel. Everything goes through
/// the `Manager`, as in the app; only the audio device is missing.
async fn voice(m: &Manager, events: &mut tokio::sync::mpsc::UnboundedReceiver<ClientEvent>, sid: &str, args: &Args) -> Result<(), Failure> {
    let channel = args.need("channel")?.to_string();
    let secs: u64 = args.need("secs")?.parse().ok().filter(|s| (2..=7200).contains(s)).ok_or_else(|| Failure::Usage("--secs must be 2..=7200".into()))?;
    let send_after: u64 = match args.opt("send-after") {
        None => 4,
        Some(v) => v.parse().map_err(|_| Failure::Usage("--send-after must be a number of seconds".into()))?,
    };
    let send = args.opt("send").map(parse_send).transpose()?;
    let commander = match args.opt("commander") {
        None | Some("false") => false,
        Some("true") => true,
        Some(other) => return usage(format!("--commander must be true or false, not {other:?}")),
    };
    let echo = match args.opt("echo") {
        None | Some("false") => false,
        Some("true") => true,
        Some(other) => return usage(format!("--echo must be true or false, not {other:?}")),
    };
    let me = m.state().first().map(|v| v.user_id.clone()).unwrap_or_default();
    let name_of = |m: &Manager, id: &str| -> String {
        m.state().first().and_then(|v| v.snapshot.as_ref().and_then(|s| s.members.iter().find(|x| x.user_id == id).map(|x| x.name.clone()))).unwrap_or_else(|| id.to_string())
    };

    for (opt, on) in [("block", true), ("unblock", false)] {
        if let Some(name) = args.opt(opt) {
            let id = member_id(m, name).await?;
            m.whisper_block(sid, &id, on).await.map_err(server_err)?;
        }
    }

    let channel_id = voice_channel_id(m, &channel).await?;
    let (opus_tx, opus_rx) = tokio::sync::mpsc::unbounded_channel();
    let (play_tx, mut played) = tokio::sync::mpsc::unbounded_channel();
    let io = VoiceIo { opus_rx, play_tx, bitrate: Arc::new(std::sync::atomic::AtomicU32::new(0)) };
    m.voice_join(sid, &channel_id, io).await.map_err(server_err)?;
    // Without a hand-over the session releases no whisper key, not even
    // for the command circle.
    let mut setup = Setup::default();
    setup.apply(m, sid, Vec::new()).await.map_err(server_err)?;

    if commander {
        m.voice_commander(sid, &me, true).await.map_err(server_err)?;
    }
    if let Some(names) = args.opt("appoint") {
        for name in names.split(',').map(str::trim).filter(|n| !n.is_empty()) {
            let id = member_id(m, name).await?;
            // The server appoints only someone who is in voice.
            wait_view(m, NAME_WAIT, &format!("{name:?} to be in voice"), |v| v.snapshot.as_ref().is_some_and(|s| s.voice.iter().any(|x| x.user_id == id))).await?;
            m.voice_commander(sid, &id, true).await.map_err(server_err)?;
        }
    }
    // The lists `--send` set; `--echo` adds its own to them.
    let mut base_lists: Vec<WhisperList> = Vec::new();
    let slot = match &send {
        None => None,
        Some(SendTo::Channel) => Some(0u8),
        Some(SendTo::Circle) => Some(CIRCLE_SLOT),
        Some(SendTo::Direct(names)) => {
            let mut users = Vec::new();
            for n in names {
                users.push(member_id(m, n).await?);
            }
            base_lists.push(WhisperList { slot: SMOKE_SLOT, channels: vec![], users });
            setup.apply(m, sid, base_lists.clone()).await.map_err(server_err)?;
            Some(SMOKE_SLOT)
        }
        Some(SendTo::Announce(names)) => {
            let mut channels = Vec::new();
            for n in names {
                channels.push(voice_channel_id(m, n).await?);
            }
            base_lists.push(WhisperList { slot: SMOKE_SLOT, channels, users: vec![] });
            setup.apply(m, sid, base_lists.clone()).await.map_err(server_err)?;
            Some(SMOKE_SLOT)
        }
    };

    let start = Instant::now();
    let end = start + Duration::from_secs(secs);
    let (send_from, send_until) = (start + Duration::from_secs(send_after), end - Duration::from_secs(1));
    let mut tick = tokio::time::interval(Duration::from_millis(20));
    let mut sent = 0u64;
    let mut echoed = 0u64;
    let mut echo_to: Vec<String> = Vec::new();
    let mut echo_q: std::collections::VecDeque<(Instant, bytes::Bytes)> = std::collections::VecDeque::new();
    let mut heard: std::collections::BTreeMap<String, u64> = std::collections::BTreeMap::new();
    let mut whispers: Vec<serde_json::Value> = Vec::new();
    let mut key_missing: Vec<String> = Vec::new();
    // Per slot: everyone released at some point, everyone held back at
    // some point (name -> reason), dropped channels. Not the last state:
    // that is empty again once the listeners have left.
    type Reached = (std::collections::BTreeSet<String>, std::collections::BTreeMap<String, String>, Vec<String>);
    let mut targets: std::collections::BTreeMap<u8, Reached> = std::collections::BTreeMap::new();
    let mut udp: Option<bool> = None;
    let mut left: Option<String> = None;
    loop {
        tokio::select! {
            _ = tokio::time::sleep_until(end.into()) => break,
            _ = tick.tick() => {
                let now = Instant::now();
                if echo_q.front().is_some_and(|(due, _)| *due <= now) {
                    if let Some((_, opus)) = echo_q.pop_front() {
                        let mut item = vec![ECHO_SLOT];
                        item.extend_from_slice(&opus);
                        let _ = opus_tx.send(bytes::Bytes::from(item));
                        echoed += 1;
                    }
                }
                if let Some(slot) = slot {
                    if now >= send_from && now < send_until {
                        // `slot ‖ opus`: 60 bytes standing in for an Opus frame.
                        let mut item = vec![slot];
                        item.extend_from_slice(&[0x5a; 60]);
                        let _ = opus_tx.send(bytes::Bytes::from(item));
                        sent += 1;
                    }
                }
            }
            p = played.recv() => {
                if let Some((user, opus)) = p {
                    if !opus.is_empty() {
                        *heard.entry(name_of(m, &user)).or_insert(0) += 1;
                        if echo {
                            if !echo_to.contains(&user) {
                                echo_to.push(user.clone());
                                let mut lists = base_lists.clone();
                                lists.push(WhisperList { slot: ECHO_SLOT, channels: vec![], users: echo_to.clone() });
                                // A refusal (rate limit) leaves the echo silent, nothing else.
                                let _ = setup.apply(m, sid, lists).await;
                            }
                            echo_q.push_back((Instant::now() + ECHO_DELAY, opus));
                        }
                    }
                }
            }
            e = events.recv() => {
                let Some(ClientEvent::Voice { ev, .. }) = e else { continue };
                match ev {
                    VoiceEvent::Transport { udp: u } => udp = Some(u),
                    VoiceEvent::Left { reason } => {
                        left = Some(reason);
                        break;
                    }
                    VoiceEvent::Whisper { user_id, kind, on: true } => {
                        let w = serde_json::json!({ "from": name_of(m, &user_id), "kind": kind });
                        if !whispers.contains(&w) {
                            whispers.push(w);
                        }
                    }
                    VoiceEvent::WhisperKeyMissing { user_id, missing: true, .. } => {
                        let n = name_of(m, &user_id);
                        if !key_missing.contains(&n) {
                            key_missing.push(n);
                        }
                    }
                    VoiceEvent::Target { slot, recipients, dropped } => {
                        let t = targets.entry(slot).or_default();
                        for r in &recipients {
                            let name = name_of(m, &r.user_id);
                            match &r.held {
                                None => {
                                    t.0.insert(name);
                                }
                                Some(why) => {
                                    t.1.insert(name, why.clone());
                                }
                            }
                        }
                        t.2 = dropped;
                    }
                    _ => {}
                }
            }
        }
    }
    let am_commander = m.state().first().and_then(|v| v.snapshot.as_ref().map(|s| s.voice.iter().any(|x| x.user_id == me && x.commander))).unwrap_or(false);
    let my_name = name_of(m, &me);
    if left.is_none() {
        m.voice_leave(sid).await?;
    }
    print_json(&serde_json::json!({
        "name": my_name,
        "channel": channel,
        "udp": udp,
        "sent": sent,
        "echoed": echoed,
        "heard": heard,
        "whispers": whispers,
        "key_missing": key_missing,
        "targets": targets
            .iter()
            .map(|(slot, (released, held, dropped))| {
                let held: Vec<serde_json::Value> = held.iter().map(|(name, why)| serde_json::json!({ "name": name, "why": why })).collect();
                (slot.to_string(), serde_json::json!({ "released": released, "held": held, "dropped": dropped }))
            })
            .collect::<serde_json::Map<String, serde_json::Value>>(),
        "commander": am_commander,
        "left": left,
    }))
}

async fn run(args: Args) -> Result<(), Failure> {
    std::fs::create_dir_all(&args.dir)?;
    // Only `voice`, `mentions-read` and `watch` look at the events; the
    // other commands poll the view.
    let (ev_tx, mut events) = tokio::sync::mpsc::unbounded_channel();
    let sink: singularity_client::manager::Sink = if matches!(args.cmd.as_str(), "voice" | "mentions-read" | "watch") {
        Arc::new(move |e| {
            let _ = ev_tx.send(e);
        })
    } else {
        Arc::new(|_| {})
    };
    let m = Manager::new(args.dir.clone(), Arc::new(MemKeystore::new(false)), sink);
    if m.vault_status().exists {
        m.vault_unlock(Some(&args.pass), false).await?;
    } else {
        m.vault_create(&args.pass, false).await?;
    }

    if args.cmd == "join" {
        let url = args.need("url")?;
        let (invite, name) = (args.need("invite")?, args.need("name")?);
        let fp = args.opt("fp").map(str::to_string);
        let prepared = match m.prepare_join(url, fp).await {
            Ok(p) => p,
            Err(SgError::Connect(ConnectError::UntrustedCert { sha256 })) => {
                return run_err(format!("untrusted certificate (observed fingerprint: {sha256}); pass it as --fp to pin it"));
            }
            Err(e) => return Err(e.into()),
        };
        m.join(prepared.pending, invite, None, name).await?;
    }

    let v = wait_view(&m, ONLINE_WAIT, "the server to go online", online).await?;
    let sid = v.server_id.clone();
    match args.cmd.as_str() {
        "join" | "snapshot" => {}
        "claim" => {
            send(&m, &sid, ClientMsg::ClaimOwner { code: args.need("code")?.to_string() }).await?;
            wait_view(&m, SETTLE_WAIT, "the owner role", |v| v.snapshot.as_ref().is_some_and(Snapshot::has_owner)).await?;
        }
        "create-category" => {
            let name = args.need("name")?.to_string();
            send(&m, &sid, ClientMsg::CreateCategory { name: name.clone() }).await?;
            wait_view(&m, SETTLE_WAIT, "the new category", |v| v.snapshot.as_ref().is_some_and(|s| s.categories.iter().any(|c| c.name == name))).await?;
        }
        "create-channel" => {
            let (cat, name) = (args.need("category")?.to_string(), args.need("name")?.to_string());
            let kind = match args.need("kind")? {
                "voice" => ChannelKind::Voice,
                "text" => ChannelKind::Text,
                "forum" => ChannelKind::Forum,
                other => return usage(format!("--kind must be voice, text or forum, not {other:?}")),
            };
            let Some(category) = snap(&v).categories.iter().find(|c| c.name == cat) else {
                return run_err(format!("no category named {cat:?}"));
            };
            let access = match (args.opt("only-roles"), args.opt("only-users")) {
                (None, None) => Access::Inherit,
                (roles, users) => only(&m, &v, roles, users).await?,
            };
            send(&m, &sid, ClientMsg::CreateChannel { category_id: category.id.clone(), kind, name: name.clone(), access }).await?;
            wait_view(&m, SETTLE_WAIT, "the new channel", |v| v.snapshot.as_ref().is_some_and(|s| s.channels.iter().any(|c| c.name == name))).await?;
        }
        "set-access" | "get-access" => {
            let target = match (args.opt("channel"), args.opt("category")) {
                (Some(name), None) => match snap(&v).channels.iter().find(|c| c.name == name) {
                    Some(c) => AccessTarget::Channel { id: c.id.clone() },
                    None => return run_err(format!("no channel named {name:?}")),
                },
                (None, Some(name)) => match snap(&v).categories.iter().find(|c| c.name == name) {
                    Some(c) => AccessTarget::Category { id: c.id.clone() },
                    None => return run_err(format!("no category named {name:?}")),
                },
                _ => return usage(format!("{} needs exactly one of --channel and --category", args.cmd)),
            };
            if args.cmd == "get-access" {
                return match m.request(&sid, ClientMsg::GetAccess { target }).await {
                    Ok(ServerMsg::Access { target, access, .. }) => print_json(&serde_json::json!({ "target": target, "access": access })),
                    Ok(other) => run_err(format!("unexpected reply: {other:?}")),
                    Err(e) => Err(server_err(e)),
                };
            }
            let access = match args.need("to")? {
                "everyone" => Access::Everyone,
                "inherit" => Access::Inherit,
                "only" => only(&m, &v, args.opt("only-roles"), args.opt("only-users")).await?,
                other => return usage(format!("--to must be everyone, inherit or only, not {other:?}")),
            };
            send(&m, &sid, ClientMsg::SetAccess { target, access }).await?;
            return print_json(&serde_json::json!({ "ok": true }));
        }
        "set-e2e" => {
            let name = args.need("channel")?.to_string();
            let on = match args.need("on")? {
                "true" => true,
                "false" => false,
                other => return usage(format!("--on must be true or false, not {other:?}")),
            };
            let Some(channel) = snap(&v).channels.iter().find(|c| c.kind == ChannelKind::Voice && c.name == name) else {
                return run_err(format!("no voice channel named {name:?}"));
            };
            let id = channel.id.clone();
            send(&m, &sid, ClientMsg::SetVoiceEncryption { channel_id: id.clone(), on }).await?;
            wait_view(&m, SETTLE_WAIT, "the new encryption mode", |v| {
                v.snapshot.as_ref().is_some_and(|s| s.channels.iter().any(|c| c.id == id && c.e2e == on))
            })
            .await?;
        }
        "search" => {
            let channel = match args.opt("channel") {
                None => None,
                Some(name) => Some(text_channel_id(&v, name)?),
            };
            print_json(&m.text_search(&sid, args.need("query")?, channel.as_deref()).await.map_err(server_err)?)?;
        }
        "mentions" => {
            let s = snap(&v);
            let heads: Vec<serde_json::Value> = s
                .mentions
                .iter()
                .map(|h| {
                    let name = s.channels.iter().find(|c| c.id == h.channel_id).map(|c| c.name.clone());
                    serde_json::json!({ "channel": name, "channel_id": h.channel_id, "direct": h.direct, "broad": h.broad })
                })
                .collect();
            return print_json(&serde_json::json!({ "mentions": heads }));
        }
        "mentions-read" => {
            let ch = text_channel_id(&v, args.need("channel")?)?;
            let upto = args.need("upto")?;
            let upto: u64 = upto.parse().map_err(|_| Failure::Usage(format!("--upto must be a sequence number, not {upto:?}")))?;
            send(&m, &sid, ClientMsg::MentionsRead { channel_id: ch.clone(), upto }).await?;
            // What is left comes as an event behind the `Ok`, changed or not.
            let left = async {
                loop {
                    match events.recv().await {
                        Some(ClientEvent::Delta { msg: ServerMsg::MentionsChanged { head }, .. }) if head.channel_id == ch => return Some(head),
                        Some(_) => {}
                        None => return None,
                    }
                }
            };
            return match tokio::time::timeout(SETTLE_WAIT, left).await {
                Ok(Some(head)) => print_json(&head),
                _ => run_err("the server did not say what is left"),
            };
        }
        "viewers" => {
            let ch = any_channel_id(&v, args.need("channel")?)?;
            return match m.request(&sid, ClientMsg::GetViewers { channel_id: ch }).await {
                Ok(ServerMsg::Viewers { channel_id, users, .. }) => {
                    let names: Vec<String> = users.iter().map(|u| snap(&v).members.iter().find(|x| &x.user_id == u).map(|x| x.name.clone()).unwrap_or_default()).collect();
                    print_json(&serde_json::json!({ "channel_id": channel_id, "users": users, "names": names }))
                }
                Ok(other) => run_err(format!("unexpected reply: {other:?}")),
                Err(e) => Err(server_err(e)),
            };
        }
        "react" | "unreact" => {
            let ch = text_channel_id(&v, args.need("channel")?)?;
            m.text_react(&sid, &ch, args.need("id")?, args.need("emoji")?, args.cmd == "react").await.map_err(server_err)?;
            return print_json(&serde_json::json!({ "ok": true }));
        }
        "react-remove" => {
            let ch = text_channel_id(&v, args.need("channel")?)?;
            m.text_reaction_remove(&sid, &ch, args.need("id")?, args.need("emoji")?).await.map_err(server_err)?;
            return print_json(&serde_json::json!({ "ok": true }));
        }
        "set-roles" => {
            let user_id = member_id(&m, args.need("member")?).await?;
            let mut roles = Vec::new();
            for name in args.need("roles")?.split(',').map(str::trim).filter(|x| !x.is_empty()) {
                roles.push(role_id(&v, name)?);
            }
            send(&m, &sid, ClientMsg::SetMemberRoles { user_id, roles }).await?;
            return print_json(&serde_json::json!({ "ok": true }));
        }
        "create-role" => {
            let name = args.need("name")?.to_string();
            let num = |k: &str| -> Result<Option<u64>, Failure> {
                args.opt(k).map(|n| n.parse::<u64>().map_err(|_| Failure::Usage(format!("--{k} must be a number, not {n:?}")))).transpose()
            };
            let perms = num("perms")?.unwrap_or(0);
            let rank = u32::try_from(num("rank")?.unwrap_or(0)).map_err(|_| Failure::Usage("--rank is too large".into()))?;
            send(&m, &sid, ClientMsg::CreateRole { name: name.clone(), perms, rank }).await?;
            let v = wait_view(&m, SETTLE_WAIT, "the new role", |v| v.snapshot.as_ref().is_some_and(|s| s.roles.iter().any(|r| r.name == name))).await?;
            return print_json(&serde_json::json!({ "id": role_id(&v, &name)? }));
        }
        "onboarding" => {
            return match m.request(&sid, ClientMsg::GetOnboarding).await {
                Ok(ServerMsg::Onboarding { welcome, start_channel, pending_days, versions, accepted, waiting, members, .. }) => print_json(&serde_json::json!({
                    "welcome": welcome, "start_channel": start_channel, "pending_days": pending_days,
                    "versions": versions, "accepted": accepted, "waiting": waiting, "members": members,
                })),
                Ok(other) => run_err(format!("unexpected reply: {other:?}")),
                Err(e) => Err(server_err(e)),
            };
        }
        "set-onboarding" => {
            let ServerMsg::Onboarding { welcome, start_channel, pending_days, .. } = m.request(&sid, ClientMsg::GetOnboarding).await.map_err(server_err)? else {
                return run_err("unexpected reply to the settings");
            };
            let welcome = args.opt("welcome").map_or(welcome, str::to_string);
            let start_channel = match args.opt("start") {
                None => start_channel,
                Some("") => None,
                Some(name) => Some(text_channel_id(&v, name)?),
            };
            let pending_days = match args.opt("days") {
                None => pending_days,
                Some(n) => n.parse().map_err(|_| Failure::Usage(format!("--days must be a number, not {n:?}")))?,
            };
            send(&m, &sid, ClientMsg::SetOnboarding { welcome, start_channel, pending_days }).await?;
            return print_json(&serde_json::json!({ "ok": true }));
        }
        "mark-role" => {
            let on = match (args.opt("on"), args.opt("off")) {
                (Some(_), None) => true,
                (None, Some(_)) => false,
                _ => return usage("mark-role needs exactly one of --on and --off"),
            };
            let id = role_id(&v, args.need("role")?)?;
            send(&m, &sid, ClientMsg::SetRoleSelfAssign { id, on }).await?;
            return print_json(&serde_json::json!({ "ok": true }));
        }
        "questions" => {
            return match m.request(&sid, ClientMsg::GetQuestions).await {
                Ok(ServerMsg::Questions { rev, questions, chosen, .. }) => print_json(&serde_json::json!({ "rev": rev, "questions": questions, "chosen": chosen })),
                Ok(other) => run_err(format!("unexpected reply: {other:?}")),
                Err(e) => Err(server_err(e)),
            };
        }
        "set-questions" => {
            let path = args.need("file")?;
            let text = std::fs::read_to_string(path).map_err(|e| Failure::Run(format!("reading {path}: {e}")))?;
            let questions: Vec<QuestionDraft> = serde_json::from_str(&text).map_err(|e| Failure::Run(format!("{path}: {e}")))?;
            let rev = match args.opt("rev") {
                Some(n) => n.parse().map_err(|_| Failure::Usage(format!("--rev must be a number, not {n:?}")))?,
                None => match m.request(&sid, ClientMsg::GetQuestions).await.map_err(server_err)? {
                    ServerMsg::Questions { rev, .. } => rev,
                    other => return run_err(format!("unexpected reply: {other:?}")),
                },
            };
            send(&m, &sid, ClientMsg::SetQuestions { rev, questions }).await?;
            return print_json(&serde_json::json!({ "ok": true }));
        }
        "set-answers" => {
            args.need("answer")?;
            let answers = args.all("answer").flat_map(|v| v.split(',')).map(str::trim).filter(|x| !x.is_empty()).map(str::to_string).collect();
            send(&m, &sid, ClientMsg::SetAnswers { answers }).await?;
            return print_json(&serde_json::json!({ "ok": true }));
        }
        "rules" => {
            return match m.request(&sid, ClientMsg::GetRules).await {
                Ok(ServerMsg::Rules { welcome, rules, mine, .. }) => print_json(&serde_json::json!({ "welcome": welcome, "rules": rules, "mine": mine })),
                Ok(other) => run_err(format!("unexpected reply: {other:?}")),
                Err(e) => Err(server_err(e)),
            };
        }
        "accept-rules" => {
            let version = match args.opt("version") {
                Some(n) => n.parse().map_err(|_| Failure::Usage(format!("--version must be a number, not {n:?}")))?,
                None => match m.request(&sid, ClientMsg::GetRules).await.map_err(server_err)? {
                    ServerMsg::Rules { rules: Some(rules), .. } => rules.version,
                    ServerMsg::Rules { rules: None, .. } => return run_err("the server has no rules"),
                    other => return run_err(format!("unexpected reply: {other:?}")),
                },
            };
            send(&m, &sid, ClientMsg::AcceptRules { version }).await?;
            return print_json(&serde_json::json!({ "ok": true }));
        }
        "publish-rules" => {
            let path = args.need("file")?;
            let text = std::fs::read_to_string(path).map_err(|e| Failure::Run(format!("reading {path}: {e}")))?;
            let ask = match args.opt("ask-days") {
                Some(n) => RulesAsk::Everyone { days: n.parse().map_err(|_| Failure::Usage(format!("--ask-days must be a number, not {n:?}")))? },
                None => RulesAsk::NewMembers,
            };
            send(&m, &sid, ClientMsg::PublishRules { text, ask }).await?;
            return print_json(&serde_json::json!({ "ok": true }));
        }
        "consents" => {
            let msg = match (args.opt("user"), args.opt("fp")) {
                (Some(user), None) => ClientMsg::GetConsents { user_id: user.to_string() },
                (None, Some(fp)) => ClientMsg::FindConsents { fingerprint: fp.to_string() },
                _ => return usage("consents needs exactly one of --user and --fp"),
            };
            return match m.request(&sid, msg).await {
                Ok(ServerMsg::Consents { fingerprint, consents, .. }) => print_json(&serde_json::json!({ "fingerprint": fingerprint, "consents": consents })),
                Ok(other) => run_err(format!("unexpected reply: {other:?}")),
                Err(e) => Err(server_err(e)),
            };
        }
        "watch" => {
            let secs = args.need("secs")?;
            let secs: u64 = secs.parse().ok().filter(|s| (1..=600).contains(s)).ok_or_else(|| Failure::Usage(format!("--secs must be 1..=600, not {secs:?}")))?;
            let end = tokio::time::Instant::now() + Duration::from_secs(secs);
            let mut seen: Vec<ServerMsg> = Vec::new();
            while let Ok(Some(e)) = tokio::time::timeout_at(end, events.recv()).await {
                if let ClientEvent::Delta { msg, .. } = e {
                    seen.push(msg);
                }
            }
            return print_json(&serde_json::json!({ "events": seen }));
        }
        "say" | "history" | "edit" | "unsay" | "fetch" => {
            let ch = text_channel_id(&v, args.need("channel")?)?;
            match args.cmd.as_str() {
                "say" => {
                    let nonce = Manager::new_text_nonce();
                    let mut files = Vec::new();
                    if let Some(path) = args.opt("file") {
                        let bytes = std::fs::read(path).map_err(|e| Failure::Run(format!("reading {path}: {e}")))?;
                        files.push(m.file_upload(&sid, &ch, path, bytes).await.map_err(server_err)?);
                    }
                    print_json(&m.text_send(&sid, &ch, &nonce, args.need("text")?, args.opt("reply"), &files).await.map_err(server_err)?)?;
                }
                "fetch" => {
                    let bytes = m.file_download(&sid, &ch, args.need("file")?, singularity_client::files::MAX_TRANSFER_BYTES).await.map_err(server_err)?;
                    let out = args.need("out")?;
                    std::fs::write(out, &bytes).map_err(|e| Failure::Run(format!("writing {out}: {e}")))?;
                    print_json(&serde_json::json!({ "bytes": bytes.len() }))?;
                }
                "history" => {
                    let limit = match args.opt("limit") {
                        None => 50,
                        Some(n) => n.parse::<u32>().map_err(|_| Failure::Usage(format!("--limit must be a number, not {n:?}")))?,
                    };
                    print_json(&m.text_history(&sid, &ch, None, limit).await.map_err(server_err)?)?;
                }
                "edit" => {
                    m.text_edit(&sid, &ch, args.need("id")?, args.need("text")?).await.map_err(server_err)?;
                    print_json(&serde_json::json!({ "ok": true }))?;
                }
                _ => {
                    m.text_delete(&sid, &ch, args.need("id")?).await.map_err(server_err)?;
                    print_json(&serde_json::json!({ "ok": true }))?;
                }
            }
        }
        "voice" => return voice(&m, &mut events, &sid, &args).await,
        "leave" => {
            m.leave(&sid).await?;
            return print_json(&serde_json::json!({ "left": sid }));
        }
        "status" => {
            let s = snap(&v);
            return print_json(&serde_json::json!({
                "server_id": v.server_id,
                "server_name": v.server_name,
                "conn": v.conn,
                "members": s.members.len(),
                "categories": s.categories.len(),
                "channels": s.channels.len(),
                "has_owner": s.has_owner(),
                "saved": v.saved,
                "channel_e2e": s
                    .channels
                    .iter()
                    .filter(|c| c.kind == ChannelKind::Voice)
                    .map(|c| serde_json::json!({ "name": c.name, "e2e": c.e2e }))
                    .collect::<Vec<_>>(),
                "voice": s.voice,
            }));
        }
        _ => unreachable!("validated in parse"),
    }
    let v = m.state().into_iter().next().ok_or_else(|| Failure::Run("server vanished".into()))?;
    print_json(&SnapshotOut::of(snap(&v)))
}

#[tokio::main]
async fn main() {
    let code = match parse(std::env::args().skip(1).collect()) {
        Err(Failure::Usage(e)) => {
            eprintln!("sg-smoke: {e}\n\n{USAGE}");
            2
        }
        Err(Failure::Run(e)) => {
            eprintln!("sg-smoke: {e}");
            1
        }
        Ok(a) => match run(a).await {
            Ok(()) => 0,
            Err(Failure::Usage(e)) => {
                eprintln!("sg-smoke: {e}\n\n{USAGE}");
                2
            }
            Err(Failure::Run(e)) => {
                eprintln!("sg-smoke: {e}");
                1
            }
        },
    };
    std::process::exit(code);
}
