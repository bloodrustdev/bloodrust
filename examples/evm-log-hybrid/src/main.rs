//! Demo and benchmark runner for the Rust and Blood Transfer decoders.

use std::hint::black_box;
use std::process::ExitCode;
use std::time::Instant;

use bloodrust::blood_ffi::BloodError;
use evm_log_hybrid::{decode_rust, Logs, ROW_STRIDE};

const HELP: &str = "\
evm-log-hybrid [--kernel both|rust|blood] [--parity] [--logs N] [--samples N] [--seed N]

Default: check parity, then time both kernels (only Rust without --features blood-kernels).
--kernel rust|blood   time one kernel and print `bloodrust-ns-per-item: X`
--parity              compare the kernels on 32 seeded batches; needs blood-kernels
";

#[derive(Clone, Copy, PartialEq)]
enum Kernel {
    Rust,
    Blood,
}

type Decode = fn(&Logs, &mut [u8]) -> Result<u64, BloodError>;

fn kernel_fn(kernel: Kernel) -> Option<Decode> {
    match kernel {
        Kernel::Rust => Some(decode_rust),
        #[cfg(feature = "blood-kernels")]
        Kernel::Blood => Some(|logs, out| evm_log_hybrid::decode_blood(&logs.batch()?, out)),
        #[cfg(not(feature = "blood-kernels"))]
        Kernel::Blood => None,
    }
}

struct Options {
    kernel: Option<Kernel>,
    parity_only: bool,
    logs: usize,
    samples: usize,
    seed: u64,
}

fn parse() -> Result<Options, String> {
    let mut opts = Options {
        kernel: None,
        parity_only: false,
        logs: 100_000,
        samples: 101,
        seed: 42,
    };
    let mut args = std::env::args().skip(1);
    while let Some(arg) = args.next() {
        if arg == "--parity" {
            opts.parity_only = true;
            continue;
        }
        let value = args.next().ok_or_else(|| format!("`{arg}` needs a value"))?;
        let number = || value.parse::<u64>().map_err(|_| format!("`{arg}` needs a number"));
        match arg.as_str() {
            "--kernel" => {
                opts.kernel = match value.as_str() {
                    "both" => None,
                    "rust" => Some(Kernel::Rust),
                    "blood" => Some(Kernel::Blood),
                    _ => return Err(format!("unknown kernel `{value}`")),
                }
            }
            "--logs" => opts.logs = number()?.clamp(1, 10_000_000) as usize,
            "--samples" => opts.samples = number()?.clamp(1, 100_000) as usize,
            "--seed" => opts.seed = number()?,
            _ => return Err(format!("unknown option `{arg}`")),
        }
    }
    Ok(opts)
}

/// Compares both kernels on `batches` seeded batches. Returns (logs, mismatches).
fn parity(blood: Decode, seed: u64, logs_per_batch: usize, batches: u64) -> Result<(usize, u64), BloodError> {
    let mut mismatches = 0;
    for batch in 0..batches {
        let logs = Logs::synthetic(seed.wrapping_add(batch), logs_per_batch);
        let mut a = vec![0xAA; logs_per_batch * ROW_STRIDE];
        let mut b = a.clone();
        let a_rows = decode_rust(&logs, &mut a)?;
        let b_rows = blood(&logs, &mut b)?;
        mismatches += evm_log_hybrid::count_mismatches(a_rows, &a, b_rows, &b);
    }
    Ok((logs_per_batch * batches as usize, mismatches))
}

struct Timing {
    ns_per_log: f64,
    rows: u64,
}

/// Times each kernel over the same batch, interleaving samples so that drift
/// hits all of them alike. Reports the median.
fn time(kernels: &[Decode], logs: &Logs, samples: usize) -> Result<Vec<Timing>, BloodError> {
    let count = logs.topic_counts.len();
    let mut out = vec![0; count * ROW_STRIDE];
    let mut times = vec![Vec::with_capacity(samples); kernels.len()];
    let mut rows = vec![0; kernels.len()];
    // One unrecorded round warms caches and pages.
    for round in 0..=samples {
        for (k, decode) in kernels.iter().enumerate() {
            let start = Instant::now();
            rows[k] = decode(black_box(logs), black_box(&mut out))?;
            black_box(&out);
            if round > 0 {
                times[k].push(start.elapsed().as_nanos() as f64);
            }
        }
    }
    Ok(times
        .into_iter()
        .zip(rows)
        .map(|(mut t, rows)| {
            t.sort_by(f64::total_cmp);
            let median = (t[(t.len() - 1) / 2] + t[t.len() / 2]) / 2.0;
            Timing {
                ns_per_log: median / count as f64,
                rows,
            }
        })
        .collect())
}

fn print_row(name: &str, t: &Timing) {
    println!(
        "{name:<8} {:>12.2} {:>16.0} {:>10}",
        t.ns_per_log,
        1e9 / t.ns_per_log,
        t.rows
    );
}

fn run(opts: &Options) -> Result<bool, String> {
    let fail = |e: BloodError| e.to_string();
    let no_blood = || "the Blood kernel is not built in: rebuild with --features blood-kernels".to_owned();
    if opts.parity_only {
        let blood = kernel_fn(Kernel::Blood).ok_or_else(no_blood)?;
        let (total, mismatches) = parity(blood, opts.seed, 10_000, 32).map_err(fail)?;
        println!("parity: {total} logs, {mismatches} mismatches");
        println!("bloodrust-mismatches: {mismatches}");
        return Ok(mismatches == 0);
    }
    let logs = Logs::synthetic(opts.seed, opts.logs);
    if let Some(kernel) = opts.kernel {
        let decode = kernel_fn(kernel).ok_or_else(no_blood)?;
        let timing = time(&[decode], &logs, opts.samples).map_err(fail)?;
        println!("{} logs, {} transfers", opts.logs, timing[0].rows);
        println!("bloodrust-ns-per-item: {:.4}", timing[0].ns_per_log);
        return Ok(true);
    }

    println!(
        "ERC-20 Transfer decode: {} logs, seed {}, median of {} samples\n",
        opts.logs, opts.seed, opts.samples
    );
    let blood = kernel_fn(Kernel::Blood);
    let mut kernels: Vec<Decode> = vec![decode_rust];
    kernels.extend(blood);
    let timings = time(&kernels, &logs, opts.samples).map_err(fail)?;
    println!(
        "{:<8} {:>12} {:>16} {:>10}",
        "kernel", "median ns/log", "logs/sec", "transfers"
    );
    for (name, timing) in ["rust", "blood"].iter().zip(&timings) {
        print_row(name, timing);
    }
    let Some(blood) = blood else {
        println!("\nparity: SKIPPED ({})", no_blood());
        return Ok(true);
    };
    let ratio = timings[0].ns_per_log / timings[1].ns_per_log;
    println!("\nspeedup (rust time / blood time): {ratio:.2}x");
    let (total, mismatches) = parity(blood, opts.seed, opts.logs, 1).map_err(fail)?;
    let verdict = if mismatches == 0 { "PASS" } else { "FAIL" };
    println!("parity: {verdict}, {mismatches} mismatches over {total} logs");
    Ok(mismatches == 0)
}

fn main() -> ExitCode {
    let opts = match parse() {
        Ok(opts) => opts,
        Err(err) => {
            eprintln!("error: {err}\n\n{HELP}");
            return ExitCode::from(2);
        }
    };
    match run(&opts) {
        Ok(true) => ExitCode::SUCCESS,
        Ok(false) => ExitCode::FAILURE,
        Err(err) => {
            eprintln!("error: {err}");
            ExitCode::from(2)
        }
    }
}
