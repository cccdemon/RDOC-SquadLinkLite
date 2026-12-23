//! Hands finished voice datagrams to the OS: one system call per datagram,
//! or on Linux several datagrams per call (`sendmmsg`).
//!
//! Only the hand-over differs. Which datagram goes to which address, its
//! bytes and the order they are handed over in are the same on both paths,
//! and nothing ever waits: a datagram the OS does not take now is dropped
//! and counted, never kept for the next tick.

use std::io;
use std::net::SocketAddr;

/// Most datagrams handed over in one system call.
pub const MAX_BATCH: usize = 64;

/// What one hand-over round did, in datagrams unless said otherwise.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct Sent {
    /// Taken by the OS.
    pub accepted: u64,
    /// Bytes of the accepted datagrams.
    pub bytes: u64,
    /// Dropped because the send buffer was full.
    pub full: u64,
    /// Dropped for any other error.
    pub failed: u64,
    /// System calls made.
    pub calls: u64,
    /// Batch calls that took only a part of what they were given.
    pub partial: u64,
}

/// A system call for several datagrams: how many from the start it took.
pub(crate) type Many<'a, D> = dyn FnMut(&[(SocketAddr, D)]) -> io::Result<usize> + 'a;
/// A system call for one datagram.
pub(crate) type One<'a, D> = dyn FnMut(&(SocketAddr, D)) -> io::Result<()> + 'a;

/// Hands `out` over in order, `batch` datagrams per call of `many`
/// (`batch <= 1`: every datagram through `one`).
///
/// `many` answers how many datagrams from the start of its slice the OS
/// took. Fewer than given: the call is repeated with the rest only, so no
/// datagram is handed over twice. `WouldBlock`: the rest of that batch is
/// dropped (voice is useless late). Any other error, or a call that took
/// nothing without an error: the rest of that batch gets one attempt each
/// through `one` and is dropped where that fails. Every step either ends a
/// batch or moves forward by at least one datagram, so the number of calls
/// is bounded by the number of datagrams.
pub(crate) fn send_batched<D: AsRef<[u8]>>(
    out: &[(SocketAddr, D)],
    batch: usize,
    many: &mut Many<'_, D>,
    one: &mut One<'_, D>,
) -> Sent {
    let mut s = Sent::default();
    let mut singly = |s: &mut Sent, rest: &[(SocketAddr, D)]| {
        for d in rest {
            s.calls += 1;
            match one(d) {
                Ok(()) => {
                    s.accepted += 1;
                    s.bytes += d.1.as_ref().len() as u64;
                }
                Err(e) if e.kind() == io::ErrorKind::WouldBlock => s.full += 1,
                Err(_) => s.failed += 1,
            }
        }
    };
    if batch <= 1 {
        singly(&mut s, out);
        return s;
    }
    for chunk in out.chunks(batch.min(MAX_BATCH)) {
        let mut rest = chunk;
        while !rest.is_empty() {
            s.calls += 1;
            match many(rest) {
                Ok(n) if n > 0 => {
                    let n = n.min(rest.len());
                    s.accepted += n as u64;
                    s.bytes += rest[..n].iter().map(|d| d.1.as_ref().len() as u64).sum::<u64>();
                    if n < rest.len() {
                        s.partial += 1;
                    }
                    rest = &rest[n..];
                }
                Err(e) if e.kind() == io::ErrorKind::WouldBlock => {
                    s.full += rest.len() as u64;
                    rest = &[];
                }
                // An error that is one datagram's (the call reports only
                // the first one's), or no progress at all: one bounded
                // attempt for each of the rest.
                Ok(_) | Err(_) => {
                    singly(&mut s, rest);
                    rest = &[];
                }
            }
        }
    }
    s
}

