#![cfg(unix)]
//! Blood Hex styling for bench, gate, audit, forge, pgo, perf and arena receipts.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicUsize, Ordering};

const BIN: &str = env!("CARGO_BIN_EXE_cargo-bloodrust");

struct Fixture(PathBuf);

impl Fixture {
    fn new() -> Self {
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let dir = std::env::temp_dir().join(format!(
            "bloodrust-receipts-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(dir.join("src")).unwrap();
        fs::write(
            dir.join("Cargo.toml"),
            "[package]\nname = \"receipt-fixture\"\nversion = \"0.1.0\"\nedition = \"2021\"\n",
        )
        .unwrap();
        fs::write(dir.join("src/main.rs"), "fn main() {}\n").unwrap();
        fs::write(
            dir.join("bloodrust.toml"),
            r#"version = 1

[bench]
command = "echo fast"
runs = 1

[oracle]
command = "echo ok"

[arena.demo]
rust_cmd = "echo ok"
blood_cmd = "echo ok"
oracle_check = "stdout"
iterations = 1
warmup = 0
"#,
        )
        .unwrap();
        Self(dir)
    }
}

impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

struct Case {
    name: &'static str,
    args: Vec<&'static str>,
    plain_start: &'static str,
}

fn cases() -> Vec<Case> {
    vec![
        Case {
            name: "bench",
            args: vec!["bench", "--runs", "1"],
            plain_start: "bloodrust bench\n",
        },
        Case {
            name: "gate",
            args: vec!["gate"],
            plain_start: "bloodrust gate: .\n",
        },
        Case {
            name: "audit",
            args: vec!["audit"],
            plain_start: "bloodrust audit: .\n",
        },
        Case {
            name: "forge",
            args: vec![
                "forge",
                "--dry-run",
                "--bin",
                "receipt-fixture",
                "--workload",
                "echo ok",
            ],
            plain_start: "forge plan (dry-run)\n",
        },
        Case {
            name: "pgo",
            args: vec!["pgo", "--dry-run", "--bin", "receipt-fixture", "--workload", "echo ok"],
            plain_start: "pgo plan (dry-run)\n",
        },
        Case {
            name: "perf",
            args: vec!["perf", "--cmd", "echo ok", "--runs", "1", "--warmup", "0"],
            plain_start: "bloodrust perf receipt\n",
        },
        Case {
            name: "arena",
            args: vec!["arena", "--name", "demo"],
            plain_start: "arena receipt: demo\n",
        },
    ]
}

#[derive(Clone, Copy, PartialEq)]
enum Mode {
    Pipe,
    Tty,
    NoColor,
}

fn run(dir: &Path, args: &[&str], mode: Mode, plain: bool) -> (Vec<u8>, Option<i32>) {
    let mut args: Vec<&str> = args.to_vec();
    if plain {
        args.push("--plain");
    }
    let mut cmd = if mode == Mode::Pipe {
        let mut c = Command::new(BIN);
        c.env_remove("NO_COLOR");
        c.args(&args);
        c
    } else {
        // Separate stdout from stderr and disable terminal newline translation,
        // so the captured bytes are exactly what the CLI wrote.
        const SCRIPT: &str = r#"
import os, pty, subprocess, sys, termios
master, slave = pty.openpty()
attrs = termios.tcgetattr(slave)
attrs[1] &= ~termios.OPOST
termios.tcsetattr(slave, termios.TCSANOW, attrs)
p = subprocess.Popen(sys.argv[1:], stdin=subprocess.DEVNULL, stdout=slave, stderr=subprocess.PIPE)
os.close(slave)
out = b""
while True:
    try:
        chunk = os.read(master, 65536)
    except OSError:
        break
    if not chunk:
        break
    out += chunk
os.close(master)
err = p.stderr.read()
code = p.wait()
sys.stdout.buffer.write(out)
sys.stderr.buffer.write(err)
sys.exit(code)
"#;
        let mut c = Command::new("python3");
        c.arg("-c").arg(SCRIPT).arg(BIN).args(&args);
        if mode == Mode::NoColor {
            c.env("NO_COLOR", "1");
        } else {
            c.env_remove("NO_COLOR");
        }
        c
    };
    let out = cmd
        .current_dir(dir)
        .env("TERM", "xterm-256color")
        .output()
        .expect("run cargo-bloodrust");
    assert!(
        !out.stdout.is_empty(),
        "{args:?} produced no stdout (exit {:?}): {}",
        out.status.code(),
        String::from_utf8_lossy(&out.stderr)
    );
    (out.stdout, out.status.code())
}

fn s(bytes: &[u8]) -> String {
    String::from_utf8_lossy(bytes).into_owned()
}

fn strip(bytes: &[u8]) -> String {
    let input = s(bytes);
    let mut out = String::new();
    let mut chars = input.chars();
    while let Some(c) = chars.next() {
        if c == '\x1b' {
            assert_eq!(chars.next(), Some('['));
            for e in chars.by_ref() {
                if e == 'm' {
                    break;
                }
            }
        } else {
            out.push(c);
        }
    }
    out
}

#[test]
fn receipt_commands_use_blood_hex_on_color_terminals() {
    let f = Fixture::new();
    for case in cases() {
        let (_, piped_code) = run(&f.0, &case.args, Mode::Pipe, false);
        let (out, code) = run(&f.0, &case.args, Mode::Tty, false);
        let header = format!("BLOODRUST // {} // ", case.name.to_uppercase());
        assert!(
            s(&out).starts_with(&format!("\x1b[38;2;136;136;153m{header}")),
            "{}: {}",
            case.name,
            s(&out)
        );
        assert_eq!(code, piped_code, "{} exit code changed", case.name);
        let plain = strip(&out);
        match case.name {
            "arena" => {
                assert!(s(&out).contains("\x1b[48;2;244;42;74m"), "{plain}");
                assert!(plain.contains("MATCH"), "{plain}");
                assert!(plain.contains('█'), "{plain}");
            }
            "bench" | "gate" => {
                assert!(s(&out).contains("\x1b[48;2;244;42;74m"), "{plain}");
                assert!(plain.contains("PASS"), "{plain}");
            }
            "audit" => assert!(plain.contains("RESULT:"), "{plain}"),
            "perf" => assert!(plain.contains("VERDICT:"), "{plain}"),
            _ => assert!(plain.contains("DRY RUN"), "{plain}"),
        }
    }
}

#[test]
fn receipt_commands_print_plain_text_when_color_is_disabled() {
    let f = Fixture::new();
    for case in cases() {
        let (piped, code) = run(&f.0, &case.args, Mode::Pipe, false);
        for (mode, plain) in [
            (Mode::Pipe, false),
            (Mode::Pipe, true),
            (Mode::NoColor, false),
            (Mode::Tty, true),
        ] {
            let (out, other) = run(&f.0, &case.args, mode, plain);
            assert!(!out.contains(&0x1b), "{}: {}", case.name, s(&out));
            assert!(s(&out).starts_with(case.plain_start), "{}: {}", case.name, s(&out));
            assert_eq!(other, code, "{} exit code changed", case.name);
            if matches!(case.name, "audit") {
                assert_eq!(s(&out), s(&piped), "{} plain output changed", case.name);
            }
        }
    }
}

#[test]
fn gate_and_arena_failures_stay_explicit() {
    let f = Fixture::new();
    let config = fs::read_to_string(f.0.join("bloodrust.toml")).unwrap();
    fs::write(
        f.0.join("bloodrust.toml"),
        config
            .replace("command = \"echo ok\"", "command = \"false\"")
            .replace("blood_cmd = \"echo ok\"", "blood_cmd = \"echo different\""),
    )
    .unwrap();
    for args in [vec!["gate"], vec!["arena", "--name", "demo"]] {
        let (out, code) = run(&f.0, &args, Mode::Tty, false);
        let plain = strip(&out);
        assert_eq!(code, Some(1), "{args:?}: {plain}");
        assert!(plain.contains("FAIL"), "{args:?}: {plain}");
        if args[0] == "arena" {
            assert!(!plain.contains("MATCH"), "{plain}");
        }
    }
}

#[test]
fn receipt_json_is_unchanged_by_terminal_and_plain_flags() {
    let f = Fixture::new();
    for case in cases() {
        let mut args = case.args.clone();
        if case.name == "bench" {
            args.extend(["--json", "proof.json"]);
        } else {
            args.push("--json");
        }
        let mut outputs = Vec::new();
        let mut expected_code = None;
        for (mode, plain) in [
            (Mode::Pipe, false),
            (Mode::Tty, false),
            (Mode::Tty, true),
            (Mode::NoColor, false),
        ] {
            let (mut out, code) = run(&f.0, &args, mode, plain);
            if case.name == "bench" {
                // bench --json writes the JSON proof to a file; stdout remains
                // the human receipt.
                out = fs::read(f.0.join("proof.json")).unwrap();
            }
            assert!(!out.contains(&0x1b), "{} JSON has ANSI", case.name);
            let json = s(&out);
            assert!(
                json.trim_start().starts_with('{') && json.trim_end().ends_with('}'),
                "{}: {json}",
                case.name
            );
            assert!(json.contains("\"schema\""), "{}: {json}", case.name);
            if let Some(expected) = expected_code {
                assert_eq!(code, expected, "{} exit code changed", case.name);
            } else {
                expected_code = Some(code);
            }
            outputs.push(json);
        }
        for out in &outputs[1..] {
            if case.name == "audit" {
                assert_eq!(out.as_bytes(), outputs[0].as_bytes(), "audit JSON differs");
            } else {
                assert_eq!(
                    normalize_json(out),
                    normalize_json(&outputs[0]),
                    "{} JSON differs",
                    case.name
                );
            }
        }
    }
}

fn normalize_json(json: &str) -> String {
    // Mask measurements, timestamps and per-process temporary directories,
    // preserving every other byte, including key order and whitespace.
    const SCRIPT: &str = r#"
import re, sys
text = sys.stdin.read()
token = re.compile(r'"(?:\\.|[^"\\])*"|-?\d+(?:\.\d+)?(?:[eE][+-]?\d+)?')
def replace(m):
    t = m.group(0)
    if t.startswith('"'):
        t = re.sub(r'bloodrust-(forge|pgo)-[0-9]+', 'bloodrust-PID', t)
        # The winning kernel depends on the measured timings of equivalent commands.
        if t in ('"ship_blood"', '"ship_rust"'):
            return '"ship_winner"'
        return t
    return '0'
sys.stdout.write(token.sub(replace, text))
"#;
    use std::io::Write;
    let mut child = Command::new("python3")
        .arg("-c")
        .arg(SCRIPT)
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .spawn()
        .expect("spawn python3");
    let mut stdin = child.stdin.take().unwrap();
    let input = json.as_bytes().to_vec();
    let writer = std::thread::spawn(move || stdin.write_all(&input).unwrap());
    let out = child.wait_with_output().unwrap();
    writer.join().unwrap();
    assert!(out.status.success());
    String::from_utf8(out.stdout).unwrap()
}
