//! Files attached to messages: where the bytes live, how they are sealed,
//! and the one-time tickets that let a member send or fetch one over HTTP.
//!
//! A member asks over its authenticated WebSocket (`FileBegin`, `FileGet`)
//! and gets a ticket: a random token that names one file and one direction
//! and works once, for a few minutes. The HTTP paths know nothing else:
//! without a ticket they answer 404 and touch nothing.
//!
//! On disk a file is `<data dir>/files/<id>`: 12 random bytes, then the
//! content sealed with ChaCha20-Poly1305 under a key derived from
//! `DATA_KEY` and the file id (the id is also the associated data, so a
//! file cannot be swapped for another one). Without `DATA_KEY` (dev mode)
//! the bytes are stored as they are. The operator holds `DATA_KEY`: this
//! protects a stolen volume, not the content from the operator.
//!
//! A whole file is held in memory while it is transferred. At most
//! [`TRANSFERS`] transfers run at a time, and a transfer keeps its place
//! until its last byte is handed over or it is given up (a download that
//! the reader does not take, an upload that does not arrive: see
//! [`transfer_time`] and [`SEND_STALL`]). An upload holds the received
//! bytes and their sealed copy, a download one copy: the bound is
//! `TRANSFERS` times twice the configured file size.

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use axum::body::Body;
use axum::extract::{Path as UrlPath, State};
use axum::http::{header, HeaderValue, StatusCode};
use axum::response::{IntoResponse, Response};
use bytes::Bytes;
use chacha20poly1305::aead::{AeadInPlace, KeyInit};
use chacha20poly1305::{ChaCha20Poly1305, Key, Nonce, Tag};
use futures::Stream;
use hkdf::Hkdf;
use rand::RngCore;
use sha2::Sha256;
use singularity_protocol::sniff_image;
use tokio::sync::{mpsc, Notify, OwnedSemaphorePermit, Semaphore};

use crate::store;
use crate::ws::AppState;

/// How long a ticket works.
pub const TICKET_TTL: Duration = Duration::from_secs(5 * 60);
/// Transfers (uploads and downloads) that run at the same time.
pub const TRANSFERS: usize = 4;
/// Unattached files older than this are removed (seconds).
pub const UNATTACHED_TTL_SECS: i64 = 15 * 60;
/// How often the sweeper runs without being asked.
pub const SWEEP_EVERY: Duration = Duration::from_secs(60);
/// Tickets kept at most; beyond that the oldest are dropped.
const MAX_TICKETS: usize = 4096;
const NONCE_LEN: usize = 12;
const TAG_LEN: usize = 16;
/// A download goes out in pieces of this size.
const SEND_PIECE: usize = 64 * 1024;
/// A reader that takes no piece for this long is given up.
pub const SEND_STALL: Duration = Duration::from_secs(20);
/// What every transfer gets, whatever its size.
const TRANSFER_GRACE: Duration = Duration::from_secs(30);
/// The slowest line a transfer is waited for (bytes per second).
const TRANSFER_MIN_RATE: u64 = 32 * 1024;

/// How long a transfer of `size` bytes may take before it loses its place:
/// a place held without end would lock everybody else out.
pub fn transfer_time(size: u64) -> Duration {
    TRANSFER_GRACE + Duration::from_secs(size / TRANSFER_MIN_RATE)
}
const KDF_SALT: &[u8] = b"subraum-singularity-files-v1";

/// What a ticket allows.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Ticket {
    /// Store exactly `size` bytes as file `file_id`.
    Up { file_id: String, size: u64 },
    /// Read file `file_id`.
    Down { file_id: String },
}

pub struct Files {
    dir: PathBuf,
    /// `DATA_KEY` as given; `None`: stored unsealed (dev mode).
    data_key: Option<String>,
    tickets: Mutex<HashMap<String, (Ticket, Instant)>>,
    slots: Arc<Semaphore>,
    /// Bytes one file may have, and all files together.
    pub max_file: u64,
    pub max_total: u64,
    /// Wakes the sweeper (after a deletion).
    pub sweep_now: Notify,
}

