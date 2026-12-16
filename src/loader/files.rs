//! File I/O, parsing, and incremental cache integration.
//!
//! Handles reading source files from disk, parsing them into ASTs,
//! and managing the incremental cache for fast recompilation.

use super::{ImportResolver, ResolvedFile};
use crate::error::{MireError, Result};
use crate::incremental::{
    CachedParsedFile, collect_statement_bindings, collect_statement_dependencies, source_hash,
    source_hash2, statement_export_name,
};
use crate::parser::ast::Statement;
use crate::parser::{Program, parse};
use std::collections::HashSet;
use std::fs;
use std::path::Path;

/// Read a source file from disk into a `String`.
pub(super) fn read_source_file(path: &Path) -> Result<String> {
    fs::read_to_string(path).map_err(|err| {
        MireError::new(crate::error::ErrorKind::Runtime {
            span: crate::error::Span::unknown(),
            message: format!("Could not read '{}': {}", path.display(), err),
        })
    })
}

/// Load or parse a file, using the incremental cache when possible.
/// If `expanded_source` is provided, it is used for parsing and hashing instead
/// of reading from disk. This is used for the entry file when derive expansion
/// is enabled (text-level splice before parse, so spans are real).
pub(super) fn load_or_parse_file(
    resolver: &mut ImportResolver,
    path: &Path,
    expanded_source: Option<String>,
) -> Result<ResolvedFile> {
    let (source, for_hash) = if let Some(expanded) = expanded_source {
        // Read original for potential error context, but use expanded for everything
        let _original = read_source_file(path)?;
        (expanded.clone(), expanded)
    } else {
        let src = read_source_file(path)?;
        (src.clone(), src)
    };

    // Store the source that was actually parsed (expanded for entry, original for deps)
    // so error spans match the source text.
    resolver.sources.insert(path.to_path_buf(), source.clone());

    let hash = source_hash(&for_hash);
    let hash2 = source_hash2(&for_hash);
    if let Some(cached) = resolver.cache.cached_file(path, hash, hash2) {
        return Ok(ResolvedFile {
            hash,
            program: cached.program,
            exports: cached.exports,
        });
    }

    let program = parse(&for_hash).map_err(|err| {
        err.with_source(for_hash.clone())
            .with_filename(path.display().to_string())
    })?;
    let exports: Vec<String> = program
        .statements
        .iter()
        .filter_map(statement_export_name)
        .map(ToString::to_string)
        .collect();
    resolver.cache.store_file(
        path,
        CachedParsedFile {
            hash,
            hash2,
            exports: exports.clone(),
            local_imports: Vec::new(),
            program: program.clone(),
        },
    )?;
    Ok(ResolvedFile {
        hash,
        program,
        exports,
    })
}

/// Scan a program's statements to collect all identifier dependency candidates.
///
/// These are used by the reachable-import inference to decide which exports
/// from a loaded module are actually needed by the caller.
pub(super) fn collect_program_dependency_candidates(program: &Program) -> HashSet<String> {
    let mut candidates = HashSet::new();
    let mut local_bindings = HashSet::new();
    for statement in &program.statements {
        // The path of a load is a path, not a reference. Its segments are file
        // names, and a file name is free to look like a symbol: owl's
        // `load! /src/_externs` put the name `_externs` into the candidate
        // scope, where it matched the `_externs` namespace export of every
        // kioto module that loads one — and the selection then asked those
        // modules for an export they do not have. The symbols a load brings
        // in are named by the calls that use them, and those calls are
        // dependencies of their own.
        if matches!(
            statement,
            Statement::Load { .. } | Statement::LoadLocal { .. }
        ) {
            continue;
        }
        let mut deps = Vec::new();
        collect_statement_dependencies(statement, &mut deps);
        for dep in deps {
            candidates.insert(dep.clone());
            if let Some((_, tail)) = dep.rsplit_once('.') {
                candidates.insert(tail.to_string());
            }
            if let Some((_, tail)) = dep.rsplit_once("::") {
                candidates.insert(tail.to_string());
            }
        }
        let mut bindings = Vec::new();
        collect_statement_bindings(statement, &mut bindings);
        for b in bindings {
            local_bindings.insert(b);
        }
    }
    // Remove local variable names that would otherwise falsely match
    // external module exports (e.g. parameter name "min" matching a
    // function export "min" from another module). Keep a name when it is
    // also the tail of a surviving dotted dependency (e.g. local `len`
    // shadows nothing when `vec.len` is a real call target) so reachable
    // import inference can still select the module export.
    let keep_as_tail: HashSet<String> = candidates
        .iter()
        .filter(|c| {
            c.contains('.')
                && c.rsplit_once('.')
                    .is_some_and(|(_, t)| local_bindings.contains(t))
        })
        .filter_map(|c| c.rsplit_once('.').map(|(_, t)| t.to_string()))
        .collect();
    candidates.retain(|c| {
        if !local_bindings.contains(c) {
            return true;
        }
        keep_as_tail.contains(c)
    });
    candidates
}
