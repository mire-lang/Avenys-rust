//! Module namespace assignment.
//!
//! A `load` gives a module a short namespace: the last segment of the path.
//! That is convenient, and two packages are allowed to name a module `fs`
//! without the consumer having to know which one a bare `fs::` means. But a
//! short name is only an alias: the module's *identity* is its canonical
//! path, and two modules that would share a short name must still be
//! distinguishable.
//!
//! The rule is:
//!
//! * The first module loaded under a short name keeps it. A later module
//!   with the same short name is assigned its canonical path instead, and a
//!   warning names both modules. That makes the program's behavior depend on
//!   declaration order in the way a reader expects, instead of on whichever
//!   body happened to be inserted into the symbol table last.
//! * Every module is reachable under its canonical path no matter which
//!   prefix it ended up with. `mire::pal::fs::exists` and `kioto::fs::exists`
//!   therefore keep working when both modules exist in one program.
//! * A module reached through one load path is the same module when it is
//!   reached through another: the assignment is keyed by the resolved file,
//!   not by the spelling of the `load`.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

/// The prefix a module's declarations carry and the canonical spellings a
/// reference may use to reach it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct NamespaceAssignment {
    /// The prefix the module's declarations carry. Empty for a private
    /// module, whose symbols are used bare.
    pub(crate) prefix: String,
    /// Whether the module had to give up the short name it asked for.
    pub(crate) renamed: bool,
}

/// One program's module namespace table.
#[derive(Default)]
pub(crate) struct NamespaceRegistry {
    /// Short prefix or reserved canonical spelling -> canonical module name.
    owners: HashMap<String, String>,
    /// Resolved file -> assigned prefix. A module reached twice keeps its
    /// first assignment.
    by_module: HashMap<PathBuf, String>,
    /// Canonical module name -> assigned prefix, for the warning text.
    assigned: HashMap<String, String>,
    /// Canonical module name -> the spelling without the package root.
    short_spelling: HashMap<String, String>,
    warnings: Vec<String>,
}

impl NamespaceRegistry {
    pub(crate) fn new() -> Self {
        Self::default()
    }

    /// Warnings produced by the assignments made so far.
    pub(crate) fn warnings(&self) -> &[String] {
        &self.warnings
    }

    /// Assign a namespace to a module.
    ///
    /// `module` is the resolved file, so the same module loaded through two
    /// paths is assigned once. `candidate` is the prefix the `load` asked
    /// for (the last segment, or an explicit alias). `canonical_short` is the
    /// module path without the package root (`pal.fs` for `mire::pal::fs`)
    /// and `canonical_full` is the full spelling (`mire.pal.fs`). `private`
    /// marks the underscore modules, whose symbols are used bare.
    pub(crate) fn assign(
        &mut self,
        module: &Path,
        candidate: &str,
        canonical_short: &str,
        canonical_full: &str,
        private: bool,
    ) -> NamespaceAssignment {
        if let Some(prefix) = self.by_module.get(module) {
            return NamespaceAssignment {
                prefix: prefix.clone(),
                renamed: false,
            };
        }

        if private || candidate.is_empty() {
            self.by_module.insert(module.to_path_buf(), String::new());
            return NamespaceAssignment {
                prefix: String::new(),
                renamed: false,
            };
        }

        let candidate_taken = self.owners.contains_key(candidate);
        let prefix = if !candidate_taken {
            candidate.to_string()
        } else if !canonical_short.is_empty() && !self.owners.contains_key(canonical_short) {
            canonical_short.to_string()
        } else {
            self.unique_prefix(canonical_full)
        };

        if candidate_taken {
            let first = self
                .owners
                .get(candidate)
                .cloned()
                .unwrap_or_else(|| "<unknown>".to_string());
            self.warnings.push(format!(
                "namespace '{}' is declared by both '{}' and '{}'; '{}' keeps the short name and '{}' is reached as '{}'",
                candidate, first, canonical_full, first, canonical_full, prefix
            ));
        }

        self.owners
            .insert(prefix.clone(), canonical_full.to_string());
        // A short prefix is also an alias for the canonical spelling: reserve
        // it so a later module cannot take `pal.fs` and make a canonical
        // reference resolve to the wrong body. The declaration prefix may be
        // shorter (`fs`), but `mire::pal::fs` still strips down to it.
        if !canonical_short.is_empty() && !self.owners.contains_key(canonical_short) {
            self.owners
                .insert(canonical_short.to_string(), canonical_full.to_string());
        }
        self.assigned
            .insert(canonical_full.to_string(), prefix.clone());
        if !canonical_short.is_empty() {
            self.short_spelling
                .insert(canonical_full.to_string(), canonical_short.to_string());
        }
        self.by_module.insert(module.to_path_buf(), prefix.clone());

        NamespaceAssignment {
            prefix,
            renamed: candidate_taken,
        }
    }