impl Files {
    pub fn new(data_dir: &std::path::Path, data_key: Option<String>, max_file: u64, max_total: u64) -> std::io::Result<Files> {
        let dir = data_dir.join("files");
        std::fs::create_dir_all(&dir)?;
        Ok(Files { dir, data_key, tickets: Mutex::default(), slots: Arc::new(Semaphore::new(TRANSFERS)), max_file, max_total, sweep_now: Notify::new() })
    }

    /// A fresh one-time token for `ticket`.
    pub fn mint(&self, ticket: Ticket, now: Instant) -> String {
        let mut raw = [0u8; 32];
        rand::rngs::OsRng.fill_bytes(&mut raw);
        let token = hex::encode(raw);
        let mut t = self.tickets.lock().unwrap();
        t.retain(|_, (_, until)| *until > now);
        if t.len() >= MAX_TICKETS {
            if let Some(oldest) = t.iter().min_by_key(|(_, (_, until))| *until).map(|(k, _)| k.clone()) {
                t.remove(&oldest);
            }
        }
        t.insert(token.clone(), (ticket, now + TICKET_TTL));
        token
    }

    /// Takes the ticket of `token` if it exists and has not expired. It is
    /// gone afterwards, whatever the caller does with it.
    pub fn take(&self, token: &str, now: Instant) -> Option<Ticket> {
        let (ticket, until) = self.tickets.lock().unwrap().remove(token)?;
        (until > now).then_some(ticket)
    }

    /// Only ids this server made are ever turned into a path.
    fn path(&self, file_id: &str) -> Option<PathBuf> {
        let plain = !file_id.is_empty() && file_id.len() <= 64 && file_id.bytes().all(|b| b.is_ascii_hexdigit() || b == b'-');
        plain.then(|| self.dir.join(file_id))
    }

    fn cipher(&self, file_id: &str) -> Option<ChaCha20Poly1305> {
        let key = self.data_key.as_ref()?;
        let mut out = [0u8; 32];
        Hkdf::<Sha256>::new(Some(KDF_SALT), key.as_bytes()).expand(file_id.as_bytes(), &mut out).expect("32 bytes is a valid HKDF length");
        Some(ChaCha20Poly1305::new(Key::from_slice(&out)))
    }

    /// The bytes as they go to disk: one buffer, sealed in place.
    fn seal(&self, file_id: &str, plain: &[u8]) -> Vec<u8> {
        let Some(cipher) = self.cipher(file_id) else { return plain.to_vec() };
        let mut nonce = [0u8; NONCE_LEN];
        rand::rngs::OsRng.fill_bytes(&mut nonce);
        let mut out = Vec::with_capacity(NONCE_LEN + plain.len() + TAG_LEN);
        out.extend_from_slice(&nonce);
        out.extend_from_slice(plain);
        let tag = cipher.encrypt_in_place_detached(Nonce::from_slice(&nonce), file_id.as_bytes(), &mut out[NONCE_LEN..]).expect("sealing in memory cannot fail");
        out.extend_from_slice(&tag);
        out
    }

    /// The content of what is on disk, opened in place; `None` if it does
    /// not open (wrong key, another file's bytes, damaged).
    fn open(&self, file_id: &str, mut stored: Vec<u8>) -> Option<Vec<u8>> {
        let Some(cipher) = self.cipher(file_id) else { return Some(stored) };
        if stored.len() < NONCE_LEN + TAG_LEN {
            return None;
        }
        let end = stored.len() - TAG_LEN;
        let (head, tag) = stored.split_at_mut(end);
        let (nonce, content) = head.split_at_mut(NONCE_LEN);
        cipher.decrypt_in_place_detached(Nonce::from_slice(nonce), file_id.as_bytes(), content, Tag::from_slice(tag)).ok()?;
        stored.truncate(end);
        stored.drain(..NONCE_LEN);
        Some(stored)
    }