/// One `sendmmsg` call for `batch` on a non-blocking tokio socket: how many
/// datagrams from the start the kernel took. `WouldBlock` when the send
/// buffer takes none (tokio's readiness is cleared as `try_io` requires).
#[cfg(target_os = "linux")]
pub(crate) fn sendmmsg(socket: &tokio::net::UdpSocket, batch: &[(SocketAddr, Vec<u8>)]) -> io::Result<usize> {
    use std::os::fd::AsRawFd;
    if batch.is_empty() {
        return Ok(0);
    }
    // Addresses, buffers and headers stay where they are until the call
    // below returned: `batch` is borrowed for the whole function and the
    // three vectors are not touched after the headers point into them.
    let addrs: Vec<socket2::SockAddr> = batch.iter().map(|(a, _)| socket2::SockAddr::from(*a)).collect();
    let mut iov: Vec<libc::iovec> =
        batch.iter().map(|(_, d)| libc::iovec { iov_base: d.as_ptr() as *mut libc::c_void, iov_len: d.len() }).collect();
    let iov_ptr = iov.as_mut_ptr();
    let mut hdrs: Vec<libc::mmsghdr> = Vec::with_capacity(batch.len());
    for (i, addr) in addrs.iter().enumerate() {
        // SAFETY: `mmsghdr` is a plain C struct for which all-zero is a
        // valid value (null pointers, zero lengths).
        let mut h: libc::mmsghdr = unsafe { std::mem::zeroed() };
        h.msg_hdr.msg_name = addr.as_ptr() as *mut libc::c_void;
        h.msg_hdr.msg_namelen = addr.len();
        // SAFETY: `i < iov.len()`, the pointer stays inside the allocation.
        h.msg_hdr.msg_iov = unsafe { iov_ptr.add(i) };
        h.msg_hdr.msg_iovlen = 1;
        hdrs.push(h);
    }
    let fd = socket.as_raw_fd();
    socket.try_io(tokio::io::Interest::WRITABLE, || {
        // SAFETY: `hdrs` holds `hdrs.len()` initialised headers; each
        // points at one address in `addrs` and one buffer of `batch` through
        // `iov`, all alive and unmodified for the duration of the call. The
        // kernel only reads the addresses and the payload.
        let r = unsafe { libc::sendmmsg(fd, hdrs.as_mut_ptr(), hdrs.len() as libc::c_uint, libc::MSG_DONTWAIT) };
        if r < 0 {
            Err(io::Error::last_os_error())
        } else {
            Ok(r as usize)
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::VecDeque;

    fn dgrams(n: usize) -> Vec<(SocketAddr, Vec<u8>)> {
        (0..n).map(|i| (SocketAddr::from(([127, 0, 0, 1], 1000 + i as u16)), vec![i as u8; 10 + i])).collect()
    }

    fn full() -> io::Error {
        io::ErrorKind::WouldBlock.into()
    }

    fn hard() -> io::Error {
        io::Error::from_raw_os_error(1)
    }

    /// Runs `send_batched` against scripted answers; returns the report,
    /// what `many` was called with (as index ranges into `out`) and the
    /// indexes `one` was called with.
    fn run(n: usize, batch: usize, mut answers: VecDeque<io::Result<usize>>, one_ok: impl Fn(usize) -> io::Result<()>) -> (Sent, Vec<(usize, usize)>, Vec<usize>) {
        let out = dgrams(n);
        let base = out.as_ptr() as usize;
        let size = std::mem::size_of::<(SocketAddr, Vec<u8>)>();
        let (mut calls, mut singles) = (Vec::new(), Vec::new());
        let s = send_batched(
            &out,
            batch,
            &mut |b| {
                let start = (b.as_ptr() as usize - base) / size;
                calls.push((start, b.len()));
                answers.pop_front().unwrap_or(Ok(b.len()))
            },
            &mut |d| {
                let i = (d as *const _ as usize - base) / size;
                singles.push(i);
                one_ok(i)
            },
        );
        (s, calls, singles)
    }

    fn bytes(range: std::ops::Range<usize>) -> u64 {
        range.map(|i| 10 + i as u64).sum()
    }

    #[test]
    fn an_empty_round_makes_no_call() {
        for batch in [1, 32] {
            let (s, calls, singles) = run(0, batch, VecDeque::new(), |_| Ok(()));
            assert_eq!(s, Sent::default());
            assert!(calls.is_empty() && singles.is_empty());
        }
    }

    #[test]
    fn single_sending_hands_over_one_by_one_in_order() {
        let (s, calls, singles) = run(5, 1, VecDeque::new(), |i| if i == 2 { Err(full()) } else if i == 4 { Err(hard()) } else { Ok(()) });
        assert!(calls.is_empty());
        assert_eq!(singles, vec![0, 1, 2, 3, 4]);
        assert_eq!(s, Sent { accepted: 3, bytes: bytes(0..2) + 13, full: 1, failed: 1, calls: 5, partial: 0 });
    }

    #[test]
    fn full_batches_and_the_rest_go_out_at_once() {
        // One datagram, exactly one batch, exactly two, two and a rest.
        for (n, want) in [(1, vec![(0, 1)]), (32, vec![(0, 32)]), (64, vec![(0, 32), (32, 32)]), (70, vec![(0, 32), (32, 32), (64, 6)])] {
            let (s, calls, singles) = run(n, 32, VecDeque::new(), |_| panic!("no single send"));
            assert_eq!(calls, want, "{n} datagrams");
            assert!(singles.is_empty());
            assert_eq!(s, Sent { accepted: n as u64, bytes: bytes(0..n), full: 0, failed: 0, calls: want.len() as u64, partial: 0 });
        }
        // A batch size above the limit is the limit.
        let (_, calls, _) = run(130, 1000, VecDeque::new(), |_| Ok(()));
        assert_eq!(calls, vec![(0, 64), (64, 64), (128, 2)]);
    }

    #[test]
    fn a_partial_send_continues_with_the_rest_only() {
        // The work order's example: 19 of 32 are taken, then the buffer is full.
        let (s, calls, singles) = run(32, 32, VecDeque::from([Ok(19), Err(full())]), |_| panic!("no single send"));
        assert_eq!(calls, vec![(0, 32), (19, 13)], "the second call holds only the 13 open ones");
        assert!(singles.is_empty());
        assert_eq!(s, Sent { accepted: 19, bytes: bytes(0..19), full: 13, failed: 0, calls: 2, partial: 1 });
        // Taken in three parts: nothing twice, nothing left out.
        let (s, calls, _) = run(32, 32, VecDeque::from([Ok(10), Ok(10), Ok(12)]), |_| panic!("no single send"));
        assert_eq!(calls, vec![(0, 32), (10, 22), (20, 12)]);
        assert_eq!(s, Sent { accepted: 32, bytes: bytes(0..32), full: 0, failed: 0, calls: 3, partial: 2 });
    }

    #[test]
    fn a_full_buffer_drops_that_batch_and_the_next_one_is_still_tried() {
        let (s, calls, singles) = run(40, 32, VecDeque::from([Err(full())]), |_| panic!("no single send"));
        assert_eq!(calls, vec![(0, 32), (32, 8)]);
        assert!(singles.is_empty());
        assert_eq!(s, Sent { accepted: 8, bytes: bytes(32..40), full: 32, failed: 0, calls: 2, partial: 0 });
    }

    #[test]
    fn a_hard_error_gets_one_single_attempt_per_open_datagram() {
        // 5 are taken, then the call fails for the sixth: each of the 27
        // open ones is tried once on its own; the sixth fails there too.
        let (s, calls, singles) = run(32, 32, VecDeque::from([Ok(5), Err(hard())]), |i| if i == 5 { Err(hard()) } else if i == 9 { Err(full()) } else { Ok(()) });
        assert_eq!(calls, vec![(0, 32), (5, 27)]);
        assert_eq!(singles, (5..32).collect::<Vec<_>>());
        assert_eq!(s, Sent { accepted: 30, bytes: bytes(0..32) - 15 - 19, full: 1, failed: 1, calls: 2 + 27, partial: 1 });
    }

    #[test]
    fn a_call_that_takes_nothing_cannot_loop() {
        let (s, calls, singles) = run(3, 32, VecDeque::from([Ok(0)]), |_| Err(hard()));
        assert_eq!(calls, vec![(0, 3)]);
        assert_eq!(singles, vec![0, 1, 2]);
        assert_eq!(s, Sent { accepted: 0, bytes: 0, full: 0, failed: 3, calls: 4, partial: 0 });
        // An answer larger than what was given counts as all of it.
        let (s, _, _) = run(3, 32, VecDeque::from([Ok(99)]), |_| panic!("no single send"));
        assert_eq!(s.accepted, 3);
    }

    /// The same prepared datagrams through both paths: every receiver gets
    /// the same bytes in the same order.
    #[cfg(target_os = "linux")]
    async fn both_paths_deliver_the_same(bind: &str) {
        use tokio::net::UdpSocket;
        let Ok(sender) = UdpSocket::bind(bind).await else {
            eprintln!("skipped: cannot bind {bind}");
            return;
        };
        let mut receivers = Vec::new();
        for _ in 0..5 {
            receivers.push(UdpSocket::bind(bind).await.unwrap());
        }
        // 70 datagrams (two full batches of 32 and a rest), several per
        // receiver, sizes up to the largest datagram the router writes.
        let out: Vec<(SocketAddr, Vec<u8>)> = (0..70usize)
            .map(|i| {
                let len = if i % 7 == 0 { singularity_protocol::voice::MAX_DATAGRAM_BYTES } else { 40 + i };
                (receivers[i % 5].local_addr().unwrap(), (0..len).map(|b| (b ^ i) as u8).collect())
            })
            .collect();
        let mut seen: Vec<Vec<Vec<Vec<u8>>>> = Vec::new();
        for batch in [1usize, 32, 64] {
            // A socket the reactor has not looked at yet counts as not
            // ready; the router's socket is long past that.
            sender.writable().await.unwrap();
            let s = send_batched(&out, batch, &mut |b| sendmmsg(&sender, b), &mut |(a, d)| sender.try_send_to(d, *a).map(|_| ()));
            assert_eq!((s.accepted, s.full, s.failed, s.partial), (70, 0, 0, 0), "batch {batch}");
            assert_eq!(s.bytes, out.iter().map(|d| d.1.len() as u64).sum::<u64>());
            assert_eq!(s.calls, if batch == 1 { 70 } else { 70usize.div_ceil(batch) as u64 });
            let mut got = Vec::new();
            for r in &receivers {
                let mut mine = Vec::new();
                let mut buf = vec![0u8; 2048];
                for _ in 0..14 {
                    let (n, from) = tokio::time::timeout(std::time::Duration::from_secs(2), r.recv_from(&mut buf)).await.expect("a datagram is missing").unwrap();
                    assert_eq!(from, sender.local_addr().unwrap());
                    mine.push(buf[..n].to_vec());
                }
                got.push(mine);
            }
            seen.push(got);
        }
        let want: Vec<Vec<Vec<u8>>> = (0..5).map(|r| out.iter().enumerate().filter(|(i, _)| i % 5 == r).map(|(_, d)| d.1.clone()).collect()).collect();
        for (got, batch) in seen.iter().zip([1, 32, 64]) {
            assert_eq!(got, &want, "batch {batch}: same bytes, same order per receiver (loopback keeps it)");
        }
    }

    #[cfg(target_os = "linux")]
    #[tokio::test]
    async fn single_and_batched_sending_deliver_the_same_over_ipv4() {
        both_paths_deliver_the_same("127.0.0.1:0").await;
    }

    #[cfg(target_os = "linux")]
    #[tokio::test]
    async fn single_and_batched_sending_deliver_the_same_over_ipv6() {
        both_paths_deliver_the_same("[::1]:0").await;
    }

    #[cfg(target_os = "linux")]
    #[tokio::test]
    async fn an_empty_batch_is_no_system_call_error() {
        let s = tokio::net::UdpSocket::bind("127.0.0.1:0").await.unwrap();
        assert_eq!(sendmmsg(&s, &[]).unwrap(), 0);
    }
}
