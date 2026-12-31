//! Glue over the `webrtc` crate (0.21, the async layer on the sans-IO `rtc`
//! core), shared by the mesh, the serverless 1:1 mode and the self-check.
//!
//! Three things the library does not hand us and this module supplies:
//!
//! * **State.** A peer connection has no state getters; its states arrive as
//!   handler events. [`ConnState`] keeps the last connection state and whether
//!   ICE gathering completed, and [`Conn::close`] sets `Closed` itself (the
//!   driver is stopped by then and reports nothing more).
//! * **Lifetime.** Dropping a peer connection does not stop its driver task or
//!   release its sockets; only `close()` does. [`Conn`] closes on drop.
//! * **Fan-out.** A local track binds to exactly one peer connection, so the
//!   one shared track of the old library is gone. [`AudioOut`] keeps
//!   encode-once: a frame is sealed and turned into ONE RTP packet, and that
//!   packet (its payload is a shared `Bytes`) is handed to every peer's own
//!   track, which only stamps its SSRC and payload type.

use std::collections::HashMap;
use std::net::IpAddr;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, OnceLock, Weak};
use std::time::Duration;

use anyhow::Result;
use bytes::Bytes;
use rtc::rtp;
use rtc::rtp_transceiver::rtp_sender::{
    RTCRtpCodec, RTCRtpCodingParameters, RTCRtpEncodingParameters, RtpCodecKind,
};
use tokio::sync::{mpsc, watch};
use webrtc::data_channel::DataChannel;
use webrtc::media_stream::track_local::static_rtp::TrackLocalStaticRTP;
use webrtc::media_stream::track_local::TrackLocal;
use webrtc::media_stream::track_remote::TrackRemote;
use webrtc::media_stream::MediaStreamTrack;
use webrtc::peer_connection::{
    register_default_interceptors, MediaEngine, PeerConnection, PeerConnectionBuilder,
    PeerConnectionEventHandler, RTCConfigurationBuilder, RTCIceCandidateInit, RTCIceCandidateType,
    RTCIceGatheringState, RTCIceServer, RTCPeerConnectionIceEvent, RTCPeerConnectionState, Registry,
    SettingEngineBuilder,
};
use webrtc::rtp_transceiver::RtpSender;

pub(crate) type Dc = Arc<dyn DataChannel>;

pub(crate) const MIME_TYPE_OPUS: &str = "audio/opus";
/// Opus RTP clock: 48 kHz, so one 20 ms frame advances the timestamp by 960.
const OPUS_CLOCK: u32 = 48_000;
const FRAME_SAMPLES: u32 = OPUS_CLOCK / 50;
/// Frames a peer's writer may lag behind before the newest are dropped for
/// that peer (1 s of audio). The queue exists so one stalled connection
/// cannot hold up the frame for everyone else.
const LEG_QUEUE: usize = 50;

/// Longest wait for ICE gathering in a non-trickle exchange: the bound the
/// previous library put on its STUN gathering.
const GATHER_TIMEOUT: Duration = Duration::from_secs(5);

pub(crate) fn stun_servers() -> Vec<RTCIceServer> {
    vec![RTCIceServer { urls: vec!["stun:stun.l.google.com:19302".to_owned()], ..Default::default() }]
}

/// What the application wants to hear from one peer connection. Every method
/// runs ON the connection's driver task: return quickly and spawn anything
/// that waits, or the connection stalls.
// The macro marks its generated futures `#[must_use]`, which they already are.
#[allow(clippy::double_must_use)]
#[async_trait::async_trait]
pub(crate) trait Events: Send + Sync + 'static {
    /// A local ICE candidate was gathered (trickle).
    async fn ice_candidate(&self, _init: RTCIceCandidateInit) {}
    /// The connection state changed. Not called once the owner closed it.
    async fn state(&self, _state: RTCPeerConnectionState) {}
    /// The remote side opened a data channel.
    async fn data_channel(&self, _dc: Dc) {}
    /// The first RTP packet of a remote track arrived.
    async fn track(&self, _track: Arc<dyn TrackRemote>) {}
}