    /// Stores `plain` as `file_id` (written beside and renamed, so a file
    /// is whole or absent).
    pub async fn write(&self, file_id: &str, plain: &[u8]) -> std::io::Result<()> {
        let path = self.path(file_id).ok_or_else(|| std::io::Error::other("bad file id"))?;
        let tmp = path.with_extension("part");
        tokio::fs::write(&tmp, self.seal(file_id, plain)).await?;
        tokio::fs::rename(&tmp, &path).await
    }

    pub async fn read(&self, file_id: &str) -> Option<Vec<u8>> {
        let stored = tokio::fs::read(self.path(file_id)?).await.ok()?;
        self.open(file_id, stored)
    }

    /// Removes every file on disk that `keep` does not name (also
    /// leftovers of interrupted writes). Returns how many went.
    pub async fn remove_except(&self, keep: &std::collections::HashSet<String>) -> usize {
        let mut gone = 0;
        let Ok(mut dir) = tokio::fs::read_dir(&self.dir).await else { return 0 };
        while let Ok(Some(e)) = dir.next_entry().await {
            let name = e.file_name().to_string_lossy().into_owned();
            if !keep.contains(&name) && tokio::fs::remove_file(e.path()).await.is_ok() {
                gone += 1;
            }
        }
        gone
    }
}

/// One sweep: unattached files that are too old lose their row, then every
/// file on disk without a row is removed (that covers deleted messages,
/// deleted channels and uploads nobody finished).
pub(crate) async fn sweep(st: &AppState) {
    let now = crate::unix_now();
    let kept = st.db.call(move |c| Ok(store::sweep_files(c, now - UNATTACHED_TTL_SECS)?)).await;
    match kept {
        Ok(keep) => {
            let gone = st.files.remove_except(&keep).await;
            if gone > 0 {
                tracing::debug!("files: removed {gone} from disk");
            }
        }
        Err(e) => tracing::warn!("files: sweep: {e:#}"),
    }
}

/// Sweeps every [`SWEEP_EVERY`] and whenever asked, until shutdown.
pub(crate) async fn sweep_loop(st: Arc<AppState>) {
    let mut stop = st.shutdown.clone();
    loop {
        sweep(&st).await;
        tokio::select! {
            // Shutdown, or the sender is gone: either way this is over.
            _ = stop.changed() => break,
            _ = tokio::time::sleep(SWEEP_EVERY) => {}
            _ = st.files.sweep_now.notified() => {}
        }
    }
}

/// `content` in pieces, for the body of a download. The place `slot` and
/// the content are held by a task of their own and go when the reader took
/// the last piece, went away, took no piece for `stall`, or `total` is
/// over. A piece is a copy, so what is still on its way to the socket
/// keeps no more than itself alive. Given up early, the stream ends short
/// of the announced length and the connection fails for the reader.
fn pieces(content: Vec<u8>, slot: OwnedSemaphorePermit, stall: Duration, total: Duration) -> impl Stream<Item = std::io::Result<Bytes>> + Send + 'static {
    let (tx, rx) = mpsc::channel::<Bytes>(1);
    tokio::spawn(async move {
        let _slot = slot;
        let end = tokio::time::Instant::now() + total;
        for piece in content.chunks(SEND_PIECE) {
            let until = end.min(tokio::time::Instant::now() + stall);
            if !matches!(tokio::time::timeout_at(until, tx.send(Bytes::copy_from_slice(piece))).await, Ok(Ok(()))) {
                return;
            }
        }
        // The last piece lies in the channel, which holds one: room in it
        // means the reader took the piece. The place is kept until then
        // (or until the reader went away), and the body ends after it.
        let _ = tokio::time::timeout_at(end.min(tokio::time::Instant::now() + stall), tx.reserve()).await;
    });
    futures::stream::unfold(rx, |mut rx| async move { rx.recv().await.map(|piece| (Ok(piece), rx)) })
}

fn plain(status: StatusCode) -> Response {
    status.into_response()
}