    /// The canonical spellings a reference may use, mapped to the prefix the
    /// module actually carries.
    ///
    /// A module stays reachable under its canonical path even when another
    /// module took the short name first: `kioto.crypto.encode.base64` names
    /// the base64 module of Kioto's crypto package, and the module answers
    /// under whatever prefix it was assigned. The map is what turns the
    /// spelling a program wrote into the name the symbol carries.
    ///
    /// A canonical spelling without the package root is left out when another
    /// module already owns it as its prefix: the short name means that module,
    /// and the loser is still reachable through its full spelling.
    pub(crate) fn alias_map(&self) -> HashMap<String, String> {
        let mut aliases = HashMap::new();
        for (full, prefix) in &self.assigned {
            aliases.insert(full.clone(), prefix.clone());
        }
        let prefixes: HashSet<&String> = self.assigned.values().collect();
        for (full, prefix) in &self.assigned {
            let Some(short) = self.short_spelling.get(full) else {
                continue;
            };
            if prefixes.contains(short) && short != prefix {
                // Another module owns the spelling as its prefix. The short
                // name means that module.
                continue;
            }
            aliases.insert(short.clone(), prefix.clone());
        }
        aliases
    }

    fn unique_prefix(&self, base: &str) -> String {
        if base.is_empty() {
            return "module".to_string();
        }
        if !self.owners.contains_key(base) {
            return base.to_string();
        }
        for suffix in 2.. {
            let candidate = format!("{}.{}", base, suffix);
            if !self.owners.contains_key(&candidate) {
                return candidate;
            }
        }
        unreachable!()
    }
}

/// The canonical spellings of a module loaded from `segments`.
///
/// The first segment is the package name. `mire::pal::fs` is `pal.fs`
/// without the package root and `mire.pal.fs` in full; the module itself is
/// reached by both. A one-segment load (`load mire`) has no module part, so
/// both spellings are the package name.
pub(crate) fn canonical_spellings(segments: &[String]) -> (String, String) {
    let full = segments.join(".");
    if segments.len() <= 1 {
        return (full.clone(), full);
    }
    (segments[1..].join("."), full)
}