/// The part of a connection its event handler and its owner share.
pub(crate) struct ConnState {
    conn: Mutex<RTCPeerConnectionState>,
    gathered: watch::Sender<bool>,
    closed: AtomicBool,
    /// Set right after the build; weak, so the handler does not keep the
    /// connection (which owns the handler) alive.
    pc: OnceLock<Weak<dyn PeerConnection>>,
}

impl ConnState {
    fn new() -> Self {
        Self {
            conn: Mutex::new(RTCPeerConnectionState::New),
            gathered: watch::channel(false).0,
            closed: AtomicBool::new(false),
            pc: OnceLock::new(),
        }
    }

    pub(crate) fn connection_state(&self) -> RTCPeerConnectionState {
        *self.conn.lock().unwrap()
    }

    fn connected(&self) -> bool {
        self.connection_state() == RTCPeerConnectionState::Connected
    }

    /// Classify the live connection from the selected ICE candidate pair: a
    /// relay candidate on either end means via TURN, else direct. Retries
    /// briefly because the pair can lag the Connected state; `None` when no
    /// pair shows up. Waits up to 2 s: never call it on the driver task.
    pub(crate) async fn selected_kind(&self) -> Option<&'static str> {
        for _ in 0..10 {
            let pc = self.pc.get()?.upgrade()?;
            if let Some(sctp) = pc.sctp().await {
                let ice = sctp.transport().ice_transport();
                if let Ok(Some(pair)) = ice.get_selected_candidate_pair().await {
                    let relay = pair.local().typ == RTCIceCandidateType::Relay
                        || pair.remote().typ == RTCIceCandidateType::Relay;
                    return Some(if relay { "RELAY (TURN)" } else { "DIREKT" });
                }
            }
            drop(pc);
            tokio::time::sleep(Duration::from_millis(200)).await;
        }
        None
    }
}

struct Handler<E: Events> {
    state: Arc<ConnState>,
    events: E,
}

#[async_trait::async_trait]
impl<E: Events> PeerConnectionEventHandler for Handler<E> {
    async fn on_ice_candidate(&self, event: RTCPeerConnectionIceEvent) {
        if let Ok(init) = event.candidate.to_json() {
            self.events.ice_candidate(init).await;
        }
    }

    async fn on_ice_gathering_state_change(&self, state: RTCIceGatheringState) {
        if state == RTCIceGatheringState::Complete {
            self.state.gathered.send_replace(true);
        }
    }

    async fn on_connection_state_change(&self, state: RTCPeerConnectionState) {
        {
            // Under the lock `close` takes, so a late event cannot overwrite
            // `Closed`.
            let mut cur = self.state.conn.lock().unwrap();
            if self.state.closed.load(Ordering::SeqCst) {
                return;
            }
            *cur = state;
        }
        self.events.state(state).await;
    }

    async fn on_data_channel(&self, data_channel: Dc) {
        self.events.data_channel(data_channel).await;
    }

    async fn on_track(&self, track: Arc<dyn TrackRemote>) {
        self.events.track(track).await;
    }
}

/// Which local addresses get a socket and a host candidate. IPv6 unique-local
/// addresses (fc00::/7) do not: the library asks the STUN server from every
/// socket, macOS answers a unique-local source towards a global address with
/// "no route to host" on that socket's next read, and the library then drops
/// the socket for good. A pair across it that ICE had just validated (two
/// members on one LAN or one machine) can no longer complete its nomination,
/// and ICE sat in `checking` until it failed: one connection in five in the
/// mesh tests on a machine with two such addresses. Such peers still reach
/// each other over IPv4 and over global IPv6.
fn usable_local_ip(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(_) => true,
        IpAddr::V6(v6) => (v6.segments()[0] & 0xfe00) != 0xfc00,
    }
}