/// `PUT /files/up/<token>`: the bytes of an announced file. Exactly the
/// announced size, or nothing is stored.
pub(crate) async fn upload(State(st): State<Arc<AppState>>, UrlPath(token): UrlPath<String>, body: Body) -> Response {
    let Some(Ticket::Up { file_id, size }) = st.files.take(&token, Instant::now()) else { return plain(StatusCode::NOT_FOUND) };
    let Ok(_slot) = st.files.slots.acquire().await else { return plain(StatusCode::SERVICE_UNAVAILABLE) };
    // One byte more than announced is already too much, and an upload
    // that does not arrive in its time gives its place back.
    let bytes = match tokio::time::timeout(transfer_time(size), axum::body::to_bytes(body, size as usize)).await {
        Ok(Ok(b)) => b,
        Ok(Err(_)) => return plain(StatusCode::PAYLOAD_TOO_LARGE),
        Err(_) => return plain(StatusCode::REQUEST_TIMEOUT),
    };
    if bytes.len() as u64 != size {
        return plain(StatusCode::BAD_REQUEST);
    }
    let image = sniff_image(&bytes[..bytes.len().min(16)]).map(String::from);
    if let Err(e) = st.files.write(&file_id, &bytes).await {
        tracing::warn!("files: storing {file_id}: {e}");
        return plain(StatusCode::INTERNAL_SERVER_ERROR);
    }
    let id = file_id.clone();
    match st.db.call(move |c| Ok(store::file_stored(c, &id, image.as_deref()))).await {
        Ok(Ok(())) => plain(StatusCode::NO_CONTENT),
        // Announced too long ago and swept meanwhile: the bytes go with the next sweep.
        _ => {
            st.files.sweep_now.notify_one();
            plain(StatusCode::GONE)
        }
    }
}

/// `GET /files/dl/<token>`: the content of one file, as an attachment of
/// an opaque type. The client knows from the message what it is; a browser
/// that got hold of the address would only ever download it.
pub(crate) async fn download(State(st): State<Arc<AppState>>, UrlPath(token): UrlPath<String>) -> Response {
    let Some(Ticket::Down { file_id }) = st.files.take(&token, Instant::now()) else { return plain(StatusCode::NOT_FOUND) };
    let Ok(slot) = st.files.slots.clone().acquire_owned().await else { return plain(StatusCode::SERVICE_UNAVAILABLE) };
    let Some(bytes) = st.files.read(&file_id).await else { return plain(StatusCode::NOT_FOUND) };
    let len = bytes.len() as u64;
    // The place is kept until the content is out, not until this returns.
    let mut res = Response::new(Body::from_stream(pieces(bytes, slot, SEND_STALL, transfer_time(len))));
    let h = res.headers_mut();
    h.insert(header::CONTENT_LENGTH, HeaderValue::from(len));
    h.insert(header::CONTENT_TYPE, HeaderValue::from_static("application/octet-stream"));
    h.insert(header::CONTENT_DISPOSITION, HeaderValue::from_static("attachment"));
    h.insert(header::X_CONTENT_TYPE_OPTIONS, HeaderValue::from_static("nosniff"));
    h.insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    res
}

#[cfg(test)]
mod tests {
    use super::*;

    fn files(key: Option<&str>) -> (tempfile::TempDir, Files) {
        let dir = tempfile::tempdir().unwrap();
        let f = Files::new(dir.path(), key.map(String::from), 1000, 10_000).unwrap();
        (dir, f)
    }

    #[test]
    fn a_ticket_works_once_and_only_for_a_while() {
        let (_d, f) = files(None);
        let t0 = Instant::now();
        let up = f.mint(Ticket::Up { file_id: "a".into(), size: 3 }, t0);
        let down = f.mint(Ticket::Down { file_id: "a".into() }, t0);
        assert!(up.len() == 64 && up != down);
        assert_eq!(f.take("nope", t0), None);
        assert_eq!(f.take(&up, t0), Some(Ticket::Up { file_id: "a".into(), size: 3 }));
        assert_eq!(f.take(&up, t0), None, "used");
        assert_eq!(f.take(&down, t0 + TICKET_TTL), None, "expired, and gone with the try");
        assert_eq!(f.take(&down, t0), None);
        // Expired tickets do not pile up.
        for _ in 0..10 {
            f.mint(Ticket::Down { file_id: "b".into() }, t0);
        }
        f.mint(Ticket::Down { file_id: "c".into() }, t0 + TICKET_TTL * 2);
        assert_eq!(f.tickets.lock().unwrap().len(), 1);
    }

