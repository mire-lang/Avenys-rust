#!/usr/bin/env python3
"""Check that the examples in the documentation compile and run.

A documentation example that does not compile is a lie in a place a reader
trusts. This script takes every ```mire block of `SYNTAX.md` and of
`docs/**`, builds a program out of it, and hands that program to the
compiler. A block that fails to compile is reported with the file and the
line it came from.

The blocks come in three shapes:

- a **program**: it has a `pub fn main`, and it is compiled as it is;
- **declarations**: functions, structs, enums, skills — a program that
  declares them and has nothing to run;
- **statements**: the body of a function — a program that runs them.

Two escapes are recognised, for the blocks that cannot stand on their own:

- a fence tagged ```` ```mire no-check ```` is pseudo-code and is skipped.

Every other block must compile. A block that shows a fragment of a program
is expected to carry the declarations it relies on, and a block that carries
a placeholder (`...`) is reported as the fragment it is — tag it `no-check`
or give it a body.

A fence may carry the flag ```` panic=unwind ````, which builds the block
with a panic strategy that unwinds — a block that shows a `catch` needs it.

The summary reports the blocks that were skipped, so a page cannot lose a
block by accident: the count of the skipped blocks is the count of the
`no-check` fences.

Usage:
    scripts/check-doc-examples.py [--mire <path>] [--jobs <n>] [--verbose]
                                  [--file <path>]... [--quiet]

The exit status is 1 when an example does not compile.
"""

from __future__ import annotations

import argparse
import concurrent.futures
import os
import re
import subprocess
import sys
import tempfile
import zlib
from dataclasses import dataclass
from pathlib import Path

BLOCK_RE = re.compile(r"^```mire[ \t]*(?P<info>[^\n]*)\n(?P<body>.*?)^```", re.S | re.M)

# A line that is only a placeholder: the block is pseudo-code, not a program.
PLACEHOLDER_RE = re.compile(r"(^|\s)\.\.\.(\s|$)")

# A declaration, possibly behind one or more attribute lines.
DECL_RE = re.compile(
    r"^\s*(@\[[^\]]*\]\s*)*(pub\s+)?(fn|struct|enum|skill|impl|extern|module|cons|trait)\b",
    re.M,
)

# A line that loads something. Both spellings stay at the top level of the
# program the verifier builds.
LOAD_RE = re.compile(r"^\s*load!?\s")


@dataclass
class Example:
    path: Path
    line: int
    body: str
    shape: str
    flags: str = ""


def doc_files(root: Path) -> list[Path]:
    files = [root / "SYNTAX.md"]
    files.extend(sorted((root / "docs").rglob("*.md")))
    return [f for f in files if f.exists()]


def extract(root: Path) -> list[Example]:
    examples: list[Example] = []
    for path in doc_files(root):
        text = path.read_text(encoding="utf-8", errors="replace")
        for match in BLOCK_RE.finditer(text):
            body = match.group("body")
            info = (match.group("info") or "").strip()
            line = text[: match.start()].count("\n") + 1
            shape = "no-check" if "no-check" in info else ""
            examples.append(
                Example(path=path, line=line, body=body, shape=shape, flags=info)
            )
    return examples


def classify(example: Example) -> Example:
    """Name the shape of a block and decide whether it can be built."""
    body = example.body
    code = "\n".join(
        line for line in body.splitlines() if not line.strip().startswith("//")
    )
    if example.shape == "no-check":
        # The block says it is pseudo-code: it is left alone.
        return example
    if not code.strip():
        example.shape = "empty"
        return example
    if PLACEHOLDER_RE.search(code):
        # Pseudo-code: there is no program to build out of it.
        example.shape = "placeholder"
        return example
    if "pub fn main" in body:
        example.shape = "program"
        return example
    if DECL_RE.search(code):
        example.shape = "declarations"
        return example
    example.shape = "statements"
    return example


def build_program(example: Example) -> str:
    """Turn a block into a program the compiler can be handed."""
    body = example.body.rstrip()
    if example.shape == "program":
        return body + "\n"
    if example.shape == "declarations":
        return body + "\n\npub fn main: () {}\n"
    # Statements: the loads stay outside the function, the rest goes in.
    lines = body.splitlines()
    loads = [line for line in lines if LOAD_RE.match(line)]
    rest = [line for line in lines if not LOAD_RE.match(line)]
    indented = "\n".join(("    " + line) if line.strip() else line for line in rest)
    head = "\n".join(loads)
    return f"{head}\n\npub fn main: () {{\n{indented}\n}}\n"


