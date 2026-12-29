//! Encrypted SQLite store. One thread owns the connection and runs closures
//! sent to it, so callers never contend on the file.

use std::path::Path;
use std::sync::{mpsc, Arc};
use std::thread;
use std::time::Duration;

use anyhow::{anyhow, bail, Context, Result};
use base64::{engine::general_purpose::STANDARD as B64, Engine};
use ed25519_dalek::SigningKey;
use rand::RngCore;
use rusqlite::{params, Connection, OptionalExtension, TransactionBehavior};
use singularity_protocol::server_id_of;

pub const SCHEMA_VERSION: i64 = 15;

const DB_FILE: &str = "singularity.db";
/// How long a connection waits for another writer (the CLI opens a second
/// connection to the same file while the server runs).
const BUSY_TIMEOUT: Duration = Duration::from_secs(5);
const WRONG_KEY: &str = "DATA_KEY does not match the existing database \
(wrong key, or the database is encrypted/unencrypted the other way round); refusing to touch it";

/// Numbered migrations, applied in order above the stored `schema_version`.
const MIGRATIONS: &[(i64, &str)] = &[
    (1, include_str!("migrations/0001_init.sql")),
    (2, include_str!("migrations/0002_voice.sql")),
    (3, include_str!("migrations/0003_whisper.sql")),
    (4, include_str!("migrations/0004_text.sql")),
    (5, include_str!("migrations/0005_reply.sql")),
    (6, include_str!("migrations/0006_files.sql")),
    (7, include_str!("migrations/0007_previews.sql")),
    (8, include_str!("migrations/0008_gif.sql")),
    (9, include_str!("migrations/0009_moderation.sql")),
    (10, include_str!("migrations/0010_mute_ipban.sql")),
    (11, include_str!("migrations/0011_visibility.sql")),
    (12, include_str!("migrations/0012_reactions_mentions.sql")),
    (13, include_str!("migrations/0013_interests.sql")),
    (14, include_str!("migrations/0014_rules.sql")),
    (15, include_str!("migrations/0015_reconsent.sql")),
];

type Job = Box<dyn FnOnce(&mut Connection) + Send>;

/// Handle to the single DB thread. Cloneable.
///
/// The final drop blocks until queued jobs have finished and the connection is
/// closed, so it should happen at shutdown, not inside an async task mid-run.
#[derive(Clone)]
pub struct Db {
    inner: Arc<Inner>,
}

/// Dropping the last `Db` closes the channel and waits for the DB thread, so
/// the connection (and its WAL) is closed by the time the drop returns.
struct Inner {
    tx: Option<mpsc::Sender<Job>>,
    thread: Option<thread::JoinHandle<()>>,
}

impl Drop for Inner {
    fn drop(&mut self) {
        self.tx.take();
        if let Some(h) = self.thread.take() {
            // Never join ourselves (last handle dropped inside a job).
            if h.thread().id() != thread::current().id() {
                let _ = h.join();
            }
        }
    }
}

impl Db {
    fn send(&self, job: Job) -> Result<()> {
        self.inner
            .tx
            .as_ref()
            .expect("sender lives until drop")
            .send(job)
            .map_err(|_| anyhow!("DB thread is gone"))
    }

    /// Opens (or creates) `<data_dir>/singularity.db`, applies the key,
    /// verifies it, sets WAL, runs migrations.
    pub fn open(data_dir: &Path, data_key: Option<&str>) -> Result<Db> {
        std::fs::create_dir_all(data_dir).with_context(|| format!("creating {}", data_dir.display()))?;
        let mut conn = prepare(&data_dir.join(DB_FILE), data_key)?;
        let (tx, rx) = mpsc::channel::<Job>();
        let handle = thread::Builder::new()
            .name("singularity-db".into())
            .spawn(move || {
                for job in rx {
                    job(&mut conn);
                }
            })
            .context("spawning the DB thread")?;
        Ok(Db { inner: Arc::new(Inner { tx: Some(tx), thread: Some(handle) }) })
    }

    /// Runs `f` on the single DB thread.
    pub async fn call<T, F>(&self, f: F) -> Result<T>
    where
        T: Send + 'static,
        F: FnOnce(&mut Connection) -> Result<T> + Send + 'static,
    {
        let (otx, orx) = tokio::sync::oneshot::channel();
        self.send(Box::new(move |c| {
            let _ = otx.send(f(c));
        }))?;
        orx.await.map_err(|_| anyhow!("DB thread dropped the request"))?
    }

    /// Like [`Db::call`] but blocks the calling thread; for CLI subcommands.
    /// Calling it from inside a job deadlocks the single DB thread.
    pub fn call_blocking<T, F>(&self, f: F) -> Result<T>
    where
        T: Send + 'static,
        F: FnOnce(&mut Connection) -> Result<T> + Send + 'static,
    {
        let (otx, orx) = mpsc::channel();
        self.send(Box::new(move |c| {
            let _ = otx.send(f(c));
        }))?;
        orx.recv().map_err(|_| anyhow!("DB thread dropped the request"))?
    }
}

