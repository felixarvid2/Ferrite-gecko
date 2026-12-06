use std::io::{self, Cursor, Read};
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, Instant};

use lode_net::body::read_body;
use lode_net::limits::BODY_CHUNK_BYTES;
use lode_net::{CancelToken, FetchError, FetchResponse};

fn far() -> Instant {
    Instant::now() + Duration::from_secs(60)
}

/// Never ends; records the largest buffer it was offered and the number of reads.
struct Endless {
    max_buf: Arc<AtomicUsize>,
    reads: Arc<AtomicUsize>,
}

impl Read for Endless {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        self.max_buf.fetch_max(buf.len(), Ordering::Relaxed);
        self.reads.fetch_add(1, Ordering::Relaxed);
        buf.fill(b'x');
        Ok(buf.len())
    }
}

/// One byte per read, with a delay.
struct Slow(Duration);

impl Read for Slow {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        std::thread::sleep(self.0);
        buf[0] = b'x';
        Ok(1)
    }
}

#[test]
fn within_limit() {
    let cancel = CancelToken::new();
    assert_eq!(
        read_body(&mut Cursor::new(b"hello".to_vec()), 5, far(), &cancel).unwrap(),
        b"hello"
    );
    assert_eq!(
        read_body(&mut Cursor::new(Vec::new()), 0, far(), &cancel).unwrap(),
        b""
    );
    // A multi-chunk body is read completely.
    let data = vec![7u8; BODY_CHUNK_BYTES * 3 + 5];
    let got = read_body(
        &mut Cursor::new(data.clone()),
        data.len() as u64,
        far(),
        &cancel,
    )
    .unwrap();
    assert_eq!(got, data);
    // A saturating limit does not overflow.
    assert_eq!(
        read_body(&mut Cursor::new(b"x".to_vec()), u64::MAX, far(), &cancel).unwrap(),
        b"x"
    );
}

#[test]
fn one_byte_over_is_too_large() {
    let cancel = CancelToken::new();
    assert_eq!(
        read_body(&mut Cursor::new(b"hello!".to_vec()), 5, far(), &cancel),
        Err(FetchError::TooLarge { limit: 5 })
    );
    assert_eq!(
        read_body(&mut Cursor::new(b"x".to_vec()), 0, far(), &cancel),
        Err(FetchError::TooLarge { limit: 0 })
    );
}

#[test]
fn endless_reader_stops_at_limit_plus_one() {
    let max_buf = Arc::new(AtomicUsize::new(0));
    let reads = Arc::new(AtomicUsize::new(0));
    let mut r = Endless {
        max_buf: max_buf.clone(),
        reads: reads.clone(),
    };
    let limit = 100_000u64;
    assert_eq!(
        read_body(&mut r, limit, far(), &CancelToken::new()),
        Err(FetchError::TooLarge { limit })
    );
    // Never offered a buffer bigger than the chunk, and read about limit / chunk times.
    assert!(max_buf.load(Ordering::Relaxed) <= BODY_CHUNK_BYTES);
    assert!(reads.load(Ordering::Relaxed) <= 100_000 / BODY_CHUNK_BYTES + 2);
}

#[test]
fn deadline() {
    let start = Instant::now();
    let r = read_body(
        &mut Slow(Duration::from_millis(5)),
        u64::MAX,
        start + Duration::from_millis(60),
        &CancelToken::new(),
    );
    assert_eq!(r, Err(FetchError::TimedOut));
    assert!(start.elapsed() < Duration::from_secs(5));
    // A deadline in the past fails before any read.
    let r = read_body(
        &mut Cursor::new(b"x".to_vec()),
        10,
        Instant::now() - Duration::from_secs(1),
        &CancelToken::new(),
    );
    assert_eq!(r, Err(FetchError::TimedOut));
}

