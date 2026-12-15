//! Human-readable build progress.
//!
//! A build used to be silent until it failed or printed its artifact path. This
//! module makes the compiler say what it is doing: which source file started the
//! build, the module graph it is following (as a tree, using the same glyphs
//! `owl new` prints its scaffold with), and how long each phase took. The point
//! is to let a reader estimate a build from the shape of its input instead of
//! waiting for it blind.
//!
//! It is presentation only. Nothing here changes what the compiler emits, and
//! the machine-readable `OWL_PROGRESS` stream in `build_support` is untouched.
//!
//! Control:
//!   - `MIRE_BUILD_UI=never|0|off`  disable
//!   - `MIRE_BUILD_UI=always|1|on`  force on, even in quiet (test) builds
//!   - otherwise                    on for normal builds, quiet for `mire test`
//!
//! Colors are used only when stderr is a terminal and `NO_COLOR` is unset, so a
//! captured stream (Owl pipes the compiler's output) stays plain text.

use std::collections::{HashMap, HashSet};
use std::io::{IsTerminal, Write};
use std::path::{Path, PathBuf};

use super::config::{BuildMode, BuildOptions, OptLevel};
use super::manifest::find_project_root;
use crate::incremental::{LoadedFile, LoadedProgram};

/// The most tree lines printed before the rest is collapsed into a count.
const TREE_LINE_CAP: usize = 80;

const RESET: &str = "\x1b[0m";
const BOLD: &str = "\x1b[1m";
const DIM: &str = "\x1b[2m";
const CYAN: &str = "\x1b[36m";
const GREEN: &str = "\x1b[32m";

fn ui_env() -> Option<String> {
    std::env::var("MIRE_BUILD_UI")
        .ok()
        .map(|v| v.to_ascii_lowercase())
}

fn forced_on() -> bool {
    matches!(
        ui_env().as_deref(),
        Some("1") | Some("always") | Some("on") | Some("force")
    )
}

fn forced_off() -> bool {
    matches!(
        ui_env().as_deref(),
        Some("0") | Some("never") | Some("off") | Some("no")
    )
}

/// Whether the human-readable build UI is enabled for this process.
pub(super) fn enabled() -> bool {
    !forced_off()
}

fn color() -> bool {
    if forced_off() || std::env::var_os("NO_COLOR").is_some() {
        return false;
    }
    std::io::stderr().is_terminal()
}

fn paint(code: &str, text: &str) -> String {
    if color() {
        format!("{code}{text}{RESET}")
    } else {
        text.to_string()
    }
}

/// A per-build reporter. `active` is false for quiet builds (`mire test`), so
/// every method becomes a no-op and the parallel test runner writes nothing.
pub(super) struct BuildUi {
    active: bool,
}

impl BuildUi {
    pub(super) fn for_build(options: &BuildOptions) -> Self {
        let active = enabled() && (!options.test_mode || forced_on());
        Self { active }
    }

    /// Header printed as soon as the build begins.
    pub(super) fn start(&self, source_path: &Path, options: &BuildOptions) {
        if !self.active {
            return;
        }
        let action = if options.test_mode { "test" } else { "build" };
        let shown = short_path(source_path);
        let mut line = format!(
            "{} {} · {}",
            paint(BOLD, "mire"),
            action,
            paint(CYAN, &shown)
        );
        // The profile and optimization level are the two knobs that change how
        // long a build takes, so they belong on the first line of the estimate.
        line.push_str(&format!(
            " {}",
            paint(
                DIM,
                &format!(
                    "· {} · opt {}",
                    match options.mode {
                        BuildMode::Debug => "debug",
                        BuildMode::Release => "release",
                    },
                    opt_label(options.opt_level)
                )
            )
        ));
        if let Some(target) = options.c_defs.target.as_deref() {
            if !target.is_empty() {
                line.push_str(&format!(" {}", paint(DIM, &format!("· {target}"))));
            }
        }
        let _ = writeln!(std::io::stderr(), "{line}");
    }

    /// The module graph the compiler followed, drawn as a tree.
    pub(super) fn tree(&self, loaded: &LoadedProgram, source_path: &Path) {
        if !self.active {
            return;
        }
        let base = display_base(source_path);
        let canonical = source_path
            .canonicalize()
            .unwrap_or_else(|_| source_path.to_path_buf());
        let root = if loaded.files.contains_key(&canonical) {
            canonical
        } else {
            // The loader keys files by their canonical path. When the caller
            // handed us a path that resolves elsewhere, fall back to the single
            // entry that names this file.
            loaded
                .files
                .keys()
                .find(|key| key.file_name() == source_path.file_name())
                .cloned()
                .unwrap_or_else(|| source_path.to_path_buf())
        };
        let lines = tree_lines(&root, &loaded.files, &base);
        let source_lines: usize = loaded.sources.values().map(|text| text.lines().count()).sum();
        let source_bytes: usize = loaded.sources.values().map(String::len).sum();
        let mut out = std::io::stderr();
        let _ = writeln!(
            out,
            "  {} {}",
            paint(DIM, "modules"),
            paint(
                DIM,
                &format!(
                    "{} file(s) · {} lines · {:.1} KiB",
                    loaded.files.len(),
                    source_lines,
                    source_bytes as f64 / 1024.0
                )
            ),
        );
        for line in lines {
            let _ = writeln!(out, "  {line}");
        }
        let _ = writeln!(out);
    }