/// Open, key, verify, WAL, migrate, ensure the server identity. The key is
/// verified with a read before anything is written, so a wrong key can never
/// modify the file.
fn prepare(path: &Path, data_key: Option<&str>) -> Result<Connection> {
    let mut conn = Connection::open(path).with_context(|| format!("opening {}", path.display()))?;
    if let Some(key) = data_key {
        conn.pragma_update(None, "key", key).context("applying DATA_KEY")?;
    }
    conn.busy_timeout(BUSY_TIMEOUT)?;
    match conn.query_row("SELECT count(*) FROM sqlite_master", [], |r| r.get::<_, i64>(0)) {
        Ok(_) => {}
        Err(rusqlite::Error::SqliteFailure(e, _)) if e.code == rusqlite::ErrorCode::NotADatabase => {
            bail!(WRONG_KEY)
        }
        Err(e) => return Err(e).with_context(|| format!("reading {}", path.display())),
    }
    conn.pragma_update(None, "journal_mode", "WAL")?;
    conn.pragma_update(None, "foreign_keys", "ON")?;
    migrate(&mut conn)?;
    ensure_identity(&mut conn)?;
    Ok(conn)
}

fn migrate(conn: &mut Connection) -> Result<()> {
    // The version is read inside the write transaction: a racing start (or the
    // CLI) waits here and then sees the finished migration instead of
    // running it a second time.
    let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
    let has_meta: bool = tx.query_row(
        "SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE type = 'table' AND name = 'meta')",
        [],
        |r| r.get(0),
    )?;
    let current: i64 = if has_meta {
        tx.query_row("SELECT value FROM meta WHERE key = 'schema_version'", [], |r| r.get::<_, String>(0))
            .optional()?
            .map(|v| v.parse())
            .transpose()
            .context("stored schema_version is not a number")?
            .unwrap_or(0)
    } else {
        0
    };
    if current > SCHEMA_VERSION {
        bail!("database schema {current} is newer than this server supports ({SCHEMA_VERSION})");
    }
    for (version, sql) in MIGRATIONS.iter().filter(|(v, _)| *v > current) {
        tx.execute_batch(sql).with_context(|| format!("migration {version}"))?;
        tx.execute(
            "INSERT INTO meta (key, value) VALUES ('schema_version', ?1) \
             ON CONFLICT(key) DO UPDATE SET value = excluded.value",
            params![version.to_string()],
        )?;
    }
    tx.commit()?;
    Ok(())
}

fn meta_get(conn: &Connection, key: &str) -> Result<Option<String>> {
    Ok(conn.query_row("SELECT value FROM meta WHERE key = ?1", params![key], |r| r.get(0)).optional()?)
}

fn meta_put(conn: &Connection, key: &str, value: &str) -> Result<()> {
    conn.execute("INSERT INTO meta (key, value) VALUES (?1, ?2)", params![key, value])?;
    Ok(())
}

/// Generates the server's Ed25519 identity once; later opens keep it.
fn ensure_identity(conn: &mut Connection) -> Result<()> {
    let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
    let conn = &*tx;
    if meta_get(conn, "server_sk")?.is_none() {
        let mut seed = [0u8; 32];
        rand::rngs::OsRng.fill_bytes(&mut seed);
        let sk = SigningKey::from_bytes(&seed);
        let public = sk.verifying_key().to_bytes();
        meta_put(conn, "server_sk", &B64.encode(seed))?;
        meta_put(conn, "server_pub", &B64.encode(public))?;
        meta_put(conn, "server_id", &server_id_of(&public))?;
    }
    if meta_get(conn, "server_name")?.is_none() {
        meta_put(conn, "server_name", "subraum")?;
    }
    tx.commit()?;
    Ok(())
}

/// A second keyed connection to the database in `dir`, as another process
/// (the CLI) would open it while the server runs.
#[cfg(test)]
pub(crate) fn test_conn_in(dir: &Path) -> Connection {
    prepare(&dir.join(DB_FILE), Some("0123456789abcdef")).unwrap()
}

/// A keyed, migrated connection in a temp dir, built through the same path as
/// [`Db::open`]. Keep the `TempDir` alive as long as the connection.
#[cfg(test)]
pub(crate) fn test_conn() -> (tempfile::TempDir, Connection) {
    let dir = tempfile::tempdir().unwrap();
    let conn = prepare(&dir.path().join(DB_FILE), Some("0123456789abcdef")).unwrap();
    (dir, conn)
}

#[cfg(test)]
mod tests {
    use super::*;

    const KEY_A: &str = "0123456789abcdef";
    const KEY_B: &str = "fedcba9876543210";

    fn meta(db: &Db, key: &'static str) -> String {
        db.call_blocking(move |c| Ok(meta_get(c, key)?.unwrap())).unwrap()
    }

    #[test]
    fn fresh_db_is_migrated_and_has_a_server_identity() {
        let dir = tempfile::tempdir().unwrap();
        let db = Db::open(dir.path(), Some(KEY_A)).unwrap();
        let id = meta(&db, "server_id");
        assert_eq!(id.len(), 64);
        assert!(id.chars().all(|c| c.is_ascii_hexdigit()));
        let public = B64.decode(meta(&db, "server_pub")).unwrap();
        assert_eq!(id, server_id_of(&public));
        let roles: Vec<String> = db
            .call_blocking(|c| {
                let mut s = c.prepare("SELECT id FROM roles ORDER BY id")?;
                let rows = s.query_map([], |r| r.get(0))?.collect::<Result<_, _>>()?;
                Ok(rows)
            })
            .unwrap();
        assert_eq!(roles, vec!["admin", "member", "moderator", "owner"]);
        assert_eq!(meta(&db, "schema_version"), SCHEMA_VERSION.to_string());
        assert_eq!(meta(&db, "server_name"), "subraum");
    }

