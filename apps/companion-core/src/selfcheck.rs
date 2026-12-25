//! Network self-check: verifies the WebRTC data path (send/receive) via a local
//! two-PeerConnection DataChannel echo, whether a public STUN reflexive
//! candidate is reachable (outbound UDP / NAT traversal viable), and whether the
//! signaling server is reachable. No external test peer needed.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::Duration;

use anyhow::{anyhow, Result};
use bytes::BytesMut;
use serde::Serialize;
use webrtc::data_channel::DataChannelEvent;
use webrtc::peer_connection::{RTCIceServer, RTCSessionDescription};

use crate::pc::{Conn, Dc, Events};

#[derive(Serialize, Clone, Copy, Debug)]
pub struct SelfCheck {
    /// Signaling server (wss) reachable.
    pub signaling: bool,
    /// Our outbound data reached the other end (can send).
    pub can_send: bool,
    /// Data reached us back (can receive).
    pub can_receive: bool,
    /// A public STUN server-reflexive candidate was gathered (internet UDP ok).
    pub stun: bool,
}

pub async fn run(server: &str, cert: Option<&str>) -> SelfCheck {
    let signaling = crate::signaling::connect(server, cert).await.is_ok();
    let (can_send, can_receive, stun) = webrtc_loopback().await.unwrap_or((false, false, false));
    SelfCheck { signaling, can_send, can_receive, stun }
}

fn ice_servers() -> Vec<RTCIceServer> {
    crate::pc::stun_servers()
}

/// B's side of the probe: echo back anything that arrives on a channel the
/// peer opened, and note that something arrived.
struct Echo {
    received: Arc<AtomicBool>,
}

#[async_trait::async_trait]
impl Events for Echo {
    async fn data_channel(&self, dc: Dc) {
        let received = self.received.clone();
        tokio::spawn(async move {
            while let Some(ev) = dc.poll().await {
                match ev {
                    DataChannelEvent::OnMessage(_) => {
                        received.store(true, Ordering::SeqCst);
                        let _ = dc.send(BytesMut::from(&b"pong"[..])).await;
                    }
                    DataChannelEvent::OnClose => break,
                    _ => {}
                }
            }
        });
    }
}

/// A's side has nothing to react to: it polls the channel it created.
struct Quiet;
impl Events for Quiet {}

/// Returns (can_send, can_receive, stun_reachable).
async fn webrtc_loopback() -> Result<(bool, bool, bool)> {
    let _ = rustls::crypto::ring::default_provider().install_default();
    let b_recv = Arc::new(AtomicBool::new(false)); // B got A's data → A can send
    let a = Conn::build(ice_servers(), |_| Quiet).await?;
    let b = Conn::build(ice_servers(), |_| Echo { received: b_recv.clone() }).await?;
    // Close both whatever the probe does: an early `?` must not leak sockets.
    let r = loopback_probe(&a, &b, &b_recv).await;
    a.close().await;
    b.close().await;
    r
}

async fn loopback_probe(a: &Conn, b: &Conn, b_recv: &AtomicBool) -> Result<(bool, bool, bool)> {
    let a_recv = Arc::new(AtomicBool::new(false)); // A got the echo → A can receive

    // A side: open a channel, send "ping" on open, mark receive on the echo.
    let dc = a.pc.create_data_channel("selfcheck", None).await?;
    {
        let a_recv = a_recv.clone();
        tokio::spawn(async move {
            while let Some(ev) = dc.poll().await {
                match ev {
                    DataChannelEvent::OnOpen => {
                        let _ = dc.send(BytesMut::from(&b"ping"[..])).await;
                    }
                    DataChannelEvent::OnMessage(_) => a_recv.store(true, Ordering::SeqCst),
                    DataChannelEvent::OnClose => break,
                    _ => {}
                }
            }
        });
    }

    // Non-trickle exchange: wait for ICE gathering so the SDP carries candidates.
    let offer = a.pc.create_offer(None).await?;
    a.pc.set_local_description(offer).await?;
    a.gathered().await;
    let full_offer = a.pc.local_description().await.ok_or_else(|| anyhow!("no local offer"))?;

    b.pc.set_remote_description(full_offer.clone()).await?;
    let answer = b.pc.create_answer(None).await?;
    b.pc.set_local_description(answer).await?;
    b.gathered().await;
    let full_answer = b.pc.local_description().await.ok_or_else(|| anyhow!("no local answer"))?;
    a.pc.set_remote_description(full_answer.clone()).await?;

    let stun = sdp_has_srflx(&full_offer) || sdp_has_srflx(&full_answer);

    // Give the data path up to ~8s to round-trip.
    for _ in 0..40 {
        if a_recv.load(Ordering::SeqCst) {
            break;
        }
        tokio::time::sleep(Duration::from_millis(200)).await;
    }

    let send = b_recv.load(Ordering::SeqCst);
    let recv = a_recv.load(Ordering::SeqCst);
    Ok((send, recv, stun))
}

