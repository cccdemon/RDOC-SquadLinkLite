//! Per-frame audio target header: who a voice frame is addressed to.
//!
//! Wire layout (prepended to the Opus bytes before the room-key seal):
//! byte 0 = bit 0 HOME, bit 1 ALL, bits 2-5 tag count `n`, bits 6-7 zero;
//! followed by `n` channel tags of 4 bytes each.

use sha2::{Digest, Sha256};

/// Maximum number of channel tags one frame can address.
pub const MAX_TARGET_TAGS: usize = 8;

/// Short channel identifier carried on the wire.
pub type Tag = [u8; 4];

const FLAG_HOME: u8 = 0b01;
const FLAG_ALL: u8 = 0b10;
const COUNT_SHIFT: u8 = 2;
const COUNT_MASK: u8 = 0b1111;
const RESERVED_MASK: u8 = 0b1100_0000;

/// First 4 bytes of SHA-256 over the canonical channel name.
pub fn channel_tag(canon: &str) -> Tag {
    let d = Sha256::digest(canon.as_bytes());
    [d[0], d[1], d[2], d[3]]
}

/// Where I am sending. `channels` holds canonical names.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct TxTarget {
    pub home: bool,
    pub all: bool,
    pub channels: Vec<String>,
}

impl TxTarget {
    pub fn is_empty(&self) -> bool {
        !self.home && !self.all && self.channels.is_empty()
    }

    /// Wire header; `None` when the target is empty (nothing is sent).
    /// Channels are sorted and deduplicated, then capped at `MAX_TARGET_TAGS`.
    pub fn header(&self) -> Option<Vec<u8>> {
        if self.is_empty() {
            return None;
        }
        let mut names: Vec<&str> = self.channels.iter().map(String::as_str).collect();
        names.sort_unstable();
        names.dedup();
        names.truncate(MAX_TARGET_TAGS);
        let mut b0 = (names.len() as u8) << COUNT_SHIFT;
        if self.home {
            b0 |= FLAG_HOME;
        }
        if self.all {
            b0 |= FLAG_ALL;
        }
        let mut out = Vec::with_capacity(1 + names.len() * 4);
        out.push(b0);
        for n in names {
            out.extend_from_slice(&channel_tag(n));
        }
        Some(out)
    }
}

/// A parsed target header: home flag, all flag and the addressed channel tags.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Header {
    pub home: bool,
    pub all: bool,
    pub tags: Vec<Tag>,
}

/// Split a decrypted payload into header + Opus bytes. Rejects an empty
/// target, reserved bits, more than `MAX_TARGET_TAGS` tags, a truncated tag
/// list and a header with no audio behind it.
pub fn parse(payload: &[u8]) -> Option<(Header, &[u8])> {
    let (&b0, rest) = payload.split_first()?;
    if b0 & RESERVED_MASK != 0 {
        return None;
    }
    let home = b0 & FLAG_HOME != 0;
    let all = b0 & FLAG_ALL != 0;
    let n = ((b0 >> COUNT_SHIFT) & COUNT_MASK) as usize;
    if n > MAX_TARGET_TAGS || (!home && !all && n == 0) || rest.len() <= n * 4 {
        return None;
    }
    let (tag_bytes, audio) = rest.split_at(n * 4);
    let (chunks, _) = tag_bytes.as_chunks::<4>();
    let tags = chunks.to_vec();
    Some((Header { home, all, tags }, audio))
}

/// What a receiver does with a frame it can hear.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Heard {
    Home,
    Channel,
    All,
}