    #[test]
    fn identity_and_data_survive_reopen() {
        let dir = tempfile::tempdir().unwrap();
        let first = {
            let db = Db::open(dir.path(), Some(KEY_A)).unwrap();
            db.call_blocking(|c| {
                c.execute("INSERT INTO categories (id, name, position) VALUES ('c1', 'Lobby', 0)", [])?;
                Ok(())
            })
            .unwrap();
            meta(&db, "server_id")
        };
        let db = Db::open(dir.path(), Some(KEY_A)).unwrap();
        assert_eq!(meta(&db, "server_id"), first);
        let n: i64 = db
            .call_blocking(|c| Ok(c.query_row("SELECT count(*) FROM categories WHERE id = 'c1'", [], |r| r.get(0))?))
            .unwrap();
        assert_eq!(n, 1);
    }

    /// Every file in the dir with its bytes, to prove a failed open changes nothing.
    fn snapshot(dir: &Path) -> std::collections::BTreeMap<String, Vec<u8>> {
        std::fs::read_dir(dir)
            .unwrap()
            .map(|e| {
                let e = e.unwrap();
                (e.file_name().to_string_lossy().into_owned(), std::fs::read(e.path()).unwrap())
            })
            .collect()
    }

    #[test]
    fn wrong_data_key_is_refused_and_file_untouched() {
        let dir = tempfile::tempdir().unwrap();
        drop(Db::open(dir.path(), Some(KEY_A)).unwrap());
        let before = snapshot(dir.path());
        let err = Db::open(dir.path(), Some(KEY_B)).err().expect("wrong key must fail").to_string();
        assert!(err.contains("DATA_KEY"), "{err}");
        assert_eq!(snapshot(dir.path()), before, "no changed bytes, no new -wal/-shm files");
        Db::open(dir.path(), Some(KEY_A)).unwrap();
    }

    #[test]
    fn mismatch_with_plaintext_leaves_the_dir_untouched() {
        let keyed = tempfile::tempdir().unwrap();
        drop(Db::open(keyed.path(), Some(KEY_A)).unwrap());
        let before = snapshot(keyed.path());
        assert!(Db::open(keyed.path(), None).is_err());
        assert_eq!(snapshot(keyed.path()), before);

        let plain = tempfile::tempdir().unwrap();
        drop(Db::open(plain.path(), None).unwrap());
        let before = snapshot(plain.path());
        assert!(Db::open(plain.path(), Some(KEY_A)).is_err());
        assert_eq!(snapshot(plain.path()), before);
    }

    #[test]
    fn free_form_keys_work_and_near_misses_are_refused() {
        for key in ["it's-a-long-key!!", "with some spaces in it", "schl\u{fc}ssel-\u{e4}\u{f6}-\u{1f511}-long", "q\"uote;--drop"] {
            let dir = tempfile::tempdir().unwrap();
            drop(Db::open(dir.path(), Some(key)).unwrap());
            drop(Db::open(dir.path(), Some(key)).unwrap_or_else(|e| panic!("{key:?}: {e}")));
            let near = format!("{key}x");
            let err = Db::open(dir.path(), Some(&near)).err().expect("near-miss must fail").to_string();
            assert!(err.contains("DATA_KEY"), "{key:?}: {err}");
        }
    }

    #[test]
    fn non_key_errors_are_not_reported_as_wrong_key() {
        let dir = tempfile::tempdir().unwrap();
        // A directory where the database file should be: an I/O-level failure.
        std::fs::create_dir(dir.path().join(DB_FILE)).unwrap();
        let err = format!("{:#}", Db::open(dir.path(), Some(KEY_A)).err().expect("must fail"));
        assert!(!err.contains("DATA_KEY does not match"), "{err}");
        assert!(err.contains(DB_FILE), "{err}");
    }

    #[test]
    fn keyed_db_cannot_be_opened_as_plaintext_and_vice_versa() {
        let keyed = tempfile::tempdir().unwrap();
        drop(Db::open(keyed.path(), Some(KEY_A)).unwrap());
        let err = Db::open(keyed.path(), None).err().expect("must fail").to_string();
        assert!(err.contains("DATA_KEY"), "{err}");

        let plain = tempfile::tempdir().unwrap();
        drop(Db::open(plain.path(), None).unwrap());
        let err = Db::open(plain.path(), Some(KEY_A)).err().expect("must fail").to_string();
        assert!(err.contains("DATA_KEY"), "{err}");
    }

    #[test]
    fn file_is_not_plain_sqlite_when_keyed() {
        let dir = tempfile::tempdir().unwrap();
        drop(Db::open(dir.path(), Some(KEY_A)).unwrap());
        let bytes = std::fs::read(dir.path().join(DB_FILE)).unwrap();
        assert_ne!(&bytes[..16], b"SQLite format 3\0");
    }

    fn role_perms(c: &Connection, id: &str) -> i64 {
        c.query_row("SELECT perms FROM roles WHERE id = ?1", params![id], |r| r.get(0)).unwrap()
    }