async fn build_pc(
    ice_servers: &[RTCIceServer],
    handler: Arc<dyn PeerConnectionEventHandler>,
    filtered: bool,
) -> Result<Arc<dyn PeerConnection>> {
    let mut media = MediaEngine::default();
    media.register_default_codecs()?;
    let registry = register_default_interceptors(Registry::new(), &mut media)?;
    let mut settings = SettingEngineBuilder::new();
    if filtered {
        settings = settings.with_ip_filter(usable_local_ip);
    }
    let pc = PeerConnectionBuilder::new()
        .with_configuration(RTCConfigurationBuilder::new().with_ice_servers(ice_servers.to_vec()).build())
        .with_setting_engine(settings.build())
        .with_media_engine(media)
        .with_interceptor_registry(registry)
        .with_handler(handler)
        .with_udp_addrs(if filtered { vec!["0.0.0.0:0", "[::]:0"] } else { vec!["0.0.0.0:0"] })
        .build()
        .await?;
    Ok(Arc::new(pc))
}

/// One peer connection with its tracked state. Closes itself when dropped.
pub(crate) struct Conn {
    pub(crate) pc: Arc<dyn PeerConnection>,
    pub(crate) state: Arc<ConnState>,
    /// Our audio towards this peer; dropping it ends the writer task.
    leg: Mutex<Option<AudioLeg>>,
}

impl Conn {
    /// Build a peer connection. `events` gets the shared state first, so a
    /// handler can read the connection state or the selected pair.
    pub(crate) async fn build<E: Events>(
        ice_servers: Vec<RTCIceServer>,
        events: impl FnOnce(Arc<ConnState>) -> E,
    ) -> Result<Conn> {
        let state = Arc::new(ConnState::new());
        let handler: Arc<dyn PeerConnectionEventHandler> =
            Arc::new(Handler { state: state.clone(), events: events(state.clone()) });
        // A wildcard is bound once per usable interface of its family (no
        // loopback, no link-local), on an ephemeral port; `usable_local_ip`
        // narrows that further. With a filter the library refuses to build a
        // connection that has no interface left, where it would otherwise bind
        // the bare wildcard so a relay can still carry it: fall back to exactly
        // that, so a machine that is offline right now still gets its
        // connection object, as before.
        let pc = match build_pc(&ice_servers, handler.clone(), true).await {
            Ok(pc) => pc,
            Err(_) => build_pc(&ice_servers, handler, false).await?,
        };
        let _ = state.pc.set(Arc::downgrade(&pc));
        Ok(Conn { pc, state, leg: Mutex::new(None) })
    }

    pub(crate) fn connection_state(&self) -> RTCPeerConnectionState {
        self.state.connection_state()
    }

    /// Send `out`'s frames to this peer over a track of its own. Must run
    /// before the offer or answer is created, so the SDP carries the track.
    pub(crate) async fn add_audio(&self, out: &Arc<AudioOut>) -> Result<()> {
        let ssrc: u32 = {
            use rand_core::RngCore;
            rand_core::OsRng.next_u32()
        };
        let track = Arc::new(TrackLocalStaticRTP::new(MediaStreamTrack::new(
            "subraum".to_owned(),
            "audio".to_owned(),
            "audio".to_owned(),
            RtpCodecKind::Audio,
            vec![RTCRtpEncodingParameters {
                rtp_coding_parameters: RTCRtpCodingParameters { ssrc: Some(ssrc), ..Default::default() },
                codec: RTCRtpCodec {
                    mime_type: MIME_TYPE_OPUS.to_owned(),
                    clock_rate: OPUS_CLOCK,
                    channels: 2,
                    ..Default::default()
                },
                ..Default::default()
            }],
        )));
        let sender = self.pc.add_track(track.clone() as Arc<dyn TrackLocal>).await?;
        let (id, rx) = out.attach();
        tokio::spawn(write_leg(rx, track, sender, ssrc, self.state.clone()));
        *self.leg.lock().unwrap() = Some(AudioLeg { id, out: out.clone() });
        Ok(())
    }

    /// Wait until ICE gathering completed (non-trickle exchange: the local
    /// description then carries every candidate), but no longer than
    /// [`GATHER_TIMEOUT`]. The library keeps asking a STUN server from every
    /// interface until its own retransmissions run out (about 10 s measured
    /// with interfaces that have no route to it); the candidates found by
    /// then are already in the local description, so the caller goes on with
    /// those.
    pub(crate) async fn gathered(&self) {
        let mut rx = self.state.gathered.subscribe();
        let _ = tokio::time::timeout(GATHER_TIMEOUT, rx.wait_for(|done| *done)).await;
    }

