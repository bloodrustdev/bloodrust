//! `cargo bloodrust skill` / `init-skill`: install the official agent skill pack.

use std::fs;
use std::path::PathBuf;

pub(crate) const EMBEDDED_SKILL: &str = include_str!("../../../skills/bloodrust/SKILL.md");

const AGENTS_SNIPPET: &str = "\
## bloodrust (agents)

- Orient with `cargo bloodrust query ... --json` (symbols, impls, callers, unsafe, deps).
- After edits: `cargo bloodrust recheck --json`.
- Before finishing: `cargo bloodrust audit --strict --json` and project `cargo bloodrust bench`.
- Skill pack: `cargo bloodrust init-skill` or see `skills/bloodrust/SKILL.md`.
";

/// Options for [`run`].
#[derive(Debug, Clone)]
pub struct SkillOptions {
    pub dir: PathBuf,
    pub snippet_only: bool,
    pub dry_run: bool,
}

impl Default for SkillOptions {
    fn default() -> Self {
        Self {
            dir: PathBuf::from(".claude/skills/bloodrust"),
            snippet_only: false,
            dry_run: false,
        }
    }
}

pub fn run(opts: &SkillOptions) -> i32 {
    if opts.snippet_only {
        print!("{AGENTS_SNIPPET}");
        return 0;
    }
    let skill_path = opts.dir.join("SKILL.md");
    if opts.dry_run {
        println!("would write {}", skill_path.display());
        println!("--- snippet for AGENTS.md / CLAUDE.md ---");
        print!("{AGENTS_SNIPPET}");
        return 0;
    }
    if let Some(parent) = skill_path.parent() {
        if let Err(err) = fs::create_dir_all(parent) {
            eprintln!("error: cannot create {}: {err}", parent.display());
            return 1;
        }
    }
    match fs::write(&skill_path, EMBEDDED_SKILL) {
        Ok(()) => {
            println!("installed {}", skill_path.display());
            println!();
            println!("--- add to AGENTS.md or CLAUDE.md ---");
            print!("{AGENTS_SNIPPET}");
            0
        }
        Err(err) => {
            eprintln!("error: cannot write {}: {err}", skill_path.display());
            1
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};

    #[test]
    fn embedded_skill_matches_repo_file() {
        let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../skills/bloodrust/SKILL.md");
        let disk = fs::read_to_string(path).expect("read skills/bloodrust/SKILL.md");
        assert_eq!(disk, EMBEDDED_SKILL);
    }

    #[test]
    fn init_skill_writes_skill_md() {
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let id = NEXT.fetch_add(1, Ordering::SeqCst);
        let dir = std::env::temp_dir().join(format!("bloodrust-skill-{id}"));
        let _ = fs::remove_dir_all(&dir);
        let code = run(&SkillOptions {
            dir: dir.clone(),
            snippet_only: false,
            dry_run: false,
        });
        assert_eq!(code, 0);
        let written = fs::read_to_string(dir.join("SKILL.md")).expect("SKILL.md");
        assert!(written.contains("bloodrust agent workflows"));
        let _ = fs::remove_dir_all(&dir);
    }
}