    #[tokio::test]
    async fn content_is_sealed_on_disk_and_bound_to_its_id() {
        let (d, f) = files(Some("0123456789abcdef"));
        let id = "0f3a-aa";
        f.write(id, b"geheimer Inhalt").await.unwrap();
        let on_disk = std::fs::read(d.path().join("files").join(id)).unwrap();
        assert_eq!(on_disk.len(), NONCE_LEN + 15 + 16);
        assert!(!on_disk.windows(7).any(|w| w == b"geheime"));
        assert_eq!(f.read(id).await.as_deref(), Some(&b"geheimer Inhalt"[..]));
        // The same bytes under another id do not open, nor damaged ones, nor with another key.
        std::fs::copy(d.path().join("files").join(id), d.path().join("files").join("0f3a-bb")).unwrap();
        assert_eq!(f.read("0f3a-bb").await, None);
        let mut bad = on_disk.clone();
        *bad.last_mut().unwrap() ^= 1;
        assert_eq!(f.open(id, bad), None);
        assert_eq!(f.open(id, on_disk[..5].to_vec()), None);
        assert_eq!(f.open(id, on_disk[..NONCE_LEN + TAG_LEN - 1].to_vec()), None);
        let other = Files::new(d.path(), Some("fedcba9876543210".into()), 1, 1).unwrap();
        assert_eq!(other.read(id).await, None);
        // Two writes of the same content differ on disk (fresh nonce).
        assert_ne!(f.seal(id, b"x"), f.seal(id, b"x"));
    }

    #[tokio::test]
    async fn without_a_data_key_content_is_stored_as_it_is() {
        let (d, f) = files(None);
        f.write("aa", b"offen").await.unwrap();
        assert_eq!(std::fs::read(d.path().join("files/aa")).unwrap(), b"offen");
        assert_eq!(f.read("aa").await.as_deref(), Some(&b"offen"[..]));
    }

    #[tokio::test]
    async fn only_plain_ids_become_paths_and_unknown_files_are_swept() {
        let (d, f) = files(None);
        for bad in ["", "../x", "a/b", "a.b", "a b", &"a".repeat(65)] {
            assert!(f.write(bad, b"x").await.is_err(), "{bad:?}");
            assert_eq!(f.read(bad).await, None);
        }
        f.write("aa", b"1").await.unwrap();
        f.write("bb", b"2").await.unwrap();
        std::fs::write(d.path().join("files/cc.part"), b"half").unwrap();
        let keep = std::collections::HashSet::from(["aa".to_string()]);
        assert_eq!(f.remove_except(&keep).await, 2);
        assert_eq!(f.read("aa").await.as_deref(), Some(&b"1"[..]));
        assert_eq!(f.read("bb").await, None);
        assert!(!d.path().join("files/cc.part").exists());
    }

    fn slots(n: usize) -> (Arc<Semaphore>, OwnedSemaphorePermit) {
        let s = Arc::new(Semaphore::new(n));
        let p = s.clone().try_acquire_owned().unwrap();
        (s, p)
    }