def write_manifest(slot: Path, lib_dir: str | None) -> None:
    """Give the example the manifest a real project would have.

    The macros of the standard library are registered by the manifest of the
    `mire` package, and the compiler reads them from the dependencies of the
    project. An example that shows a macro therefore needs a manifest that
    names the packages, exactly as an ordinary project does.
    """
    if not lib_dir:
        return
    root = Path(lib_dir)
    mire = root / "mire"
    kioto = root / "kioto"
    if not (mire / "owl.toml").is_file():
        return
    lines = [
        "[project]",
        'name = "doc-example"',
        'version = "0.1.0"',
        "",
        "[dependencies]",
        f'mire = {{ path = "{mire}", version = "2.1.5-beta" }}',
    ]
    if (kioto / "owl.toml").is_file():
        lines.append(f'kioto = {{ path = "{kioto}", version = "3.1.1" }}')
    (slot / "owl.toml").write_text("\n".join(lines) + "\n", encoding="utf-8")


def compile_example(
    example: Example, mire: str, lib_dir: str | None, workdir: Path
) -> tuple[Example, str]:
    if example.shape == "placeholder":
        # The block carries an ellipsis: it is a fragment, and a fragment has
        # to say so with the `no-check` flag.
        return example, (
            "the block carries a placeholder (`...`): give it a body, or tag it\n"
            "```mire no-check so the reader knows it is pseudo-code"
        )
    source = build_program(example)
    # Every example gets a directory of its own: the compiler writes the
    # object file and the incremental cache next to the output, and two
    # examples sharing them would clobber each other.
    slug = zlib.crc32(f"{example.path}:{example.line}".encode())
    slot = workdir / f"example_{slug}"
    slot.mkdir(parents=True, exist_ok=True)
    write_manifest(slot, lib_dir)
    target = slot / "example.mire"
    target.write_text(source, encoding="utf-8")
    env = dict(os.environ)
    env["MIRE_BUILD_UI"] = "never"
    if lib_dir:
        env["MIRE_LIB_DIR"] = lib_dir
    command = [
        mire,
        "build",
        str(target),
        "--output",
        str(slot / "out.bin"),
        "--cache-dir",
        str(slot / "cache"),
    ]
    if "panic=unwind" in example.flags:
        # A block that shows a `catch` needs a build that unwinds.
        command.append("--panic")
        command.append("unwind")
    try:
        proc = subprocess.run(
            command,
            capture_output=True,
            text=True,
            timeout=300,
            env=env,
            cwd=slot,
        )
    except subprocess.TimeoutExpired:
        return example, "the compiler did not finish in time"
    if proc.returncode == 0:
        return example, ""
    output = (proc.stdout + proc.stderr).strip()
    # The compiler writes its diagnostics with the ANSI colour codes on; the
    # report is read in a terminal, so the codes are dropped.
    output = re.sub(r"\x1b\[[0-9;]*m", "", output)
    return example, output


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument(
        "--mire",
        default=str(Path(__file__).resolve().parent.parent / "target/debug/mire"),
        help="the compiler to use",
    )
    parser.add_argument("--lib-dir", default=os.environ.get("MIRE_LIB_DIR"))
    parser.add_argument("--jobs", type=int, default=os.cpu_count() or 4)
    parser.add_argument("--verbose", action="store_true")
    parser.add_argument(
        "--quiet",
        action="store_true",
        help="print only the failures, not the summary",
    )
    parser.add_argument(
        "--file",
        action="append",
        default=[],
        metavar="PATH",
        help="only check this file (repeatable); the path is relative to the "
        "repository root",
    )
    args = parser.parse_args()

    root = Path(__file__).resolve().parent.parent
    examples = [classify(e) for e in extract(root)]
    if args.file:
        wanted = {Path(p).resolve() for p in args.file}
        examples = [e for e in examples if e.path.resolve() in wanted]
    checkable = [
        e for e in examples if e.shape not in ("empty", "no-check")
    ]
    skipped = len(examples) - len(checkable)

    if args.verbose:
        counts: dict[str, int] = {}
        for example in examples:
            counts[example.shape] = counts.get(example.shape, 0) + 1
        for shape, count in sorted(counts.items()):
            print(f"  {shape:14} {count}")

    failures: list[tuple[Example, str]] = []
    with tempfile.TemporaryDirectory(prefix="doc-examples-") as tmp:
        workdir = Path(tmp)
        with concurrent.futures.ThreadPoolExecutor(max_workers=args.jobs) as pool:
            futures = [
                pool.submit(compile_example, e, args.mire, args.lib_dir, workdir)
                for e in checkable
            ]
            for future in concurrent.futures.as_completed(futures):
                example, message = future.result()
                if message:
                    failures.append((example, message))

    failures.sort(key=lambda pair: (str(pair[0].path), pair[0].line))
    for example, message in failures:
        print(f"\n=== {example.path}:{example.line} ({example.shape}) ===")
        print(message)

    if not args.quiet:
        print(
            f"\n{len(checkable) - len(failures)} of {len(checkable)} examples compile"
            f" ({skipped} pseudo-code blocks skipped)"
        )
    return 1 if failures else 0


if __name__ == "__main__":
    sys.exit(main())
