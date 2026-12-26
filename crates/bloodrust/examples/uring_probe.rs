//! Runtime io_uring capability probe and fixed-buffer round trip.
//!
//! Run with: cargo run --release -p bloodrust --example uring_probe --locked

use bloodrust::uring::{probe, Ring};
use std::io::Read;
use std::os::fd::AsRawFd;

fn main() {
    let report = probe();
    println!("capability: {}", report.summary());
    println!(
        "available={} sqpoll_available={} sqpoll_errno={:?} reason={:?} sqpoll_reason={:?}",
        report.available, report.sqpoll_available, report.sqpoll_errno, report.reason, report.sqpoll_reason
    );
    if !report.available {
        println!("roundtrip: skipped (io_uring unavailable)");
        return;
    }
    let mut ring = match Ring::open(16, true) {
        Ok(ring) => ring,
        Err(err) => {
            println!("roundtrip: ring open failed: {err}");
            return;
        }
    };
    println!(
        "ring: sqpoll_requested={} sqpoll_active={} fallback_reason={:?}",
        ring.sqpoll_requested(),
        ring.sqpoll_active(),
        ring.sqpoll_fallback_reason()
    );
    let payload = b"bloodrust io_uring fixed-buffer roundtrip receipt\n".to_vec();
    let len = payload.len();
    let sink = vec![0u8; len];
    if let Err(err) = ring.register_buffers(vec![payload, sink]) {
        println!("roundtrip: register_buffers failed: {err}");
        return;
    }
    let path = std::env::temp_dir().join(format!("bloodrust-uring-receipt-{}.tmp", std::process::id()));
    let file = match std::fs::OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(true)
        .open(&path)
    {
        Ok(file) => file,
        Err(err) => {
            println!("roundtrip: temp file failed: {err}");
            return;
        }
    };
    let fd = file.as_raw_fd();
    let written = ring.write_fixed(fd, 0, len as u32, 0);
    let read_back = ring.read_fixed(fd, 1, len as u32, 0);
    match (written, read_back) {
        (Ok(w), Ok(r)) => {
            let expected = b"bloodrust io_uring fixed-buffer roundtrip receipt\n";
            let matches = ring.registered_buffer(1) == Some(&expected[..]);
            let mut check = std::fs::File::open(&path).expect("reopen temp file");
            let mut std_contents = Vec::new();
            check.read_to_end(&mut std_contents).expect("read temp file");
            println!(
                "roundtrip: fixed write={w} read={r} buffer_match={matches} std_oracle_match={}",
                std_contents == expected
            );
        }
        (w, r) => println!("roundtrip: failed write={w:?} read={r:?}"),
    }
    let _ = std::fs::remove_file(&path);
}