    /// Close the connection: stops its driver, releases its sockets and ends
    /// every task polling its channels and tracks. Idempotent.
    pub(crate) async fn close(&self) {
        {
            let mut cur = self.state.conn.lock().unwrap();
            self.state.closed.store(true, Ordering::SeqCst);
            *cur = RTCPeerConnectionState::Closed;
        }
        self.leg.lock().unwrap().take();
        let _ = self.pc.close().await;
    }
}

impl Drop for Conn {
    fn drop(&mut self) {
        if self.state.closed.swap(true, Ordering::SeqCst) {
            return;
        }
        *self.state.conn.lock().unwrap() = RTCPeerConnectionState::Closed;
        let pc = self.pc.clone();
        if let Ok(rt) = tokio::runtime::Handle::try_current() {
            rt.spawn(async move {
                let _ = pc.close().await;
            });
        }
    }
}

/// The local audio source of a session: every sealed frame goes in once and
/// comes out on every attached peer.
pub(crate) struct AudioOut {
    legs: Mutex<HashMap<u64, mpsc::Sender<rtp::Packet>>>,
    next_leg: AtomicU64,
    /// (sequence number, timestamp) of the next packet.
    clock: Mutex<(u16, u32)>,
}

impl AudioOut {
    pub(crate) fn new() -> Self {
        use rand_core::RngCore;
        let r = rand_core::OsRng.next_u64();
        Self {
            legs: Mutex::new(HashMap::new()),
            next_leg: AtomicU64::new(0),
            clock: Mutex::new((r as u16, (r >> 16) as u32)),
        }
    }

    fn attach(&self) -> (u64, mpsc::Receiver<rtp::Packet>) {
        let id = self.next_leg.fetch_add(1, Ordering::SeqCst);
        let (tx, rx) = mpsc::channel(LEG_QUEUE);
        self.legs.lock().unwrap().insert(id, tx);
        (id, rx)
    }

    /// Packetize one 20 ms frame ONCE and hand the packet to every peer.
    /// `payload` is the finished wire payload (already sealed); Opus is one
    /// frame per packet, never fragmented. Never waits: a peer whose queue is
    /// full loses this frame, the others are not held up.
    pub(crate) fn write(&self, payload: Bytes) {
        let (sequence_number, timestamp) = {
            let mut c = self.clock.lock().unwrap();
            let now = *c;
            *c = (now.0.wrapping_add(1), now.1.wrapping_add(FRAME_SAMPLES));
            now
        };
        let packet = rtp::Packet {
            header: rtp::header::Header { version: 2, sequence_number, timestamp, ..Default::default() },
            payload,
        };
        let mut legs = self.legs.lock().unwrap();
        legs.retain(|_, tx| !matches!(tx.try_send(packet.clone()), Err(mpsc::error::TrySendError::Closed(_))));
    }

    #[cfg(test)]
    pub(crate) fn legs(&self) -> usize {
        self.legs.lock().unwrap().len()
    }
}

/// A peer's place in an [`AudioOut`]; dropping it detaches the peer.
struct AudioLeg {
    id: u64,
    out: Arc<AudioOut>,
}

impl Drop for AudioLeg {
    fn drop(&mut self) {
        self.out.legs.lock().unwrap().remove(&self.id);
    }
}

/// The payload type Opus got on this sender. Both ends register the same
/// default codecs, but the answerer adopts the offerer's numbering, so it is
/// read from the sender instead of assumed.
async fn opus_payload_type(sender: &Arc<dyn RtpSender>) -> Option<u8> {
    let params = sender.get_parameters().await.ok()?;
    params
        .rtp_parameters
        .codecs
        .iter()
        .find(|c| c.rtp_codec.mime_type.eq_ignore_ascii_case(MIME_TYPE_OPUS))
        .map(|c| c.payload_type)
}