#[test]
fn cancellation() {
    let cancel = CancelToken::new();
    cancel.cancel();
    assert_eq!(
        read_body(&mut Cursor::new(b"x".to_vec()), 10, far(), &cancel),
        Err(FetchError::Cancelled)
    );

    // Cancelled from another thread while reading a slow stream.
    let cancel = CancelToken::new();
    let c2 = cancel.clone();
    let t = std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(30));
        c2.cancel();
    });
    let r = read_body(
        &mut Slow(Duration::from_millis(2)),
        u64::MAX,
        far(),
        &cancel,
    );
    t.join().unwrap();
    assert_eq!(r, Err(FetchError::Cancelled));
}

#[test]
fn cancel_checked_between_chunks() {
    struct CancelAfter(CancelToken, usize);
    impl Read for CancelAfter {
        fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
            if self.1 == 0 {
                self.0.cancel();
            } else {
                self.1 -= 1;
            }
            buf[0] = 1;
            Ok(1)
        }
    }
    let cancel = CancelToken::new();
    let r = read_body(
        &mut CancelAfter(cancel.clone(), 3),
        u64::MAX,
        far(),
        &cancel,
    );
    assert_eq!(r, Err(FetchError::Cancelled));
}

#[test]
fn errors_and_interrupts() {
    struct Flaky(u32);
    impl Read for Flaky {
        fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
            self.0 += 1;
            match self.0 {
                1 | 2 => Err(io::ErrorKind::Interrupted.into()),
                3 => {
                    buf[..2].copy_from_slice(b"ok");
                    Ok(2)
                }
                _ => Ok(0),
            }
        }
    }
    let cancel = CancelToken::new();
    assert_eq!(read_body(&mut Flaky(0), 10, far(), &cancel).unwrap(), b"ok");

    struct Broken;
    impl Read for Broken {
        fn read(&mut self, _: &mut [u8]) -> io::Result<usize> {
            Err(io::Error::other("boom"))
        }
    }
    assert_eq!(
        read_body(&mut Broken, 10, far(), &cancel),
        Err(FetchError::Io("boom".into()))
    );

    // An endless stream of Interrupted errors is stopped by the deadline.
    struct AlwaysInterrupted;
    impl Read for AlwaysInterrupted {
        fn read(&mut self, _: &mut [u8]) -> io::Result<usize> {
            Err(io::ErrorKind::Interrupted.into())
        }
    }
    assert_eq!(
        read_body(
            &mut AlwaysInterrupted,
            10,
            Instant::now() + Duration::from_millis(30),
            &cancel
        ),
        Err(FetchError::TimedOut)
    );
}

#[test]
fn response_read_limited_checks_content_length_first() {
    struct MustNotRead;
    impl Read for MustNotRead {
        fn read(&mut self, _: &mut [u8]) -> io::Result<usize> {
            panic!("body must not be read");
        }
    }
    let mut resp = FetchResponse::new(
        200,
        vec![("Content-Length".into(), "1000".into())],
        Box::new(MustNotRead),
    );
    assert_eq!(resp.header("content-length"), Some("1000"));
    assert_eq!(
        resp.read_limited(999, far(), &CancelToken::new()),
        Err(FetchError::TooLarge { limit: 999 })
    );

    // A lying (too small) Content-Length is still bounded by the reader limit.
    let mut resp = FetchResponse::new(
        200,
        vec![("content-length".into(), "3".into())],
        Box::new(Cursor::new(vec![0u8; 50])),
    );
    assert_eq!(
        resp.read_limited(10, far(), &CancelToken::new()),
        Err(FetchError::TooLarge { limit: 10 })
    );
    // Garbage Content-Length is ignored.
    let mut resp = FetchResponse::new(
        200,
        vec![("content-length".into(), "abc".into())],
        Box::new(Cursor::new(b"hey".to_vec())),
    );
    assert_eq!(
        resp.read_limited(10, far(), &CancelToken::new()).unwrap(),
        b"hey"
    );
}
