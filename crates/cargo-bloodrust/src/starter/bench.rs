use std::{hint::black_box, time::Instant};

fn main() {
    let start = Instant::now();
    for i in 0..100_000 {
        black_box(PACKAGE::hot(black_box(i)));
    }
    println!("100000 calls in {:?}", start.elapsed());

    // Linux exposes the process peak resident set in KiB.
    if let Ok(status) = std::fs::read_to_string("/proc/self/status") {
        if let Some(line) = status.lines().find(|line| line.starts_with("VmHWM:")) {
            let peak: u64 = line.split_whitespace().nth(1).unwrap().parse().unwrap();
            let limit: u64 = include_str!("../bloodrust.toml")
                .lines()
                .filter_map(|line| line.split_once('='))
                .find(|(key, _)| key.trim() == "max_rss_kib")
                .expect("missing max_rss_kib")
                .1
                .trim()
                .parse()
                .unwrap();
            assert!(peak <= limit, "peak RSS was {peak} KiB");
        }
    }
}