    #[test]
    fn migration_2_grants_speak_and_the_encryption_right() {
        // A version-1 database: only migration 1 applied, schema_version = 1.
        let mut c = Connection::open_in_memory().unwrap();
        c.execute_batch(MIGRATIONS[0].1).unwrap();
        c.execute("INSERT INTO meta (key, value) VALUES ('schema_version', '1')", []).unwrap();
        assert_eq!((role_perms(&c, "member"), role_perms(&c, "owner")), (3, 32767));
        c.execute("INSERT INTO categories (id, name, position) VALUES ('c1', 'A', 0)", []).unwrap();
        c.execute("INSERT INTO channels (id, category_id, kind, name, position) VALUES ('v1', 'c1', 'voice', 'F', 0)", []).unwrap();
        migrate(&mut c).unwrap();
        // All later migrations ran as well: the rights are today's.
        assert_eq!(role_perms(&c, "member"), singularity_protocol::perm::MEMBER_DEFAULT as i64);
        assert_eq!(role_perms(&c, "member") & 4, 4, "speak");
        assert_eq!(role_perms(&c, "owner"), singularity_protocol::perm::ALL as i64);
        assert_eq!(meta_get(&c, "schema_version").unwrap().unwrap(), SCHEMA_VERSION.to_string());
        let e2e: i64 = c.query_row("SELECT e2e FROM channels WHERE id = 'v1'", [], |r| r.get(0)).unwrap();
        assert_eq!(e2e, 0);
        // A second run is a no-op.
        migrate(&mut c).unwrap();
        assert_eq!(role_perms(&c, "member"), singularity_protocol::perm::MEMBER_DEFAULT as i64);
    }

    #[test]
    fn fresh_db_ends_with_the_same_perms_as_a_migrated_one() {
        let (_dir, c) = test_conn();
        use singularity_protocol::perm;
        assert_eq!((role_perms(&c, "member"), role_perms(&c, "owner")), (perm::MEMBER_DEFAULT as i64, singularity_protocol::perm::ALL as i64));
    }

    /// A version-2 database with data in it: migrations 1 and 2 applied.
    fn schema_2() -> Connection {
        let c = Connection::open_in_memory().unwrap();
        c.execute_batch(MIGRATIONS[0].1).unwrap();
        c.execute_batch(MIGRATIONS[1].1).unwrap();
        c.execute("INSERT INTO meta (key, value) VALUES ('schema_version', '2')", []).unwrap();
        c.execute("INSERT INTO categories (id, name, position) VALUES ('c1', 'A', 0)", []).unwrap();
        c.execute("INSERT INTO channels (id, category_id, kind, name, position, e2e) VALUES ('v1', 'c1', 'voice', 'F', 0, 1)", []).unwrap();
        assert_eq!((role_perms(&c, "member"), role_perms(&c, "owner")), (7, 65535));
        c
    }

    #[test]
    fn migration_3_grants_owner_manage_commanders() {
        let mut c = schema_2();
        migrate(&mut c).unwrap();
        assert_eq!(role_perms(&c, "owner"), singularity_protocol::perm::ALL as i64);
        assert_eq!(role_perms(&c, "owner") & singularity_protocol::perm::MANAGE_COMMANDERS as i64, 65536);
        assert_eq!(meta_get(&c, "schema_version").unwrap().unwrap(), SCHEMA_VERSION.to_string());
        // A second run is a no-op.
        migrate(&mut c).unwrap();
        assert_eq!(role_perms(&c, "owner"), singularity_protocol::perm::ALL as i64);
    }

    #[test]
    fn migration_4_adds_the_message_tables_and_the_text_rights() {
        let mut c = schema_2();
        migrate(&mut c).unwrap();
        use singularity_protocol::perm;
        assert_eq!(role_perms(&c, "member") & (perm::WRITE | perm::ATTACH) as i64, (perm::WRITE | perm::ATTACH) as i64);
        assert_eq!(role_perms(&c, "member") & perm::MANAGE_MESSAGES as i64, 0);
        assert_eq!(role_perms(&c, "owner") & perm::MANAGE_MESSAGES as i64, perm::MANAGE_MESSAGES as i64);
        for table in ["messages", "message_events"] {
            let n: i64 = c.query_row(&format!("SELECT count(*) FROM {table}"), [], |r| r.get(0)).unwrap();
            assert_eq!(n, 0, "{table}");
        }
        // The messages of a channel go with the channel.
        c.execute("INSERT INTO messages (origin, id, channel_id, seq, author, at, text, nonce) VALUES ('s', 'm', 'v1', 1, 'u', 0, 'x', 'n')", []).unwrap();
        c.execute("INSERT INTO message_events (origin, message_id, kind, at, by, text) VALUES ('s', 'm', 'edit', 1, 'u', 'y')", []).unwrap();
        c.execute("DELETE FROM channels WHERE id = 'v1'", []).unwrap();
        for table in ["messages", "message_events"] {
            let n: i64 = c.query_row(&format!("SELECT count(*) FROM {table}"), [], |r| r.get(0)).unwrap();
            assert_eq!(n, 0, "{table} after the channel is gone");
        }
    }

    #[test]
    fn member_keeps_default_perms_after_migration_3() {
        let mut c = schema_2();
        migrate(&mut c).unwrap();
        assert_eq!(role_perms(&c, "member"), singularity_protocol::perm::MEMBER_DEFAULT as i64);
    }