    /// One line per completed phase. `elapsed` is the phase; `total` is the
    /// build so far, so the reader can see the shape of the remaining time.
    pub(super) fn phase(&self, phase: &str, elapsed_ms: u64, total_ms: u64) {
        if !self.active {
            return;
        }
        let label = match phase {
            "load" => "load     ",
            "analyse" => "analyse  ",
            "mir" => "mir      ",
            "llvm" => "llvm     ",
            "link" => "link     ",
            other => other,
        };
        // A phase that took no measurable time (cached pass) is still shown, so
        // the reader can tell it ran rather than guess from an absence.
        let elapsed = if elapsed_ms == 0 {
            "<1".to_string()
        } else {
            elapsed_ms.to_string()
        };
        let _ = writeln!(
            std::io::stderr(),
            "  {} {} {}",
            paint(DIM, "·"),
            label,
            paint(DIM, &format!("{elapsed} ms  (total {total_ms} ms)")),
        );
    }

    /// A fully cached build: the tree already ran, so only the shortcut remains.
    pub(super) fn cache_hit(&self, total_ms: u64) {
        if !self.active {
            return;
        }
        let _ = writeln!(
            std::io::stderr(),
            "  {} {}",
            paint(GREEN, "✓"),
            paint(
                GREEN,
                &format!("cached, nothing to rebuild ({total_ms} ms)")
            ),
        );
    }

    /// Final line of a full build.
    pub(super) fn done(&self, total_ms: u64) {
        if !self.active {
            return;
        }
        let _ = writeln!(
            std::io::stderr(),
            "  {} {}",
            paint(GREEN, "✓"),
            paint(GREEN, &format!("done in {total_ms} ms")),
        );
    }
}

fn opt_label(level: OptLevel) -> &'static str {
    match level {
        OptLevel::O0 => "O0",
        OptLevel::O1 => "O1",
        OptLevel::O2 => "O2",
        OptLevel::O3 => "O3",
        OptLevel::Os => "Os",
        OptLevel::Oz => "Oz",
    }
}

/// The directory relative paths in the tree are measured from: the project root
/// when there is one, otherwise the directory of the entry file.
fn display_base(source_path: &Path) -> PathBuf {
    if let Some(root) = find_project_root(source_path.parent().unwrap_or_else(|| Path::new("."))) {
        return root;
    }
    source_path
        .parent()
        .unwrap_or_else(|| Path::new("."))
        .to_path_buf()
}

fn short_path(path: &Path) -> String {
    let canonical = path.canonicalize().unwrap_or_else(|_| path.to_path_buf());
    let base = display_base(path);
    match canonical.strip_prefix(&base) {
        Ok(relative) if !relative.as_os_str().is_empty() => relative.display().to_string(),
        _ => {
            if let Some(home) = std::env::var_os("HOME").map(PathBuf::from) {
                if let Ok(rest) = canonical.strip_prefix(&home) {
                    return format!("~/{}", rest.display());
                }
            }
            canonical.display().to_string()
        }
    }
}

fn display_path(base: &Path, path: &Path) -> String {
    if let Ok(relative) = path.strip_prefix(base) {
        let text = relative.display().to_string();
        if !text.is_empty() {
            return text;
        }
    }
    if let Some(home) = std::env::var_os("HOME").map(PathBuf::from) {
        if let Ok(rest) = path.strip_prefix(&home) {
            return format!("~/{}", rest.display());
        }
    }
    path.display().to_string()
}

/// Render the module graph rooted at `root` into display lines.
///
/// Shared modules are drawn once: a later path to an already-expanded file is
/// shown with `(shown above)` and not walked again, so a diamond of imports does
/// not multiply the output. Cycles are impossible in a successful load, but the
/// walker still guards on the current path so a malformed cache cannot recurse
/// forever. The output is capped so a large library graph cannot bury the phases
/// that follow it.
fn tree_lines(root: &Path, files: &HashMap<PathBuf, LoadedFile>, base: &Path) -> Vec<String> {
    let mut out = Vec::new();
    let mut rendered: HashSet<PathBuf> = HashSet::new();
    let mut stack: Vec<PathBuf> = Vec::new();
    walk(
        root,
        files,
        base,
        "",
        true,
        true,
        &mut out,
        &mut rendered,
        &mut stack,
    );
    if out.len() >= TREE_LINE_CAP {
        out.truncate(TREE_LINE_CAP);
        out.push("… (tree truncated)".to_string());
    }
    out
}