/// One peer's writer: stamps the shared packet with this peer's SSRC and
/// payload type and hands it to the peer's track. Ends when the leg is
/// detached (connection closed or dropped).
async fn write_leg(
    mut rx: mpsc::Receiver<rtp::Packet>,
    track: Arc<TrackLocalStaticRTP>,
    sender: Arc<dyn RtpSender>,
    ssrc: u32,
    state: Arc<ConnState>,
) {
    let mut payload_type: Option<u8> = None;
    while let Some(mut packet) = rx.recv().await {
        // Nothing can be sent before DTLS is up, and the payload type is only
        // final once the session is negotiated.
        if !state.connected() {
            continue;
        }
        if payload_type.is_none() {
            payload_type = opus_payload_type(&sender).await;
        }
        let Some(pt) = payload_type else { continue };
        packet.header.ssrc = ssrc;
        packet.header.payload_type = pt;
        let _ = track.write_rtp(packet).await;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn a_frame_is_packetized_once_and_reaches_every_leg_with_the_same_bytes() {
        let out = AudioOut::new();
        let (_a, mut rx_a) = out.attach();
        let (_b, mut rx_b) = out.attach();
        let payload = Bytes::from_static(b"sealed frame");
        out.write(payload.clone());
        out.write(payload.clone());
        let (a1, b1) = (rx_a.recv().await.unwrap(), rx_b.recv().await.unwrap());
        let (a2, b2) = (rx_a.recv().await.unwrap(), rx_b.recv().await.unwrap());
        // Same packet on both legs: one sequence, one timestamp, and the very
        // same payload allocation (no copy, no second seal).
        assert_eq!(a1.header, b1.header);
        assert_eq!(a1.payload.as_ptr(), payload.as_ptr());
        assert_eq!(b1.payload.as_ptr(), payload.as_ptr());
        assert_eq!(a2.header.sequence_number, a1.header.sequence_number.wrapping_add(1));
        assert_eq!(a2.header.timestamp, a1.header.timestamp.wrapping_add(960));
        assert_eq!(b2.header, a2.header);
    }

    #[tokio::test]
    async fn a_full_or_gone_leg_never_holds_up_the_others() {
        let out = AudioOut::new();
        let (_slow, _rx_slow) = out.attach(); // never read
        let (_fast, mut rx_fast) = out.attach();
        let (_gone, rx_gone) = out.attach();
        drop(rx_gone);
        for _ in 0..(LEG_QUEUE + 10) {
            out.write(Bytes::from_static(b"x"));
            assert!(rx_fast.recv().await.is_some());
        }
        assert_eq!(out.legs(), 2, "the closed leg is pruned, the slow one stays");
    }

    #[test]
    fn unique_local_ipv6_gets_no_socket_everything_else_does() {
        for ok in ["192.168.1.5", "10.0.0.1", "100.64.0.1", "2a02:3100::1", "2001:db8::1"] {
            assert!(usable_local_ip(ok.parse().unwrap()), "{ok}");
        }
        for no in ["fd1a:e83a::1", "fc00::1", "fdff:ffff::1"] {
            assert!(!usable_local_ip(no.parse().unwrap()), "{no}");
        }
    }

    #[tokio::test]
    async fn closing_a_connection_detaches_its_audio_leg_and_reads_closed() {
        struct Quiet;
        impl Events for Quiet {}
        let out = Arc::new(AudioOut::new());
        let conn = Conn::build(Vec::new(), |_| Quiet).await.unwrap();
        conn.add_audio(&out).await.unwrap();
        assert_eq!(out.legs(), 1);
        assert_eq!(conn.connection_state(), RTCPeerConnectionState::New);
        conn.close().await;
        assert_eq!(out.legs(), 0);
        assert_eq!(conn.connection_state(), RTCPeerConnectionState::Closed);
        conn.close().await; // idempotent
    }

    #[tokio::test]
    async fn dropping_a_connection_detaches_its_audio_leg() {
        struct Quiet;
        impl Events for Quiet {}
        let out = Arc::new(AudioOut::new());
        let conn = Conn::build(Vec::new(), |_| Quiet).await.unwrap();
        conn.add_audio(&out).await.unwrap();
        let state = conn.state.clone();
        drop(conn);
        assert_eq!(out.legs(), 0);
        assert_eq!(state.connection_state(), RTCPeerConnectionState::Closed);
    }
}
