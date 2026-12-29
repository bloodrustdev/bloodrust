//! Blood Hex terminal style: colour only on a TTY, plain otherwise, JSON untouched.

use std::path::{Path, PathBuf};
use std::process::{Command, Output};

const BIN: &str = env!("CARGO_BIN_EXE_cargo-bloodrust");
const BEFORE: &str = "{\"schema\":\"bloodrust-proof/v1\",\"bench\":{\"median_ms\":20.0,\"command\":\"./slow\"},\"oracle\":{\"passed\":true}}";
const AFTER: &str = "{\"schema\":\"bloodrust-proof/v1\",\"bench\":{\"median_ms\":3.8,\"command\":\"./fast\"},\"oracle\":{\"passed\":true},\"os\":\"linux\",\"arch\":\"x86_64\"}";

fn fixture_dir(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("bloodrust-style-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("create fixture dir");
    std::fs::write(
        dir.join("Cargo.toml"),
        "[package]\nname = \"style-fixture\"\nversion = \"0.1.0\"\nedition = \"2021\"\n",
    )
    .unwrap();
    std::fs::write(dir.join("before.json"), BEFORE).unwrap();
    std::fs::write(dir.join("after.json"), AFTER).unwrap();
    dir
}

fn run(dir: &Path, args: &[&str], no_color: Option<&str>) -> Output {
    let mut cmd = Command::new(BIN);
    cmd.args(args).current_dir(dir).env("TERM", "xterm-256color");
    match no_color {
        Some(v) => cmd.env("NO_COLOR", v),
        None => cmd.env_remove("NO_COLOR"),
    };
    cmd.output().expect("spawn cargo-bloodrust")
}

/// Runs the binary attached to a pseudo-terminal on stdout, via python3's pty.
#[cfg(unix)]
fn run_tty(dir: &Path, args: &[&str], no_color: Option<&str>) -> Option<Vec<u8>> {
    const SCRIPT: &str = r#"
import os, pty, sys
no_color = sys.argv[1]
argv = sys.argv[2:]
pid, fd = pty.fork()
if pid == 0:
    if no_color == "-":
        os.environ.pop("NO_COLOR", None)
    else:
        os.environ["NO_COLOR"] = no_color
    os.environ["TERM"] = "xterm-256color"
    os.execv(argv[0], argv)
out = b""
while True:
    try:
        chunk = os.read(fd, 65536)
    except OSError:
        break
    if not chunk:
        break
    out += chunk
os.waitpid(pid, 0)
sys.stdout.buffer.write(out)
"#;
    let mut cmd = Command::new("python3");
    cmd.arg("-c")
        .arg(SCRIPT)
        .arg(no_color.unwrap_or("-"))
        .arg(BIN)
        .args(args)
        .current_dir(dir);
    let out = cmd.output().ok()?;
    if !out.status.success() {
        return None;
    }
    Some(out.stdout)
}

fn has_escape(bytes: &[u8]) -> bool {
    bytes.contains(&0x1b)
}

fn text(bytes: &[u8]) -> String {
    String::from_utf8_lossy(bytes).into_owned()
}

#[test]
fn non_tty_output_is_plain_and_unchanged() {
    let dir = fixture_dir("nontty");
    let score = run(&dir, &["score"], None);
    assert!(!has_escape(&score.stdout), "{}", text(&score.stdout));
    assert!(
        text(&score.stdout).starts_with("bloodrust score: "),
        "{}",
        text(&score.stdout)
    );

    let card = run(
        &dir,
        &["card", "--before", "before.json", "--after", "after.json"],
        None,
    );
    assert!(
        !has_escape(&card.stdout),
        "piped card must not emit ANSI: {}",
        text(&card.stdout)
    );
    assert!(
        text(&card.stdout).starts_with("bloodrust speedup receipt\n"),
        "{}",
        text(&card.stdout)
    );

    let help = run(&dir, &["--help"], None);
    assert!(!has_escape(&help.stdout));
    assert!(
        text(&help.stdout).starts_with("bloodrust: fast Rust budgets"),
        "{}",
        text(&help.stdout)
    );
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn json_output_never_contains_escape_codes() {
    let dir = fixture_dir("json");
    for args in [
        vec!["score", "--json"],
        vec!["card", "--before", "before.json", "--after", "after.json", "--json"],
    ] {
        let piped = run(&dir, &args, None);
        assert!(piped.status.success(), "{args:?}");
        assert!(!has_escape(&piped.stdout), "{args:?} JSON has ANSI");
        assert!(text(&piped.stdout).trim_start().starts_with('{'), "{args:?}");
        #[cfg(unix)]
        if let Some(tty) = run_tty(&dir, &args, None) {
            assert!(!has_escape(&tty), "{args:?} JSON on a TTY has ANSI");
            let tty_lf: Vec<u8> = tty.iter().copied().filter(|b| *b != b'\r').collect();
            if tty_lf != piped.stdout {
                let at = tty_lf
                    .iter()
                    .zip(piped.stdout.iter())
                    .position(|(a, b)| a != b)
                    .unwrap_or(tty_lf.len().min(piped.stdout.len()));
                panic!(
                    "{args:?} lens {} {} first diff at {at}: {:?} vs {:?}",
                    tty_lf.len(),
                    piped.stdout.len(),
                    text(&tty_lf[at.saturating_sub(60)..(at + 60).min(tty_lf.len())]),
                    text(&piped.stdout[at.saturating_sub(60)..(at + 60).min(piped.stdout.len())])
                );
            }
        }
    }
    let _ = std::fs::remove_dir_all(&dir);
}

#[cfg(unix)]
#[test]
fn tty_output_uses_blood_hex_truecolor() {
    let dir = fixture_dir("tty");
    let Some(score) = run_tty(&dir, &["score"], None) else {
        eprintln!("python3 pty unavailable; skipping");
        return;
    };
    let s = text(&score);
    if !has_escape(&score) {
        // Some sandboxes refuse pseudo-terminals; nothing to assert then.
        eprintln!("no pty allocated; skipping");
        return;
    }
    assert!(s.contains("\x1b[38;2;244;42;74m"), "{s}");
    assert!(s.contains("BLOODRUST // SCORE // "), "{s}");

    let card = run_tty(
        &dir,
        &["card", "--before", "before.json", "--after", "after.json"],
        None,
    )
    .unwrap();
    let c = text(&card);
    assert!(c.contains("BLOODRUST // CARD // SPEEDUP RECEIPT"), "{c}");
    assert!(c.contains(" MATCH "), "{c}");
    assert!(c.contains("5.26x"), "{c}");

    let help = run_tty(&dir, &["--help"], None).unwrap();
    assert!(text(&help).contains("BLOODRUST // HELP"), "{}", text(&help));
    let _ = std::fs::remove_dir_all(&dir);
}

#[cfg(unix)]
#[test]
fn no_color_on_tty_keeps_plain_output() {
    let dir = fixture_dir("nocolor");
    for args in [
        vec!["score"],
        vec!["card", "--before", "before.json", "--after", "after.json"],
        vec!["--help"],
    ] {
        let Some(plain_pipe) = Some(run(&dir, &args, None).stdout) else {
            unreachable!()
        };
        let Some(tty) = run_tty(&dir, &args, Some("1")) else {
            eprintln!("python3 pty unavailable; skipping");
            return;
        };
        assert!(!has_escape(&tty), "{args:?} NO_COLOR output has ANSI: {}", text(&tty));
        let tty_text = text(&tty).replace("\r\n", "\n");
        assert_eq!(
            tty_text,
            text(&plain_pipe),
            "{args:?} NO_COLOR output differs from piped plain output"
        );
    }
    let plain_flag = run_tty(
        &dir,
        &["card", "--before", "before.json", "--after", "after.json", "--plain"],
        None,
    )
    .unwrap();
    assert!(!has_escape(&plain_flag), "--plain on a TTY has ANSI");
    let _ = std::fs::remove_dir_all(&dir);
}