    #[test]
    fn a_schema_2_database_migrates_in_place() {
        let mut c = schema_2();
        migrate(&mut c).unwrap();
        // The data is still there and the new table exists and is empty.
        let e2e: i64 = c.query_row("SELECT e2e FROM channels WHERE id = 'v1'", [], |r| r.get(0)).unwrap();
        assert_eq!(e2e, 1);
        let blocks: i64 = c.query_row("SELECT count(*) FROM whisper_blocks", [], |r| r.get(0)).unwrap();
        assert_eq!(blocks, 0);
    }

    #[test]
    fn migration_11_adds_the_access_and_drops_the_overrides() {
        let mut c = schema_2();
        c.pragma_update(None, "foreign_keys", "ON").unwrap();
        c.execute("INSERT INTO channel_overrides (channel_id, role_id, allow, deny) VALUES ('v1', 'member', 1, 0)", []).unwrap();
        migrate(&mut c).unwrap();
        assert_eq!(meta_get(&c, "schema_version").unwrap().unwrap(), SCHEMA_VERSION.to_string());
        let has = |name: &str| c.query_row("SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE name = ?1)", [name], |r| r.get::<_, bool>(0)).unwrap();
        assert!(!has("channel_overrides") && !has("channel_overrides_channel") && !has("channel_overrides_category"));
        assert!(has("access_roles") && has("access_users"));
        // What existed before is as visible as before: to everyone.
        let access = |table: &str, id: &str| c.query_row(&format!("SELECT access FROM {table} WHERE id = ?1"), [id], |r| r.get::<_, String>(0)).unwrap();
        assert_eq!(access("categories", "c1"), "everyone");
        assert_eq!(access("channels", "v1"), "inherit");
        // Nothing but the known states is stored, and a category never inherits.
        assert!(c.execute("UPDATE categories SET access = 'inherit' WHERE id = 'c1'", []).is_err());
        assert!(c.execute("UPDATE channels SET access = 'deny' WHERE id = 'v1'", []).is_err());
        // The lists go with the role, the member and the target.
        c.execute("INSERT INTO roles (id, name, perms, builtin, rank) VALUES ('r1', 'R', 0, 0, 1)", []).unwrap();
        c.execute("INSERT INTO users (id, name, sign_pub, kem_pub, created_at, last_seen) VALUES ('u1', 'U', x'00', x'00', 0, 0)", []).unwrap();
        let fill = |c: &Connection| {
            for (kind, id) in [("category", "c1"), ("channel", "v1")] {
                c.execute("INSERT OR IGNORE INTO access_roles (target_kind, target_id, role_id) VALUES (?1, ?2, 'r1')", [kind, id]).unwrap();
                c.execute("INSERT OR IGNORE INTO access_users (target_kind, target_id, user_id) VALUES (?1, ?2, 'u1')", [kind, id]).unwrap();
            }
        };
        let count = |c: &Connection, table: &str| c.query_row(&format!("SELECT count(*) FROM {table}"), [], |r| r.get::<_, i64>(0)).unwrap();
        fill(&c);
        assert_eq!((count(&c, "access_roles"), count(&c, "access_users")), (2, 2));
        c.execute("DELETE FROM roles WHERE id = 'r1'", []).unwrap();
        assert_eq!((count(&c, "access_roles"), count(&c, "access_users")), (0, 2));
        c.execute("DELETE FROM users WHERE id = 'u1'", []).unwrap();
        assert_eq!(count(&c, "access_users"), 0);
        c.execute("INSERT INTO roles (id, name, perms, builtin, rank) VALUES ('r1', 'R', 0, 0, 1)", []).unwrap();
        c.execute("INSERT INTO users (id, name, sign_pub, kem_pub, created_at, last_seen) VALUES ('u1', 'U', x'00', x'00', 0, 0)", []).unwrap();
        fill(&c);
        c.execute("DELETE FROM channels WHERE id = 'v1'", []).unwrap();
        assert_eq!((count(&c, "access_roles"), count(&c, "access_users")), (1, 1));
        c.execute("DELETE FROM categories WHERE id = 'c1'", []).unwrap();
        assert_eq!((count(&c, "access_roles"), count(&c, "access_users")), (0, 0));
        assert!(c.execute("INSERT INTO access_roles (target_kind, target_id, role_id) VALUES ('server', 'x', 'r1')", []).is_err());
        // A second run is a no-op.
        migrate(&mut c).unwrap();
    }