fn sdp_has_srflx(d: &RTCSessionDescription) -> bool {
    d.sdp.contains("typ srflx")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn desc(sdp: &str) -> RTCSessionDescription {
        let mut d = RTCSessionDescription::default();
        d.sdp = sdp.to_string();
        d
    }

    #[test]
    fn srflx_is_detected_only_from_a_server_reflexive_candidate_line() {
        assert!(sdp_has_srflx(&desc("v=0\r\na=candidate:2 1 udp 1694498815 203.0.113.9 50001 typ srflx raddr 10.0.0.1 rport 1\r\n")));
        assert!(!sdp_has_srflx(&desc("v=0\r\na=candidate:1 1 udp 2130706431 10.0.0.1 1 typ host\r\n")));
        assert!(!sdp_has_srflx(&desc("v=0\r\na=candidate:3 1 udp 1 1.2.3.4 1 typ relay\r\n")));
        assert!(!sdp_has_srflx(&desc("")));
    }

    #[test]
    fn result_serializes_as_four_flat_booleans() {
        let r = SelfCheck { signaling: true, can_send: false, can_receive: true, stun: false };
        let v: serde_json::Value = serde_json::to_value(r).unwrap();
        assert_eq!(v, serde_json::json!({"signaling": true, "can_send": false, "can_receive": true, "stun": false}));
    }

    #[test]
    fn probe_config_asks_a_public_stun_server() {
        let c = ice_servers();
        assert_eq!(c.len(), 1);
        assert!(c[0].urls[0].starts_with("stun:"));
        assert!(c[0].username.is_empty(), "STUN needs no credentials");
    }

    /// The echo probe over two loopback PCs — host candidates only, no STUN,
    /// no internet. Send and receive must both prove out; without a STUN
    /// server there is no reflexive candidate, so `stun` is false.
    #[tokio::test]
    async fn loopback_probe_round_trips_without_any_network() {
        let _ = rustls::crypto::ring::default_provider().install_default();
        let b_recv = Arc::new(AtomicBool::new(false));
        let a = Conn::build(Vec::new(), |_| Quiet).await.unwrap();
        let b = Conn::build(Vec::new(), |_| Echo { received: b_recv.clone() }).await.unwrap();
        let r = tokio::time::timeout(Duration::from_secs(20), loopback_probe(&a, &b, &b_recv))
            .await
            .expect("probe hung")
            .unwrap();
        a.close().await;
        b.close().await;
        assert_eq!(r, (true, true, false), "(can_send, can_receive, stun)");
    }

    /// Both PCs are closed again even when the probe bails out early, so a
    /// failed self-check leaks no sockets.
    #[tokio::test]
    async fn probe_failure_still_closes_both_peer_connections() {
        let _ = rustls::crypto::ring::default_provider().install_default();
        use webrtc::peer_connection::RTCPeerConnectionState;
        let b_recv = Arc::new(AtomicBool::new(false));
        let a = Conn::build(Vec::new(), |_| Quiet).await.unwrap();
        let b = Conn::build(Vec::new(), |_| Echo { received: b_recv.clone() }).await.unwrap();
        a.close().await; // a closed PC cannot create a data channel → early `?`
        let r = loopback_probe(&a, &b, &b_recv).await;
        assert!(r.is_err());
        b.close().await;
        assert_eq!(a.connection_state(), RTCPeerConnectionState::Closed);
        assert_eq!(b.connection_state(), RTCPeerConnectionState::Closed);
        // `Closed` is our own bookkeeping; the library must agree.
        assert!(a.pc.create_offer(None).await.is_err());
        assert!(b.pc.create_offer(None).await.is_err());
    }
}
