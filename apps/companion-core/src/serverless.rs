//! Serverless 1:1 mode — NO InitConnection server. Two peers exchange the SDP
//! offer/answer as base64 copy-paste codes (out-of-band: Discord, etc.). Uses
//! public STUN for NAT; no TURN (no creds server) → hard-NAT pairs can't relay.
//! Encryption is unchanged: DTLS-SRTP audio + DTLS-SCTP chat.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{SystemTime, UNIX_EPOCH};

use anyhow::{anyhow, Result};
use base64::{engine::general_purpose::STANDARD, Engine as _};
use bytes::Bytes;
use crate::audio;
use protocol::ChatMsg;
use tokio::sync::mpsc::UnboundedSender;
use webrtc::data_channel::DataChannelEvent;
use webrtc::media_stream::track_remote::{TrackRemote, TrackRemoteEvent};
use webrtc::peer_connection::{RTCPeerConnectionState, RTCSessionDescription};

use crate::pc::{AudioOut, Conn, ConnState, Dc, Events};
use crate::{AudioRig, Participant, Sink, StopGuard, UiEvent};

type ChatSlot = Arc<Mutex<Option<Dc>>>;

/// Stash the chat channel for sending and poll its inbound frames in a task
/// that ends when the channel or its connection closes.
fn wire_chat(slot: ChatSlot, dc: Dc, sink: Sink) {
    *slot.lock().unwrap() = Some(dc.clone());
    tokio::spawn(async move {
        while let Some(ev) = dc.poll().await {
            match ev {
                DataChannelEvent::OnMessage(msg) => {
                    if msg.data.len() > crate::MAX_CHAT_BYTES {
                        continue; // drop oversized frame before allocating a ChatMsg
                    }
                    if let Ok(mut c) = serde_json::from_slice::<ChatMsg>(&msg.data) {
                        if c.text.chars().count() > crate::MAX_CHAT_CHARS {
                            c.text = c.text.chars().take(crate::MAX_CHAT_CHARS).collect();
                        }
                        sink(UiEvent::Chat { from: "Peer".to_string(), text: c.text });
                    }
                }
                DataChannelEvent::OnClose => break,
                _ => {}
            }
        }
    });
}

async fn read_track(track: Arc<dyn TrackRemote>, dtx: UnboundedSender<(String, Bytes)>) {
    while let Some(ev) = track.poll().await {
        match ev {
            TrackRemoteEvent::OnRtpPacket(p) => {
                if !p.payload.is_empty() {
                    let _ = dtx.send(("peer".to_string(), p.payload));
                }
            }
            TrackRemoteEvent::OnEnded => break,
            _ => {}
        }
    }
}

/// The events of the one connection of a serverless session. Runs on the
/// connection's driver task: nothing here may wait.
struct SessionEvents {
    state: Arc<ConnState>,
    sink: Sink,
    me: String,
    chat: ChatSlot,
    decode_tx: UnboundedSender<(String, Bytes)>,
}

#[async_trait::async_trait]
impl Events for SessionEvents {
    async fn track(&self, track: Arc<dyn TrackRemote>) {
        tokio::spawn(read_track(track, self.decode_tx.clone()));
    }

    async fn data_channel(&self, dc: Dc) {
        wire_chat(self.chat.clone(), dc, self.sink.clone());
    }