    #[test]
    fn migration_12_adds_reactions_and_mentions() {
        // A schema-11 database with a role an operator made, a member and a message.
        let mut c = Connection::open_in_memory().unwrap();
        for (_, sql) in &MIGRATIONS[..11] {
            c.execute_batch(sql).unwrap();
        }
        c.pragma_update(None, "foreign_keys", "ON").unwrap();
        c.execute("INSERT INTO meta (key, value) VALUES ('schema_version', '11')", []).unwrap();
        c.execute("INSERT INTO roles (id, name, perms, builtin, rank) VALUES ('r1', 'R', 9, 0, 1)", []).unwrap();
        c.execute("INSERT INTO categories (id, name, position) VALUES ('c1', 'A', 0)", []).unwrap();
        c.execute("INSERT INTO channels (id, category_id, kind, name, position) VALUES ('t1', 'c1', 'text', 'T', 0)", []).unwrap();
        c.execute("INSERT INTO users (id, name, sign_pub, kem_pub, created_at, last_seen) VALUES ('u1', 'U', x'00', x'00', 0, 0)", []).unwrap();
        c.execute("INSERT INTO messages (origin, id, channel_id, seq, author, at, text, nonce) VALUES ('s', 'm', 't1', 1, 'u1', 0, 'x', 'n')", []).unwrap();
        let before = |id: &str| role_perms(&c, id);
        let (owner, admin, moderator, member) = (before("owner"), before("admin"), before("moderator"), before("member"));
        assert_eq!((owner, member), (1048575, 31));
        migrate(&mut c).unwrap();
        assert_eq!(meta_get(&c, "schema_version").unwrap().unwrap(), SCHEMA_VERSION.to_string());
        // Every built-in role holds the new right (decision D5 c: the
        // member too); a role an operator made is left alone.
        use singularity_protocol::perm;
        let bit = perm::MENTION_ROLES as i64;
        assert_eq!(bit, 1048576, "the migration writes this number");
        // Migration 13 adds MANAGE_ONBOARDING to owner and admin.
        let later = perm::MANAGE_ONBOARDING as i64;
        assert_eq!((role_perms(&c, "owner"), role_perms(&c, "admin")), (owner | bit | later, admin | bit | later));
        assert_eq!((role_perms(&c, "moderator"), role_perms(&c, "member")), (moderator | bit, member | bit));
        assert_eq!((role_perms(&c, "owner"), role_perms(&c, "admin")), (singularity_protocol::perm::ALL as i64, singularity_protocol::perm::ALL as i64));
        assert_eq!((role_perms(&c, "moderator"), role_perms(&c, "member")), (perm::MODERATOR_DEFAULT as i64, perm::MEMBER_DEFAULT as i64));
        assert_eq!(role_perms(&c, "r1"), 9);
        let has = |kind: &str, name: &str| c.query_row("SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE type = ?1 AND name = ?2)", [kind, name], |r| r.get::<_, bool>(0)).unwrap();
        assert!(has("table", "reactions") && has("table", "mentions") && has("index", "mentions_user_channel"));
        // The old message has no honoured mentions.
        let mentions: Option<String> = c.query_row("SELECT mentions FROM messages WHERE id = 'm'", [], |r| r.get(0)).unwrap();
        assert_eq!(mentions, None);
        let count = |c: &Connection, table: &str| c.query_row(&format!("SELECT count(*) FROM {table}"), [], |r| r.get::<_, i64>(0)).unwrap();
        let fill = |c: &Connection| {
            c.execute("INSERT INTO reactions (origin, message_id, emoji, user_id, at) VALUES ('s', 'm', '👍', 'u1', 1)", []).unwrap();
            // A member that left (or never existed here) keeps its reaction.
            c.execute("INSERT INTO reactions (origin, message_id, emoji, user_id, at) VALUES ('s', 'm', '👍', 'gone', 2)", []).unwrap();
            c.execute("INSERT INTO mentions (user_id, channel_id, origin, message_id, seq, broad) VALUES ('u1', 't1', 's', 'm', 1, 0)", []).unwrap();
        };
        fill(&c);
        // One reaction per member and emoji, one mention row per member and message.
        assert!(c.execute("INSERT INTO reactions (origin, message_id, emoji, user_id, at) VALUES ('s', 'm', '👍', 'u1', 3)", []).is_err());
        assert!(c.execute("INSERT INTO mentions (user_id, channel_id, origin, message_id, seq, broad) VALUES ('u1', 't1', 's', 'm', 1, 1)", []).is_err());
        assert!(c.execute("INSERT INTO mentions (user_id, channel_id, origin, message_id, seq, broad) VALUES ('u1', 't1', 's', 'm', 1, 2)", []).is_err(), "broad is 0 or 1");
        // Neither exists without its message, and a mention not without its member.
        assert!(c.execute("INSERT INTO reactions (origin, message_id, emoji, user_id, at) VALUES ('s', 'nope', '👍', 'u1', 1)", []).is_err());
        assert!(c.execute("INSERT INTO mentions (user_id, channel_id, origin, message_id, seq, broad) VALUES ('nope', 't1', 's', 'm', 1, 0)", []).is_err());
        // The mention rows go with the member, both go with the channel's messages.
        c.execute("DELETE FROM users WHERE id = 'u1'", []).unwrap();
        assert_eq!((count(&c, "reactions"), count(&c, "mentions")), (2, 0));
        c.execute("INSERT INTO users (id, name, sign_pub, kem_pub, created_at, last_seen) VALUES ('u1', 'U', x'00', x'00', 0, 0)", []).unwrap();
        c.execute("DELETE FROM reactions", []).unwrap();
        fill(&c);
        c.execute("DELETE FROM channels WHERE id = 't1'", []).unwrap();
        assert_eq!((count(&c, "messages"), count(&c, "reactions"), count(&c, "mentions")), (0, 0, 0));
        // A second run is a no-op.
        migrate(&mut c).unwrap();
        assert_eq!(role_perms(&c, "member"), perm::MEMBER_DEFAULT as i64);
    }