    async fn freed(s: &Semaphore, n: usize) {
        let t0 = Instant::now();
        while s.available_permits() != n {
            assert!(t0.elapsed() < Duration::from_secs(5), "the place was not given back");
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
    }

    #[tokio::test]
    async fn a_download_keeps_its_place_until_the_reader_has_everything() {
        use futures::StreamExt;
        let content: Vec<u8> = (0..SEND_PIECE * 3 + 7).map(|i| i as u8).collect();
        let (s, p) = slots(1);
        let mut body = Box::pin(pieces(content.clone(), p, Duration::from_secs(5), Duration::from_secs(5)));
        let mut got = Vec::new();
        let mut n = 0;
        while let Some(piece) = body.next().await {
            let piece = piece.unwrap();
            assert!(piece.len() <= SEND_PIECE);
            got.extend_from_slice(&piece);
            n += 1;
            if n < 4 {
                // Pieces are still to come: the place is taken.
                tokio::time::sleep(Duration::from_millis(30)).await;
                assert_eq!(s.available_permits(), 0, "after piece {n}");
            }
        }
        assert_eq!(n, 4);
        assert_eq!(got, content);
        freed(&s, 1).await;
        // Nothing to send is nothing to wait for.
        let (s, p) = slots(1);
        let mut body = Box::pin(pieces(Vec::new(), p, Duration::from_secs(5), Duration::from_secs(5)));
        assert!(body.next().await.is_none());
        freed(&s, 1).await;
    }

    #[tokio::test]
    async fn a_reader_that_stops_or_goes_away_loses_the_place() {
        use futures::StreamExt;
        let content = vec![7u8; SEND_PIECE * 4];
        // Takes one piece, then nothing: given up after the stall time, and
        // the body ends short of the content.
        let (s, p) = slots(1);
        let mut body = Box::pin(pieces(content.clone(), p, Duration::from_millis(80), Duration::from_secs(5)));
        assert_eq!(body.next().await.unwrap().unwrap().len(), SEND_PIECE);
        assert_eq!(s.available_permits(), 0);
        freed(&s, 1).await;
        let mut rest = 0;
        while let Some(piece) = body.next().await {
            rest += piece.unwrap().len();
        }
        assert!(rest < SEND_PIECE * 3, "the body ended early: {rest}");
        // Reads steadily but too slowly for the whole: given up at the total time.
        let (s, p) = slots(1);
        let mut body = Box::pin(pieces(content.clone(), p, Duration::from_secs(5), Duration::from_millis(120)));
        let mut got = 0;
        while let Some(piece) = body.next().await {
            got += piece.unwrap().len();
            tokio::time::sleep(Duration::from_millis(70)).await;
        }
        assert!(got < content.len(), "cut off: {got}");
        freed(&s, 1).await;
        // Gone (the connection closed): the place is free at once.
        let (s, p) = slots(1);
        let mut body = Box::pin(pieces(content, p, Duration::from_secs(5), Duration::from_secs(5)));
        assert!(body.next().await.is_some());
        drop(body);
        freed(&s, 1).await;
    }

    #[test]
    fn a_transfer_gets_time_by_its_size() {
        assert_eq!(transfer_time(0), TRANSFER_GRACE);
        assert_eq!(transfer_time(25 * 1024 * 1024), TRANSFER_GRACE + Duration::from_secs(800));
        assert!(transfer_time(512 * 1024 * 1024) < Duration::from_secs(5 * 3600));
    }

    #[test]
    fn sealing_in_place_keeps_the_stored_form() {
        // nonce ‖ sealed content ‖ tag, as written by earlier versions: a
        // file stored before this change opens, and an empty one works.
        use chacha20poly1305::aead::{Aead, Payload};
        let (_d, f) = files(Some("0123456789abcdef"));
        let id = "0f3a-aa";
        let nonce = [5u8; NONCE_LEN];
        let old = f.cipher(id).unwrap().encrypt(Nonce::from_slice(&nonce), Payload { msg: b"alt", aad: id.as_bytes() }).unwrap();
        assert_eq!(f.open(id, [&nonce[..], &old].concat()).as_deref(), Some(&b"alt"[..]));
        let now = f.seal(id, b"neu");
        let (n, sealed) = now.split_at(NONCE_LEN);
        assert_eq!(f.cipher(id).unwrap().decrypt(Nonce::from_slice(n), Payload { msg: sealed, aad: id.as_bytes() }).unwrap(), b"neu");
        assert_eq!(f.open(id, f.seal(id, b"")).as_deref(), Some(&b""[..]));
    }
}