/// The canonical spelling of a local module: its path under the project root,
/// with the separators turned into dots.
///
/// A local module has no package to strip, so the whole path is its identity:
/// `tests/Modules/Namespace/second/fs.mire` is `tests.Modules.Namespace.second.fs`.
/// That is the name the module answers under when another module has already
/// taken the short name `fs`, so the path has to be spelled the same way no
/// matter which file loaded it.
pub(crate) fn local_canonical_spelling(project_root: &Path, target: &Path) -> Option<String> {
    let relative = target.strip_prefix(project_root).ok()?;
    let mut parts = Vec::new();
    for component in relative.components() {
        let part = component.as_os_str().to_string_lossy().to_string();
        let part = part
            .strip_suffix(".mire")
            .or_else(|| part.strip_suffix(".mr"))
            .unwrap_or(&part);
        parts.push(part.to_string());
    }
    if parts.is_empty() || parts.iter().any(|part| part.is_empty()) {
        return None;
    }
    Some(parts.join("."))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn assign(
        registry: &mut NamespaceRegistry,
        file: &str,
        candidate: &str,
        short: &str,
        full: &str,
    ) -> NamespaceAssignment {
        registry.assign(Path::new(file), candidate, short, full, false)
    }

    #[test]
    fn the_first_module_keeps_the_short_name() {
        let mut registry = NamespaceRegistry::new();
        let first = assign(&mut registry, "/a/fs.mire", "fs", "pal.fs", "mire.pal.fs");
        let second = assign(&mut registry, "/b/fs.mr", "fs", "fs", "kioto.fs");

        assert_eq!(first.prefix, "fs");
        assert!(!first.renamed);
        assert_eq!(second.prefix, "kioto.fs");
        assert!(second.renamed);
        assert_eq!(registry.warnings().len(), 1);
        assert!(registry.warnings()[0].contains("mire.pal.fs"));
        assert!(registry.warnings()[0].contains("kioto.fs"));
    }

    #[test]
    fn every_module_is_reachable_by_its_canonical_path() {
        let mut registry = NamespaceRegistry::new();
        let first = assign(&mut registry, "/a/fs.mire", "fs", "pal.fs", "mire.pal.fs");
        let second = assign(&mut registry, "/b/fs.mr", "fs", "fs", "kioto.fs");

        // `kioto::fs` strips to `kioto.fs`, which is exactly the prefix the
        // declarations carry. `mire::pal::fs` strips to `pal.fs`, not `fs`,
        // but `fs` is the prefix the first module kept.
        assert_eq!(first.prefix, "fs");
        assert_eq!(second.prefix, "kioto.fs");

        // Both modules are reachable under their canonical path, and every
        // spelling leads to the prefix that module actually carries.
        let aliases = registry.alias_map();
        assert_eq!(
            aliases.get("mire.pal.fs"),
            Some(&"fs".to_string()),
            "the first module is not reachable under its canonical path"
        );
        assert_eq!(
            aliases.get("pal.fs"),
            Some(&"fs".to_string()),
            "the first module is not reachable under the path without the root"
        );
        assert_eq!(
            aliases.get("kioto.fs"),
            Some(&"kioto.fs".to_string()),
            "the second module is not reachable under its canonical path"
        );
        // The short spelling of the second module is `fs`, and `fs` is the
        // prefix of the first one: the short name means that module.
        assert_eq!(
            aliases.get("fs"),
            None,
            "the short name must not lead to the module that gave it up"
        );
    }

    #[test]
    fn a_module_reached_twice_is_assigned_once() {
        let mut registry = NamespaceRegistry::new();
        let first = assign(&mut registry, "/a/fs.mire", "fs", "pal.fs", "mire.pal.fs");
        let again = assign(&mut registry, "/a/fs.mire", "fs", "pal.fs", "mire.pal.fs");

        assert_eq!(first.prefix, again.prefix);
        assert!(registry.warnings().is_empty());
    }

    #[test]
    fn a_canonical_path_is_used_when_the_short_name_is_taken_and_the_module_part_is_free() {
        let mut registry = NamespaceRegistry::new();
        assign(&mut registry, "/a/fs.mr", "fs", "fs", "kioto.fs");
        let pal = assign(
            &mut registry,
            "/a/pal/fs.mire",
            "fs",
            "pal.fs",
            "mire.pal.fs",
        );

        assert_eq!(pal.prefix, "pal.fs");
        assert!(pal.renamed);
    }

    #[test]
    fn a_private_module_stays_bare() {
        let mut registry = NamespaceRegistry::new();
        let assignment = registry.assign(
            Path::new("/a/_externs.mr"),
            "_externs",
            "fs._externs",
            "kioto.fs._externs",
            true,
        );

        assert_eq!(assignment.prefix, "");
        assert!(!assignment.renamed);
        assert!(registry.warnings().is_empty());
    }

    #[test]
    fn canonical_spellings_strip_only_the_package_root() {
        let segments = vec!["mire".to_string(), "pal".to_string(), "fs".to_string()];
        assert_eq!(
            canonical_spellings(&segments),
            ("pal.fs".to_string(), "mire.pal.fs".to_string())
        );
        let root = vec!["kioto".to_string()];
        assert_eq!(
            canonical_spellings(&root),
            ("kioto".to_string(), "kioto".to_string())
        );
    }

    #[test]
    fn the_warning_names_both_modules_and_the_prefix_the_loser_gets() {
        let mut registry = NamespaceRegistry::new();
        assign(&mut registry, "/a/fs.mire", "fs", "pal.fs", "mire.pal.fs");
        assign(&mut registry, "/b/fs.mr", "fs", "kioto.fs", "kioto.fs");

        let warning = &registry.warnings()[0];
        assert!(warning.contains("'fs'"), "{warning}");
        assert!(warning.contains("mire.pal.fs"), "{warning}");
        assert!(warning.contains("kioto.fs"), "{warning}");
        assert!(warning.contains("keeps the short name"), "{warning}");
    }

    #[test]
    fn a_canonical_path_is_reserved_for_the_module_that_owns_it() {
        let mut registry = NamespaceRegistry::new();
        // The first module keeps the short name `fs`, but `pal.fs` is
        // reserved for it: a later module must not take `pal.fs` and make
        // the canonical reference resolve to the wrong body.
        assign(&mut registry, "/a/fs.mire", "fs", "pal.fs", "mire.pal.fs");
        let other = assign(
            &mut registry,
            "/b/pal/fs.mr",
            "pal.fs",
            "other.pal.fs",
            "other.pal.fs",
        );

        assert_eq!(other.prefix, "other.pal.fs");
    }

    #[test]
    fn a_local_module_is_named_by_its_path_under_the_project_root() {
        let root = Path::new("/project");
        let target = Path::new("/project/tests/Modules/Namespace/second/fs.mire");
        assert_eq!(
            local_canonical_spelling(root, target),
            Some("tests.Modules.Namespace.second.fs".to_string())
        );

        // A file outside the project root has no path to name it by.
        assert_eq!(
            local_canonical_spelling(root, Path::new("/elsewhere/fs.mire")),
            None
        );
    }

    #[test]
    fn a_canonical_path_maps_to_the_prefix_the_module_carries() {
        let mut registry = NamespaceRegistry::new();
        // The platform layer's `encode` category takes the short name first.
        assign(
            &mut registry,
            "/a/pal/encode.mire",
            "encode",
            "pal.encode",
            "mire.pal.encode",
        );
        // Kioto's crypto package reaches its base64 module under a nested
        // canonical path, and that module keeps a short prefix of its own.
        let base64 = assign(
            &mut registry,
            "/b/crypto/encode/base64.mr",
            "base64",
            "crypto.encode.base64",
            "kioto.crypto.encode.base64",
        );
        assert_eq!(base64.prefix, "base64");

        let aliases = registry.alias_map();
        assert_eq!(aliases.get("mire.pal.encode"), Some(&"encode".to_string()));
        assert_eq!(aliases.get("pal.encode"), Some(&"encode".to_string()));
        assert_eq!(
            aliases.get("kioto.crypto.encode.base64"),
            Some(&"base64".to_string())
        );
        assert_eq!(
            aliases.get("crypto.encode.base64"),
            Some(&"base64".to_string())
        );
    }

    #[test]
    fn a_short_spelling_owned_by_another_module_is_not_an_alias() {
        let mut registry = NamespaceRegistry::new();
        // The first module keeps `fs`.
        assign(&mut registry, "/a/fs.mr", "fs", "fs", "kioto.fs");
        // A second package has an `fs` module of its own and loses the name.
        let other = assign(&mut registry, "/b/fs.mr", "fs", "fs", "other.fs");
        assert_eq!(other.prefix, "other.fs");

        let aliases = registry.alias_map();
        // `fs` means the module that kept it, so it is not an alias for the
        // loser; the loser's full spelling still reaches it.
        assert_eq!(aliases.get("fs"), Some(&"fs".to_string()));
        assert_eq!(aliases.get("other.fs"), Some(&"other.fs".to_string()));
        assert_eq!(aliases.get("kioto.fs"), Some(&"fs".to_string()));
    }
}