    #[test]
    fn migration_13_adds_the_questions_and_the_onboarding_right() {
        // A schema-12 database with a role an operator made and a member.
        let mut c = Connection::open_in_memory().unwrap();
        for (_, sql) in &MIGRATIONS[..12] {
            c.execute_batch(sql).unwrap();
        }
        c.pragma_update(None, "foreign_keys", "ON").unwrap();
        c.execute("INSERT INTO meta (key, value) VALUES ('schema_version', '12')", []).unwrap();
        c.execute("INSERT INTO roles (id, name, perms, builtin, rank) VALUES ('r1', 'R', 9, 0, 0)", []).unwrap();
        c.execute("INSERT INTO users (id, name, sign_pub, kem_pub, created_at, last_seen) VALUES ('u1', 'U', x'00', x'00', 0, 0)", []).unwrap();
        let before = |id: &str| role_perms(&c, id);
        let (owner, admin, moderator, member) = (before("owner"), before("admin"), before("moderator"), before("member"));
        migrate(&mut c).unwrap();
        assert_eq!(meta_get(&c, "schema_version").unwrap().unwrap(), SCHEMA_VERSION.to_string());
        use singularity_protocol::perm;
        let bit = perm::MANAGE_ONBOARDING as i64;
        assert_eq!(bit, 2097152, "the migration writes this number");
        // Owner and admin hold the new right, nobody else does.
        assert_eq!((role_perms(&c, "owner"), role_perms(&c, "admin")), (owner | bit, admin | bit));
        assert_eq!((role_perms(&c, "owner"), role_perms(&c, "admin")), (perm::ALL as i64, perm::ALL as i64));
        assert_eq!((role_perms(&c, "moderator"), role_perms(&c, "member"), role_perms(&c, "r1")), (moderator, member, 9));
        assert_eq!(role_perms(&c, "moderator") & bit, 0);
        // No role is marked, and the questions start at revision 0, empty.
        let marked: i64 = c.query_row("SELECT count(*) FROM roles WHERE self_assign != 0", [], |r| r.get(0)).unwrap();
        assert_eq!(marked, 0);
        assert_eq!(meta_get(&c, "questions_rev").unwrap().unwrap(), "0");
        let count = |c: &Connection, table: &str| c.query_row(&format!("SELECT count(*) FROM {table}"), [], |r| r.get::<_, i64>(0)).unwrap();
        for table in ["questions", "answers", "answer_roles", "user_answers"] {
            assert_eq!(count(&c, table), 0, "{table}");
        }
        let fill = |c: &Connection| {
            c.execute("INSERT INTO questions (id, position, title, hint, multi, at_join) VALUES ('q1', 0, 'Spiel', '', 1, 0)", []).unwrap();
            c.execute("INSERT INTO answers (id, question_id, position, title, hint) VALUES ('a1', 'q1', 0, 'WoW', '')", []).unwrap();
            c.execute("INSERT INTO answer_roles (answer_id, role_id) VALUES ('a1', 'r1')", []).unwrap();
            c.execute("INSERT INTO user_answers (user_id, answer_id) VALUES ('u1', 'a1')", []).unwrap();
        };
        fill(&c);
        // Nothing points into the void, and nothing is there twice.
        assert!(c.execute("INSERT INTO answers (id, question_id, position, title, hint) VALUES ('a2', 'nope', 0, 'X', '')", []).is_err());
        assert!(c.execute("INSERT INTO answer_roles (answer_id, role_id) VALUES ('a1', 'nope')", []).is_err());
        assert!(c.execute("INSERT INTO answer_roles (answer_id, role_id) VALUES ('a1', 'r1')", []).is_err());
        assert!(c.execute("INSERT INTO user_answers (user_id, answer_id) VALUES ('nope', 'a1')", []).is_err());
        assert!(c.execute("INSERT INTO user_answers (user_id, answer_id) VALUES ('u1', 'a1')", []).is_err());
        // A deleted role leaves the answers; a deleted member its choice.
        c.execute("DELETE FROM roles WHERE id = 'r1'", []).unwrap();
        assert_eq!((count(&c, "answers"), count(&c, "answer_roles")), (1, 0));
        c.execute("DELETE FROM users WHERE id = 'u1'", []).unwrap();
        assert_eq!(count(&c, "user_answers"), 0);
        // A question takes its answers, their roles and the choices along.
        c.execute("INSERT INTO roles (id, name, perms, builtin, rank) VALUES ('r1', 'R', 9, 0, 0)", []).unwrap();
        c.execute("INSERT INTO users (id, name, sign_pub, kem_pub, created_at, last_seen) VALUES ('u1', 'U', x'00', x'00', 0, 0)", []).unwrap();
        c.execute("DELETE FROM questions", []).unwrap();
        fill(&c);
        c.execute("DELETE FROM questions WHERE id = 'q1'", []).unwrap();
        for table in ["questions", "answers", "answer_roles", "user_answers"] {
            assert_eq!(count(&c, table), 0, "{table} after the question is gone");
        }
        // A second run is a no-op.
        migrate(&mut c).unwrap();
        assert_eq!(role_perms(&c, "owner"), perm::ALL as i64);
    }

