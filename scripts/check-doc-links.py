#!/usr/bin/env python3
"""Check the relative links and anchors of the documentation.

Every markdown file under the given roots is read, and every inline link is
resolved against the file that holds it. A link is reported when the target
file does not exist, when it points at a directory with no ``README.md``, or
when its anchor names no heading of the target.

External links (``http``, ``https``, ``mailto``) are not followed: the check is
about the trees of the repository, not about the network.

Usage:
    python3 scripts/check-doc-links.py [--root DIR ...] [--file FILE ...]

Without ``--root`` or ``--file`` it checks ``docs`` and ``SYNTAX.md``.
"""

from __future__ import annotations

import argparse
import re
import sys
import unicodedata
from dataclasses import dataclass
from pathlib import Path

FENCE = re.compile(r"^\s*(```|~~~)")
HEADING = re.compile(r"^(#+)\s+(.*?)\s*#*\s*$")
INLINE_CODE = re.compile(r"`[^`]*`")
LINK = re.compile(r"(?<!!)\[([^\]]*)\]\(([^)\s]*)(?:\s+\"[^\"]*\")?\)")
REFERENCE = re.compile(r"^\s*\[[^\]]+\]:\s*(\S+)")
EXTERNAL = ("http://", "https://", "mailto:", "tel:", "ftp://", "data:")


@dataclass
class Finding:
    path: Path
    line: int
    target: str
    reason: str


def strip_code(text: str) -> str:
    """Blank out fences and inline spans so links inside code are left alone."""
    out: list[str] = []
    fenced = False
    fence_marker = ""
    for line in text.splitlines():
        if FENCE.match(line):
            marker = FENCE.match(line).group(1)
            if not fenced:
                fenced, fence_marker = True, marker
                out.append("")
                continue
            if marker == fence_marker:
                fenced, fence_marker = False, ""
                out.append("")
                continue
        out.append("" if fenced else INLINE_CODE.sub("", line))
    return "\n".join(out)


def slug(text: str) -> str:
    """Turn a heading into the anchor GitHub gives it."""
    text = INLINE_CODE.sub("", text)
    text = re.sub(r"!?\[([^\]]*)\]\([^)]*\)", r"\1", text)
    text = text.strip().lower()
    kept = []
    for ch in text:
        if ch in " -_":
            kept.append(ch)
            continue
        cat = unicodedata.category(ch)
        if cat[0] in "LN":
            kept.append(ch)
    text = "".join(kept)
    text = re.sub(r"\s", "-", text)
    return text


def anchors_of(path: Path) -> set[str]:
    text = strip_code(path.read_text(encoding="utf-8", errors="replace"))
    seen: dict[str, int] = {}
    anchors: set[str] = set()
    for line in text.splitlines():
        match = HEADING.match(line)
        if not match:
            continue
        base = slug(match.group(2))
        if base in seen:
            seen[base] += 1
            anchors.add(f"{base}-{seen[base]}")
        else:
            seen[base] = 0
            anchors.add(base)
    return anchors


def link_targets(path: Path) -> list[tuple[int, str]]:
    text = strip_code(path.read_text(encoding="utf-8", errors="replace"))
    found: list[tuple[int, str]] = []
    for lineno, line in enumerate(text.splitlines(), 1):
        for match in LINK.finditer(line):
            found.append((lineno, match.group(2)))
        ref = REFERENCE.match(line)
        if ref:
            found.append((lineno, ref.group(1)))
    return found


def resolve(path: Path, target: str) -> tuple[Path, str, str] | None:
    """Resolve a link target, or explain why it cannot be resolved."""
    if not target or target.startswith("#"):
        return path, target[1:] if target.startswith("#") else "", ""
    if target.startswith(EXTERNAL):
        return None
    if "://" in target:
        return None
    raw_path, _, anchor = target.partition("#")
    raw_path = raw_path.split("?")[0]
    if not raw_path:
        return path, anchor, ""
    candidate = (path.parent / raw_path).resolve()
    if candidate.is_dir():
        candidate = candidate / "README.md"
    if not candidate.exists():
        return candidate, anchor, "file does not exist"
    return candidate, anchor, ""


def check_file(path: Path, cache: dict[Path, set[str]]) -> list[Finding]:
    findings: list[Finding] = []
    for lineno, target in link_targets(path):
        resolved = resolve(path, target)
        if resolved is None:
            continue
        candidate, anchor, reason = resolved
        if reason:
            findings.append(Finding(path, lineno, target, reason))
            continue
        if not anchor:
            continue
        suffix = candidate.suffix.lower()
        if suffix not in (".md", ".markdown", ".mr", ""):
            continue
        if candidate not in cache:
            cache[candidate] = anchors_of(candidate)
        if anchor not in cache[candidate]:
            findings.append(
                Finding(path, lineno, target, f"no heading '{anchor}' in {candidate.name}")
            )
    return findings


def collect(root: Path) -> list[Path]:
    if root.is_file():
        return [root]
    return sorted(root.rglob("*.md"))


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--root", action="append", default=[], help="directory to walk")
    parser.add_argument("--file", action="append", default=[], help="single file to check")
    args = parser.parse_args()

    here = Path(__file__).resolve().parent.parent
    targets: list[Path] = []
    for given in args.root:
        targets.extend(collect(Path(given).resolve()))
    for given in args.file:
        targets.append(Path(given).resolve())
    if not targets:
        targets.extend(collect(here / "docs"))
        syntax = here / "SYNTAX.md"
        if syntax.is_file():
            targets.append(syntax)

    cache: dict[Path, set[str]] = {}
    findings: list[Finding] = []
    for path in targets:
        if path.suffix.lower() not in (".md", ".markdown"):
            continue
        findings.extend(check_file(path, cache))

    for finding in findings:
        try:
            shown = finding.path.relative_to(here)
        except ValueError:
            shown = finding.path
        print(f"{shown}:{finding.line}: {finding.target} — {finding.reason}")

    print()
    print(f"{len(targets)} files checked, {len(findings)} broken link(s)")
    return 1 if findings else 0


if __name__ == "__main__":
    sys.exit(main())