#[allow(clippy::too_many_arguments)]
fn walk(
    node: &Path,
    files: &HashMap<PathBuf, LoadedFile>,
    base: &Path,
    prefix: &str,
    is_last: bool,
    is_root: bool,
    out: &mut Vec<String>,
    rendered: &mut HashSet<PathBuf>,
    stack: &mut Vec<PathBuf>,
) {
    if out.len() >= TREE_LINE_CAP {
        return;
    }
    let label = display_path(base, node);
    let glyph = if is_last { "└── " } else { "├── " };

    if is_root {
        out.push(label);
    } else if rendered.contains(node) || stack.contains(&node.to_path_buf()) {
        // Already expanded somewhere above this line.
        out.push(format!("{prefix}{glyph}{label} (shown above)"));
        return;
    } else {
        out.push(format!("{prefix}{glyph}{label}"));
    }

    rendered.insert(node.to_path_buf());

    let Some(info) = files.get(node) else {
        return;
    };
    let mut deps: Vec<&PathBuf> = info
        .direct_dependencies
        .iter()
        .filter(|dep| files.contains_key(*dep))
        .collect();
    deps.sort();
    deps.dedup();

    let child_prefix = if is_root {
        String::new()
    } else if is_last {
        format!("{prefix}    ")
    } else {
        format!("{prefix}│   ")
    };

    stack.push(node.to_path_buf());
    for (index, dep) in deps.iter().enumerate() {
        let last = index + 1 == deps.len();
        walk(
            dep,
            files,
            base,
            &child_prefix,
            last,
            false,
            out,
            rendered,
            stack,
        );
    }
    stack.pop();
}

#[cfg(test)]
mod tests {
    use super::*;

    fn file(deps: &[&str]) -> LoadedFile {
        LoadedFile {
            hash: 0,
            direct_dependencies: deps.iter().map(PathBuf::from).collect(),
        }
    }

    #[test]
    fn the_tree_uses_the_owl_glyphs() {
        let mut files = HashMap::new();
        files.insert(
            PathBuf::from("/p/main.mire"),
            file(&["/p/a.mire", "/p/b.mire"]),
        );
        files.insert(PathBuf::from("/p/a.mire"), file(&["/p/c.mire"]));
        files.insert(PathBuf::from("/p/b.mire"), file(&[]));
        files.insert(PathBuf::from("/p/c.mire"), file(&[]));

        let lines = tree_lines(Path::new("/p/main.mire"), &files, Path::new("/p"));
        assert_eq!(lines[0], "main.mire");
        assert!(lines.iter().any(|l| l == "├── a.mire"), "lines: {lines:?}");
        assert!(
            lines.iter().any(|l| l == "│   └── c.mire"),
            "lines: {lines:?}"
        );
        assert!(lines.iter().any(|l| l == "└── b.mire"), "lines: {lines:?}");
    }

    #[test]
    fn a_shared_module_is_expanded_once() {
        let mut files = HashMap::new();
        files.insert(
            PathBuf::from("/p/main.mire"),
            file(&["/p/a.mire", "/p/b.mire"]),
        );
        files.insert(PathBuf::from("/p/a.mire"), file(&["/p/shared.mire"]));
        files.insert(PathBuf::from("/p/b.mire"), file(&["/p/shared.mire"]));
        files.insert(PathBuf::from("/p/shared.mire"), file(&[]));

        let lines = tree_lines(Path::new("/p/main.mire"), &files, Path::new("/p"));
        let occurrences = lines.iter().filter(|l| l.contains("shared.mire")).count();
        assert_eq!(
            occurrences, 2,
            "one expansion, one back-reference: {lines:?}"
        );
        assert!(lines.iter().any(|l| l.contains("(shown above)")));
    }

    #[test]
    fn a_wide_graph_is_truncated_to_the_cap() {
        // A root with many children: the tree stops at the cap and says so,
        // instead of printing a library graph hundreds of lines long.
        let mut files = HashMap::new();
        let mut deps: Vec<String> = Vec::new();
        for i in 0..(TREE_LINE_CAP + 20) {
            let dep = format!("/p/dep{i}.mire");
            files.insert(PathBuf::from(&dep), file(&[]));
            deps.push(dep);
        }
        let dep_refs: Vec<&str> = deps.iter().map(String::as_str).collect();
        files.insert(PathBuf::from("/p/main.mire"), file(&dep_refs));

        let lines = tree_lines(Path::new("/p/main.mire"), &files, Path::new("/p"));
        assert_eq!(lines.len(), TREE_LINE_CAP + 1);
        assert_eq!(lines.last().unwrap(), "… (tree truncated)");
    }
}