/// Play or drop. `same_channel` = the sender stands on my channel.
pub fn decide(h: &Header, same_channel: bool, my_tag: Tag) -> Option<Heard> {
    if h.home && same_channel {
        Some(Heard::Home)
    } else if h.tags.contains(&my_tag) {
        Some(Heard::Channel)
    } else if h.all {
        Some(Heard::All)
    } else {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tag_is_first_four_bytes_of_sha256() {
        use sha2::{Digest, Sha256};
        assert_eq!(channel_tag("alpha"), Sha256::digest(b"alpha")[..4]);
        assert_ne!(channel_tag("alpha"), channel_tag("bravo"));
    }
    #[test]
    fn home_only_header_is_one_byte() {
        let t = TxTarget { home: true, ..Default::default() };
        assert_eq!(t.header().unwrap(), vec![0b0000_0001]);
    }
    #[test]
    fn one_channel_header_is_five_bytes() {
        let t = TxTarget { channels: vec!["alpha".into()], ..Default::default() };
        let h = t.header().unwrap();
        assert_eq!(h.len(), 5);
        assert_eq!(h[0], 1 << 2);
        assert_eq!(h[1..], channel_tag("alpha"));
    }
    #[test]
    fn empty_target_has_no_header() {
        assert!(TxTarget::default().is_empty());
        assert!(TxTarget::default().header().is_none());
    }
    #[test]
    fn channels_are_sorted_deduped_and_capped_at_eight() {
        let mut names: Vec<String> = (0..12).map(|i| format!("c{i:02}")).collect();
        names.push("c00".into());
        let h = TxTarget { channels: names, ..Default::default() }.header().unwrap();
        assert_eq!(h[0] >> 2, 8);
        assert_eq!(h.len(), 1 + 8 * 4);
        assert_eq!(h[1..5], channel_tag("c00"));
    }
    #[test]
    fn parse_round_trips_and_returns_the_audio() {
        let t = TxTarget { home: true, all: true, channels: vec!["alpha".into()] };
        let mut wire = t.header().unwrap();
        wire.extend_from_slice(b"opus");
        let (h, audio) = parse(&wire).unwrap();
        assert_eq!(h, Header { home: true, all: true, tags: vec![channel_tag("alpha")] });
        assert_eq!(audio, b"opus");
    }
    #[test]
    fn parse_rejects_empty_target() {
        assert!(parse(&[0, 1, 2, 3]).is_none());
    }
    #[test]
    fn parse_rejects_unknown_bits() {
        assert!(parse(&[0b0100_0001, 9]).is_none());
        assert!(parse(&[0b1000_0001, 9]).is_none());
    }
    #[test]
    fn parse_rejects_more_than_eight_tags() {
        let mut w = vec![9 << 2];
        w.extend_from_slice(&[0; 40]);
        assert!(parse(&w).is_none());
    }
    #[test]
    fn parse_rejects_truncated_tag_list() {
        assert!(parse(&[2 << 2, 1, 2, 3, 4, 5, 6]).is_none());
        assert!(parse(&[]).is_none());
    }
    #[test]
    fn parse_rejects_header_without_audio() {
        assert!(parse(&[0b0000_0001]).is_none());
        let mut w = vec![1 << 2];
        w.extend_from_slice(&channel_tag("a"));
        assert!(parse(&w).is_none());
    }
    #[test]
    fn decide_covers_the_spec_table() {
        let mine = channel_tag("alpha");
        let h = |home, all, tags: &[&str]| Header {
            home,
            all,
            tags: tags.iter().map(|t| channel_tag(t)).collect(),
        };
        assert_eq!(decide(&h(true, false, &[]), true, mine), Some(Heard::Home));
        assert_eq!(decide(&h(true, false, &[]), false, mine), None);
        assert_eq!(decide(&h(false, false, &["alpha"]), false, mine), Some(Heard::Channel));
        assert_eq!(decide(&h(false, false, &["bravo"]), true, mine), None, "home must not hear a targeted call");
        assert_eq!(decide(&h(false, false, &["bravo", "alpha"]), false, mine), Some(Heard::Channel));
        assert_eq!(decide(&h(true, false, &["bravo"]), true, mine), Some(Heard::Home));
        assert_eq!(decide(&h(false, true, &[]), false, mine), Some(Heard::All));
        assert_eq!(decide(&h(true, true, &[]), true, mine), Some(Heard::Home));
        assert_eq!(decide(&h(false, false, &["alpha"]), true, mine), Some(Heard::Channel));
        // Precedence: a named channel beats "all"; "all" beats an unmatched home.
        assert_eq!(decide(&h(false, true, &["alpha"]), false, mine), Some(Heard::Channel));
        assert_eq!(decide(&h(true, true, &[]), false, mine), Some(Heard::All));
    }
}