    #[test]
    fn migration_14_adds_the_rules_and_nobody_waits() {
        // A schema-13 database with two members, one of them gone, and a question.
        let mut c = Connection::open_in_memory().unwrap();
        for (_, sql) in &MIGRATIONS[..13] {
            c.execute_batch(sql).unwrap();
        }
        c.pragma_update(None, "foreign_keys", "ON").unwrap();
        c.execute("INSERT INTO meta (key, value) VALUES ('schema_version', '13')", []).unwrap();
        c.execute("INSERT INTO users (id, name, sign_pub, kem_pub, created_at, last_seen) VALUES ('u1', 'U', x'00', x'00', 5, 5)", []).unwrap();
        c.execute("INSERT INTO users (id, name, sign_pub, kem_pub, created_at, last_seen, left_at) VALUES ('u2', 'V', x'01', x'01', 7, 7, 8)", []).unwrap();
        c.execute("INSERT INTO questions (id, position, title, hint, multi, at_join) VALUES ('q1', 0, 'Spiel', '', 1, 1)", []).unwrap();
        migrate(&mut c).unwrap();
        assert_eq!(meta_get(&c, "schema_version").unwrap().unwrap(), SCHEMA_VERSION.to_string());
        // Nobody waits, everyone counts as admitted when it came.
        let rows: Vec<(String, i64, Option<i64>)> = {
            let mut s = c.prepare("SELECT id, pending, admitted_at FROM users ORDER BY id").unwrap();
            let rows = s.query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?))).unwrap().collect::<Result<_, _>>().unwrap();
            rows
        };
        assert_eq!(rows, vec![("u1".into(), 0, Some(5)), ("u2".into(), 0, Some(7))]);
        let required: i64 = c.query_row("SELECT required FROM questions WHERE id = 'q1'", [], |r| r.get(0)).unwrap();
        assert_eq!(required, 0);
        // The rules are off, the clean-up waits 7 days.
        assert_eq!(meta_get(&c, "rules_current").unwrap(), None);
        assert_eq!(meta_get(&c, "pending_days").unwrap().unwrap(), "7");
        let count = |c: &Connection, table: &str| c.query_row(&format!("SELECT count(*) FROM {table}"), [], |r| r.get::<_, i64>(0)).unwrap();
        assert_eq!((count(&c, "rule_versions"), count(&c, "rule_consents")), (0, 0));
        // A consent names no member: it outlives the users row.
        c.execute("INSERT INTO rule_consents (sign_pub, fingerprint, version, at) VALUES (x'00', 'AAAA', 1, 9)", []).unwrap();
        c.execute("DELETE FROM users WHERE id = 'u1'", []).unwrap();
        assert_eq!(count(&c, "rule_consents"), 1);
        assert!(c.execute("UPDATE users SET pending = 2 WHERE id = 'u2'", []).is_err());
        let has = |kind: &str, name: &str| c.query_row("SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE type = ?1 AND name = ?2)", [kind, name], |r| r.get::<_, bool>(0)).unwrap();
        assert!(has("index", "rule_consents_fingerprint"));
        // A second run is a no-op.
        migrate(&mut c).unwrap();
        assert_eq!(count(&c, "rule_consents"), 1);
    }

    #[test]
    fn migration_15_adds_the_deadline_and_sets_none() {
        assert_eq!(SCHEMA_VERSION, 15);
        let mut c = Connection::open_in_memory().unwrap();
        for (_, sql) in &MIGRATIONS[..14] {
            c.execute_batch(sql).unwrap();
        }
        c.pragma_update(None, "foreign_keys", "ON").unwrap();
        c.execute("INSERT INTO meta (key, value) VALUES ('schema_version', '14')", []).unwrap();
        c.execute("INSERT INTO rule_versions (version, text, at, by_name) VALUES (1, 'R', 5, 'O')", []).unwrap();
        c.execute("INSERT INTO meta (key, value) VALUES ('rules_current', '1')", []).unwrap();
        migrate(&mut c).unwrap();
        assert_eq!(meta_get(&c, "schema_version").unwrap().unwrap(), "15");
        // A version of before asks new members only, and nothing was carried out.
        let due: Option<i64> = c.query_row("SELECT due_at FROM rule_versions WHERE version = 1", [], |r| r.get(0)).unwrap();
        assert_eq!(due, None);
        assert_eq!(meta_get(&c, "rules_enforced").unwrap(), None);
        // A second run is a no-op.
        migrate(&mut c).unwrap();
        assert_eq!(meta_get(&c, "rules_current").unwrap().unwrap(), "1");
    }

    #[test]
    fn test_conn_is_migrated() {
        let (_dir, conn) = test_conn();
        let n: i64 = conn.query_row("SELECT count(*) FROM roles", [], |r| r.get(0)).unwrap();
        assert_eq!(n, 4);
        // Migration 9 writes numbers: they must be the protocol's constants.
        use singularity_protocol::{perm, RANK_ADMIN, RANK_MODERATOR, RANK_OWNER};
        let row = |id: &str| conn.query_row("SELECT perms, rank FROM roles WHERE id = ?1", [id], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, i64>(1)?))).unwrap();
        assert_eq!(row("owner"), (singularity_protocol::perm::ALL as i64, RANK_OWNER as i64));
        assert_eq!(row("admin"), (singularity_protocol::perm::ALL as i64, RANK_ADMIN as i64));
        assert_eq!(row("moderator"), (perm::MODERATOR_DEFAULT as i64, RANK_MODERATOR as i64));
        assert_eq!(row("member"), (perm::MEMBER_DEFAULT as i64, 0));
    }

    #[tokio::test]
    async fn call_runs_on_one_thread_and_returns_values() {
        let dir = tempfile::tempdir().unwrap();
        let db = Db::open(dir.path(), Some(KEY_A)).unwrap();
        let a = db.call(|_| Ok(thread::current().id())).await.unwrap();
        let b = db.call(|_| Ok(thread::current().id())).await.unwrap();
        assert_eq!(a, b);
        assert_ne!(a, thread::current().id());
        assert!(db.call(|_| -> Result<()> { bail!("boom") }).await.is_err());
    }
}
