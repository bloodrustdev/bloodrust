# bloodrust-skills

From the checkout root, run one command for your agent. These copy the three starter folders into your personal skills directory, updating any same-named files. For Grok Bot, set GROK_SKILLS_DIR if your runner uses a custom discovery directory.

| Agent | Install |
| --- | --- |
| Grok Bot | `d="${GROK_SKILLS_DIR:-$HOME/.grok/skills}" && mkdir -p "$d" && cp -R skills/bloodrust-* "$d/"` |
| Claude Code | `mkdir -p ~/.claude/skills && cp -R skills/bloodrust-* ~/.claude/skills/` |
| Codex | `mkdir -p ~/.agents/skills && cp -R skills/bloodrust-* ~/.agents/skills/` |

Start a fresh session in your Rust project. Install the CLI once with
`cargo install --git https://github.com/bloodrustdev/bloodrust cargo-bloodrust --locked`.

- [Audit](bloodrust-audit/SKILL.md) with "Use bloodrust-audit on the parser and rank findings by evidence."
- [Rewrite](bloodrust-rewrite/SKILL.md) with "Use bloodrust-rewrite on the parser, keeping our MSRV."
- [Benchmark](bloodrust-benchmark/SKILL.md) with "Use bloodrust-benchmark to compare HEAD with main on the same corpus."

The [general command guide](bloodrust/SKILL.md) is available separately.
Validate from the checkout with `python3 scripts/check_skills.py` (requires PyYAML).

## House style

Every bloodrust surface (CLIs, site, posters, issue cards, receipts, videos) follows the Blood Hex house style in [docs/STYLE.md](https://github.com/bloodrustdev/bloodrust/blob/main/docs/STYLE.md). Read it before changing any user-facing output or visual.