    async fn state(&self, s: RTCPeerConnectionState) {
        match s {
            RTCPeerConnectionState::Connected => {
                // The selected pair can lag the state by up to 2 s: wait for
                // it off the driver task.
                let (state, sink, me) = (self.state.clone(), self.sink.clone(), self.me.clone());
                tokio::spawn(async move {
                    let badge = state.selected_kind().await.unwrap_or("DIREKT").to_string();
                    if state.connection_state() != RTCPeerConnectionState::Connected {
                        return;
                    }
                    sink(UiEvent::Status { connected: true, transmitting: false });
                    sink(UiEvent::Roster {
                        participants: vec![
                            Participant {
                                user_id: "me".into(),
                                name: me,
                                you: true,
                                badge: None,
                                speaking: false,
                                channel: crate::DEFAULT_CHANNEL.into(),
                                fingerprint: None,
                                secure: true,
                                linked: true,
                                heard: None,
                            },
                            Participant {
                                user_id: "peer".into(),
                                name: "Peer".into(),
                                you: false,
                                badge: Some(badge),
                                speaking: false,
                                channel: crate::DEFAULT_CHANNEL.into(),
                                // Serverless (1:1 copy-paste) PQC handshake is a
                                // follow-up; media is still DTLS-encrypted.
                                fingerprint: None,
                                secure: false,
                                // This roster is only emitted on Connected.
                                linked: true,
                                heard: None,
                            },
                        ],
                    });
                });
            }
            RTCPeerConnectionState::Failed | RTCPeerConnectionState::Disconnected => {
                (self.sink)(UiEvent::Status { connected: false, transmitting: false });
            }
            _ => {}
        }
    }
}

fn decode_code(code: &str) -> Result<String> {
    // Chat apps hard-wrap long pastes; whitespace is never part of base64.
    let compact: String = code.chars().filter(|c| !c.is_whitespace()).collect();
    let bytes = STANDARD.decode(compact).map_err(|_| anyhow!("ungültiger Code (kein base64)"))?;
    String::from_utf8(bytes).map_err(|_| anyhow!("ungültiger Code (kein UTF-8)"))
}

/// Build a single PeerConnection wired to the audio rig + chat slot + UI sink.
async fn build_pc(sink: Sink, me: String) -> Result<(Conn, audio::TxPrefix, Arc<AtomicBool>, ChatSlot)> {
    let AudioRig { tx: transmit, mut opus_rx, decode_tx, stop, .. } = AudioRig::open(None, None)?;
    // Until `Serverless` owns `stop`, a failing `?` below must take the rig down.
    let rig = StopGuard::new(stop.clone());
    let local = Arc::new(AudioOut::new());
    {
        let local = local.clone();
        tokio::spawn(async move {
            while let Some(b) = opus_rx.recv().await {
                local.write(b);
            }
        });
    }

    let chat: ChatSlot = Arc::new(Mutex::new(None));
    let conn = Conn::build(crate::pc::stun_servers(), |state| SessionEvents {
        state,
        sink: sink.clone(),
        me: me.clone(),
        chat: chat.clone(),
        decode_tx: decode_tx.clone(),
    })
    .await?;
    conn.add_audio(&local).await?;

    rig.disarm();
    Ok((conn, transmit, stop, chat))
}

pub struct Serverless {
    /// Closes itself when dropped (`Conn`'s `Drop`).
    conn: Conn,
    /// Stops the audio rig `build_pc` started; set on drop.
    stop: Arc<AtomicBool>,
    transmit: audio::TxPrefix,
    chat: ChatSlot,
    sink: Sink,
    me: String,
}

impl Drop for Serverless {
    fn drop(&mut self) {
        // Release the microphone: the Tauri layer replaces a `Serverless` on
        // every new offer/accept and nothing else does. The PC is closed by
        // `conn`'s own `Drop`.
        self.stop.store(true, Ordering::SeqCst);
    }
}

impl Serverless {
    /// Role A: create an offer, return the base64 code to hand to the peer.
    pub async fn create_offer(sink: Sink, me: String) -> Result<(Serverless, String)> {
        let (conn, transmit, stop, chat) = build_pc(sink.clone(), me.clone()).await?;
        // Own the rig + PC before negotiating, so a failing step below drops
        // them through `Drop` instead of leaking an open microphone.
        let s = Serverless { conn, stop, transmit, chat, sink, me };
        let dc = s.conn.pc.create_data_channel("chat", None).await?;
        wire_chat(s.chat.clone(), dc, s.sink.clone());

        let offer = s.conn.pc.create_offer(None).await?;
        s.conn.pc.set_local_description(offer).await?;
        s.conn.gathered().await; // non-trickle: full SDP with candidates
        let sdp = s.conn.pc.local_description().await.ok_or_else(|| anyhow!("no local description"))?.sdp;
        Ok((s, STANDARD.encode(sdp)))
    }

