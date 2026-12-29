"""Validate the starter pack from any working directory."""
import re
from pathlib import Path
from urllib.parse import unquote, urlsplit

import yaml

root = Path(__file__).resolve().parents[1] / "skills"
files = set(root.rglob("*.md"))
files.update(d / "SKILL.md" for d in root.iterdir() if d.is_dir())
required = ("design-principles", "project-goals", "empirical-research")
for base in (root, root.parent / ".claude/skills"):
    files.update(base / name / "SKILL.md" for name in required)
errors = []
for path in sorted(files):
    if not path.is_file():
        errors.append(f"{path}: missing file")
        continue
    text = path.read_text(encoding="utf-8")
    if path.name == "SKILL.md":
        try:
            head, raw, body = text.split("---", 2)
            meta = yaml.safe_load(raw)
            if (head or not raw.startswith("\n") or not raw.endswith("\n")
                    or not body.startswith("\n") or not body.strip()
                    or not isinstance(meta, dict) or meta.get("name") != path.parent.name
                    or not isinstance(meta.get("description"), str)
                    or not meta["description"].strip()):
                errors.append(f"{path}: invalid skill header or body")
        except (ValueError, yaml.YAMLError) as exc:
            errors.append(f"{path}: {exc}")
    if re.search(r"\u2014|co-authored-by:|(?:generated|written|created|powered) (?:by|with) "
                 r"(?:an? )?(?:ai\b|chatgpt|openai|claude|codex|grok|copilot|gemini)", text, re.I):
        errors.append(f"{path}: prohibited punctuation or attribution")
    for link in re.findall(r"\]\(([^ )]+)|^\[[^]]+\]:\s*(\S+)", text, re.M):
        url = urlsplit(''.join(link).strip('<>'))
        if url.scheme or url.netloc:
            continue
        target = path.parent / unquote(url.path) if url.path else path
        if not target.exists():
            errors.append(f"{path}: missing {target}")
        elif url.fragment and target.is_file():
            headings = re.findall(r"^#+ (.+)$", target.read_text(), re.M)
            anchors = [re.sub(r"[^\w -]", "", h.lower()).replace(" ", "-") for h in headings]
            if unquote(url.fragment) not in anchors:
                errors.append(f"{path}: missing anchor {url.fragment}")
if errors:
    raise SystemExit("\n".join(errors))
print(f"Validated {len(files)} Markdown files in skills/ and required project skills")