    /// Role B: accept the peer's offer code, return our answer code.
    pub async fn accept_offer(code: String, sink: Sink, me: String) -> Result<(Serverless, String)> {
        // Validate the code first: a typo must not open the mic or allocate a PC.
        let offer = RTCSessionDescription::offer(decode_code(&code)?)?;
        let (conn, transmit, stop, chat) = build_pc(sink.clone(), me.clone()).await?;
        let s = Serverless { conn, stop, transmit, chat, sink, me }; // see create_offer
        s.conn.pc.set_remote_description(offer).await?;
        let answer = s.conn.pc.create_answer(None).await?;
        s.conn.pc.set_local_description(answer).await?;
        s.conn.gathered().await;
        let sdp = s.conn.pc.local_description().await.ok_or_else(|| anyhow!("no local description"))?.sdp;
        Ok((s, STANDARD.encode(sdp)))
    }

    /// Role A: finish the handshake with the peer's answer code.
    pub async fn accept_answer(&self, code: String) -> Result<()> {
        self.conn
            .pc
            .set_remote_description(RTCSessionDescription::answer(decode_code(&code)?)?)
            .await?;
        Ok(())
    }

    fn set(&self, on: bool) {
        crate::set_transmitting(&self.transmit, on);
        (self.sink)(UiEvent::Status { connected: true, transmitting: on });
    }
    pub fn toggle_transmit(&self) {
        let n = !crate::is_transmitting(&self.transmit);
        self.set(n);
    }
    pub fn set_transmit(&self, on: bool) {
        if crate::is_transmitting(&self.transmit) != on {
            self.set(on);
        }
    }
    pub fn send_chat(&self, text: String) {
        let dc = self.chat.lock().unwrap().clone();
        let me = self.me.clone();
        let sink = self.sink.clone();
        tokio::spawn(async move {
            let ts = SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0);
            // Echo locally only once the peer really got it: a line that
            // shows as sent but never left is worse than an error.
            let Some(dc) = dc else {
                sink(UiEvent::Log { text: "Chat: noch nicht verbunden".into() });
                return;
            };
            let Ok(j) = serde_json::to_string(&ChatMsg { text: text.clone(), ts }) else { return };
            if j.len() > crate::MAX_CHAT_BYTES {
                sink(UiEvent::Log { text: "Chat: Nachricht zu lang".into() });
                return;
            }
            if dc.send_text(&j).await.is_err() {
                sink(UiEvent::Log { text: "Chat: Senden fehlgeschlagen".into() });
                return;
            }
            sink(UiEvent::Chat { from: me, text });
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    fn sink() -> Sink {
        Arc::new(|_| {})
    }

    /// A connection nobody listens to.
    struct Quiet;
    impl Events for Quiet {}

    async fn bare_conn() -> Conn {
        let _ = rustls::crypto::ring::default_provider().install_default();
        Conn::build(Vec::new(), |_| Quiet).await.unwrap()
    }

    #[test]
    fn decode_code_tolerates_wrapped_and_padded_input() {
        let enc = STANDARD.encode("v=0\r\nhello");
        let wrapped = format!("  {}\n{}\t", &enc[..4], &enc[4..]);
        assert_eq!(decode_code(&wrapped).unwrap(), "v=0\r\nhello");
    }

    /// A mistyped code must fail fast, before `build_pc` opens the microphone
    /// and allocates a PeerConnection that nothing would ever close.
    #[tokio::test]
    async fn bad_offer_code_is_rejected_before_any_audio_rig_is_built() {
        let r = tokio::time::timeout(
            Duration::from_secs(5),
            Serverless::accept_offer("###".into(), sink(), "me".into()),
        )
        .await
        .expect("accept_offer hung");
        let err = r.err().expect("bad code accepted").to_string();
        assert!(err.contains("ungültiger Code"), "unexpected error: {err}");
    }

    /// Replacing or discarding a serverless session must release the microphone
    /// and close the PeerConnection; nothing else ever will.
    #[tokio::test]
    async fn dropping_the_session_stops_the_rig_and_closes_the_pc() {
        let conn = bare_conn().await;
        let pc = conn.pc.clone();
        let stop = Arc::new(AtomicBool::new(false));
        let s = Serverless {
            conn,
            stop: stop.clone(),
            transmit: Arc::new(Mutex::new(None)),
            chat: Arc::new(Mutex::new(None)),
            sink: sink(),
            me: "me".into(),
        };
        drop(s);
        assert!(stop.load(Ordering::SeqCst), "audio rig not stopped on drop");
        // The library has no state getter; a closed connection is one that
        // refuses to create an offer.
        for _ in 0..50 {
            if pc.create_offer(None).await.is_err() {
                return;
            }
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        panic!("peer connection still open 1 s after drop");
    }

    #[test]
    fn decode_code_names_the_failure() {
        assert!(decode_code("not base64 at all!!").unwrap_err().to_string().contains("kein base64"));
        // Valid base64, invalid UTF-8.
        let bad_utf8 = STANDARD.encode([0xff, 0xfe, 0xfd]);
        assert!(decode_code(&bad_utf8).unwrap_err().to_string().contains("kein UTF-8"));
        assert_eq!(decode_code("").unwrap(), "");
    }

    /// Captures every UiEvent the session emits.
    fn recording_sink() -> (Sink, Arc<Mutex<Vec<UiEvent>>>) {
        let log = Arc::new(Mutex::new(Vec::new()));
        let l2 = log.clone();
        let sink: Sink = Arc::new(move |ev| l2.lock().unwrap().push(ev));
        (sink, log)
    }

    async fn bare_session(sink: Sink) -> (Serverless, Arc<dyn webrtc::peer_connection::PeerConnection>) {
        let conn = bare_conn().await;
        let pc = conn.pc.clone();
        let s = Serverless {
            conn,
            stop: Arc::new(AtomicBool::new(false)),
            transmit: Arc::new(Mutex::new(None)),
            chat: Arc::new(Mutex::new(None)),
            sink,
            me: "me".into(),
        };
        (s, pc)
    }

    fn statuses(log: &Mutex<Vec<UiEvent>>) -> Vec<bool> {
        log.lock()
            .unwrap()
            .iter()
            .filter_map(|e| match e {
                UiEvent::Status { transmitting, .. } => Some(*transmitting),
                _ => None,
            })
            .collect()
    }

    #[tokio::test]
    async fn transmit_toggles_are_idempotent_and_reported() {
        let (sink, log) = recording_sink();
        let (s, _pc) = bare_session(sink).await;
        s.toggle_transmit();
        assert!(crate::is_transmitting(&s.transmit));
        s.set_transmit(true); // already on: no second event
        s.set_transmit(false);
        s.set_transmit(false); // already off: no event
        s.toggle_transmit();
        assert_eq!(statuses(&log), vec![true, false, true]);
    }

    #[tokio::test]
    async fn accept_answer_rejects_a_bad_code() {
        let (sink, _) = recording_sink();
        let (s, _pc) = bare_session(sink).await;
        let err = s.accept_answer("%%%".into()).await.unwrap_err().to_string();
        assert!(err.contains("ungültiger Code"), "{err}");
        // Valid base64 that is not SDP fails in the SDP parser, still an error.
        assert!(s.accept_answer(STANDARD.encode("hello")).await.is_err());
    }

    fn logs(log: &Mutex<Vec<UiEvent>>) -> Vec<String> {
        log.lock()
            .unwrap()
            .iter()
            .filter_map(|e| match e {
                UiEvent::Log { text } => Some(text.clone()),
                _ => None,
            })
            .collect()
    }

    async fn settle() {
        tokio::time::sleep(Duration::from_millis(100)).await;
    }

    /// A chat line is echoed locally only once it really left; otherwise the
    /// user gets a log line saying why.
    #[tokio::test]
    async fn send_chat_reports_instead_of_pretending() {
        let (sink, log) = recording_sink();
        let (s, pc) = bare_session(sink).await;
        s.send_chat("hello".into());
        settle().await;
        assert_eq!(logs(&log), vec!["Chat: noch nicht verbunden".to_string()]);

        // A channel exists but is not open: the send fails and says so.
        let dc = pc.create_data_channel("chat", None).await.unwrap();
        *s.chat.lock().unwrap() = Some(dc);
        s.send_chat("hello".into());
        settle().await;
        assert_eq!(logs(&log).last().unwrap(), "Chat: Senden fehlgeschlagen");

        // Oversized text is refused before any send attempt.
        s.send_chat("x".repeat(crate::MAX_CHAT_BYTES + 1));
        settle().await;
        assert_eq!(logs(&log).last().unwrap(), "Chat: Nachricht zu lang");
        // Nothing was ever echoed as sent.
        assert!(!log.lock().unwrap().iter().any(|e| matches!(e, UiEvent::Chat { .. })));
    }

    /// Two PCs on loopback (no STUN), A's chat channel wired into B via
    /// `wire_chat`: delivery, text clamping and the oversized-frame drop.
    #[tokio::test]
    async fn wire_chat_delivers_clamps_and_drops_oversized_frames() {
        /// B's side: wires whatever channel the peer opens.
        struct Wires {
            slot: ChatSlot,
            sink: Sink,
        }
        #[async_trait::async_trait]
        impl Events for Wires {
            async fn data_channel(&self, dc: Dc) {
                wire_chat(self.slot.clone(), dc, self.sink.clone());
            }
        }
        let (sink, log) = recording_sink();
        let slot: ChatSlot = Arc::new(Mutex::new(None));
        let a = bare_conn().await;
        let b = Conn::build(Vec::new(), |_| Wires { slot: slot.clone(), sink: sink.clone() }).await.unwrap();
        let dc = a.pc.create_data_channel("chat", None).await.unwrap();
        let offer = a.pc.create_offer(None).await.unwrap();
        a.pc.set_local_description(offer).await.unwrap();
        a.gathered().await;
        b.pc.set_remote_description(a.pc.local_description().await.unwrap()).await.unwrap();
        let answer = b.pc.create_answer(None).await.unwrap();
        b.pc.set_local_description(answer).await.unwrap();
        b.gathered().await;
        a.pc.set_remote_description(b.pc.local_description().await.unwrap()).await.unwrap();
        let opened = tokio::time::timeout(Duration::from_secs(10), async {
            while let Some(ev) = dc.poll().await {
                if matches!(ev, DataChannelEvent::OnOpen) {
                    return true;
                }
            }
            false
        })
        .await
        .unwrap_or(false);
        assert!(opened, "chat channel never opened");
        for _ in 0..50 {
            if slot.lock().unwrap().is_some() {
                break;
            }
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
        assert!(slot.lock().unwrap().is_some(), "wire_chat did not stash the channel");

        let long = "ü".repeat(crate::MAX_CHAT_CHARS + 10);
        dc.send_text(&serde_json::to_string(&ChatMsg { text: "hi".into(), ts: 1 }).unwrap()).await.unwrap();
        dc.send_text(&serde_json::to_string(&ChatMsg { text: long, ts: 2 }).unwrap()).await.unwrap();
        dc.send_text("not json").await.unwrap();
        dc.send_text(&serde_json::to_string(&ChatMsg { text: "y".repeat(crate::MAX_CHAT_BYTES), ts: 3 }).unwrap()).await.unwrap();
        for _ in 0..50 {
            if log.lock().unwrap().len() >= 2 {
                break;
            }
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
        tokio::time::sleep(Duration::from_millis(200)).await;
        let chats: Vec<(String, String)> = log
            .lock()
            .unwrap()
            .iter()
            .filter_map(|e| match e {
                UiEvent::Chat { from, text } => Some((from.clone(), text.clone())),
                _ => None,
            })
            .collect();
        assert_eq!(chats.len(), 2, "{chats:?}");
        assert_eq!(chats[0], ("Peer".to_string(), "hi".to_string()));
        assert_eq!(chats[1].1.chars().count(), crate::MAX_CHAT_CHARS);
        a.close().await;
        b.close().await;
    }
}
