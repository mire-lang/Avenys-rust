use super::build_support::{
    apply_cfg_filter, collect_c_sources, collect_used_symbols, dedup_llvm_declarations,
    generate_enum_constructors, generate_runtime_declarations, generate_struct_constructors,
    inject_macros, inject_test_harness, minimal_runtime_c_files, neutralise_ignored_tests,
    precompile_c_object, progress_phase, reachable_symbols, runtime_base, set_c_defs,
};
use super::build_ui::BuildUi;
use super::*;
use crate::avens::config::PanicStrategy;
use crate::compiler::check_warnings_with_origins;
use crate::compiler::check_panicking_public_apis;
use crate::compiler::mir::{
    codegen::mir_to_llvm_with_filename, lower::lower_program_with_filename, optimize::optimize,
};
use crate::error::Span;
use crate::error::diagnostic::{Diagnostic, DiagnosticCode, Severity};
use crate::loader::load_program_with_cache;
use crate::parser::ast::Statement;
use std::collections::HashSet;
use std::hash::{Hash, Hasher};
use std::path::PathBuf;

/// Turn the loader's namespace collisions into diagnostics.
///
/// A collision is a warning: the program still compiles, and the module that
/// lost the short name is still reachable under its canonical path. A build
/// that denies warnings turns it into an error instead.
fn namespace_diagnostics(
    messages: &[String],
    deny_warnings: &HashSet<DiagnosticCode>,
) -> Vec<Diagnostic> {
    messages
        .iter()
        .map(|message| {
            let severity = if deny_warnings.contains(&DiagnosticCode::W0050) {
                Severity::Error
            } else {
                Severity::Warning
            };
            Diagnostic::new(
                severity,
                DiagnosticCode::W0050,
                "duplicate namespace",
                message.clone(),
                Span::unknown(),
            )
        })
        .collect()
}

/// Does the module reach libsodium?
///
/// The cryptographic categories of the platform layer — the digests, the
/// secret keys, the public keys — call libsodium through externs, and a
/// program that loads them has to be linked against it. The marker is the
/// name of the symbol, not the library: `sodium_` is the family libsodium
/// names its own functions after, and `crypto_` is the family it names the
/// digests and the signatures after.
///
/// The answer is a guess, and the linker has the last word: a link that
/// succeeds without the library has proved the guess wrong.
fn ir_reaches_libsodium(ir: &str) -> bool {
    ir.lines().any(|line| {
        let Some(at) = line.find('@') else {
            return false;
        };
        let rest = &line[at + 1..];
        let end = rest
            .find(|c: char| !(c.is_alphanumeric() || c == '_'))
            .unwrap_or(rest.len());
        let symbol = &rest[..end];
        symbol.starts_with("sodium_") || symbol.starts_with("crypto_")
    })
}

/// Resolve the `[c]` sources a project declares against the project root.
///
/// Returns the sources that exist and the ones that do not. The split lets
/// the caller decide what a missing source means: the build reports it as an
/// error, while the freestanding PAL check only looks at what is there.
fn resolve_user_c_sources(source_path: &Path, sources: &[String]) -> (Vec<PathBuf>, Vec<PathBuf>) {
    let root = crate::avens::manifest::find_project_root(source_path)
        .unwrap_or_else(|| std::path::PathBuf::from("."));
    let mut found = Vec::new();
    let mut missing = Vec::new();
    for proj_src in sources {
        let candidate = if std::path::Path::new(proj_src).is_absolute() {
            std::path::PathBuf::from(proj_src)
        } else {
            root.join(proj_src)
        };
        if candidate.exists() {
            found.push(candidate);
        } else {
            missing.push(candidate);
        }
    }
    (found, missing)
}

/// Does this C source define `symbol`?
///
/// The freestanding tier links neither the runtime nor the PAL, so a program
/// that calls a PAL function has to bring its own implementation. The test
/// looks for a definition: the symbol at an identifier boundary, followed by
/// `(`, and not introduced by `extern` on the same line.
fn c_source_defines_symbol(source: &str, symbol: &str) -> bool {
    let mut search_from = 0usize;
    while let Some(offset) = source[search_from..].find(symbol) {
        let at = search_from + offset;
        search_from = at + symbol.len();
        let before = source[..at].chars().next_back();
        if before.is_some_and(|c| c.is_alphanumeric() || c == '_') {
            // Part of a longer identifier (`pal_cpu_count_extra`).
            continue;
        }
        if !source[at + symbol.len()..].starts_with('(') {
            // Not a function: a field or a variable of the same name.
            continue;
        }
        let line_start = source[..at].rfind('\n').map(|index| index + 1).unwrap_or(0);
        if source[line_start..at].contains("extern") {
            // A declaration; the definition is somewhere else.
            continue;
        }
        return true;
    }
    false
}

/// The functions a program defines, as the IR names them.
///
/// The standard macros the project declares are injected into the program and
/// reach the runtime, so they are not roots: a program that never calls them
/// does not depend on the runtime. Everything the program defines is a root,
/// because a program without a `main` (`@[no_main]`) is entered from the
/// outside and the compiler cannot tell which of its functions runs first.
fn program_entry_points(program: &crate::parser::ast::Program) -> Vec<String> {
    program
        .statements
        .iter()
        .filter_map(|statement| match statement {
            Statement::Function {
                name, attributes, ..
            } if !attributes
                .iter()
                .any(|attribute| attribute.name == "macro!") =>
            {
                Some(format!(
                    "fn_{}",
                    crate::compiler::mir::codegen::sanitize_fn_name(name)
                ))
            }
            _ => None,
        })
        .collect()
}

/// Enforce the freestanding contract: `runtime = "none"` links neither the
/// runtime nor the C library, so the program has to bring both.
///
/// The check runs against the final IR, so it sees every dependency the
/// compiler itself introduces: a print statement lowers to `printf`, a struct
/// constructor allocates, and a call into the platform layer of the standard
/// library names a C library function.
///
/// Without it the program reached the linker and failed with
/// `undefined symbol '...'`, which says nothing about the tier that
/// caused it.
fn check_freestanding_contract(
    source_path: &Path,
    options: &BuildOptions,
    program: &crate::parser::ast::Program,
    ir: &str,
) -> Result<()> {
    if !matches!(options.c_defs.runtime, RuntimeTier::None) {
        return Ok(());
    }
    // The contract is about what the link resolves, so it only concerns a
    // build that produces a binary. `mire debug --ir` still shows the module
    // a freestanding program generates.
    if !options.emit_binary {
        return Ok(());
    }
    let used = reachable_symbols(ir, &program_entry_points(program));
    if !used.runtime.is_empty() {
        let mut symbols: Vec<&str> = used.runtime.iter().map(|symbol| symbol.as_str()).collect();
        symbols.sort();
        return Err(MireError::new(ErrorKind::Runtime {
            span: crate::error::Span::unknown(),
            message: format!(
                "runtime = \"none\" (freestanding) but program uses runtime symbols: {}. \
                 The freestanding tier links no runtime and no C library: provide these symbols in a [c] source, \
                 or set [build].runtime = \"minimal\" to link the built-in runtime.",
                symbols.join(", ")
            ),
        }));
    }
    if !used.foreign.is_empty() {
        let (user_sources, _) = resolve_user_c_sources(source_path, &options.c_defs.sources);
        let provided: HashSet<&str> = user_sources
            .iter()
            .filter_map(|path| fs::read_to_string(path).ok())
            .flat_map(|text| {
                used.foreign
                    .iter()
                    .filter(move |symbol| c_source_defines_symbol(&text, symbol))
                    .map(|symbol| symbol.as_str())
                    .collect::<Vec<_>>()
            })
            .collect();
        let mut missing: Vec<&str> = used
            .foreign
            .iter()
            .map(|symbol| symbol.as_str())
            .filter(|symbol| !provided.contains(symbol))
            .collect();
        missing.sort();
        if !missing.is_empty() {
            return Err(MireError::new(ErrorKind::Runtime {
                span: crate::error::Span::unknown(),
                message: format!(
                    "runtime = \"none\" (freestanding) but program calls symbols that no [c] source provides: {}. \
                     The freestanding tier links neither the runtime nor the C library: implement these symbols in a [c] source, \
                     or set [build].runtime = \"minimal\" to link the built-in runtime.",
                    missing.join(", ")
                ),
            }));
        }
    }
    Ok(())
}

pub fn compile_file_with_avenys(source_path: &Path, options: &BuildOptions) -> Result<BuildResult> {
    let source = fs::read_to_string(source_path).map_err(|err| {
        crate::error::MireError::runtime(format!(
            "Could not read '{}': {}",
            source_path.display(),
            err
        ))
    })?;
    let source_filename = source_path.display().to_string();
    let normalized = normalize_test_build_options(options);
    let options = normalized.as_ref().unwrap_or(options);
    match compile_file_inner(source_path, options, &source, &source_filename) {
        Ok(result) => Ok(result),
        Err(err) => Err(err.ensure_context(&source_filename, &source)),
    }
}

/// Enforce what a test build needs, independently of what the project builds.
///
/// A test always needs an executable, and always needs the runtime to run on.
/// What a project publishes is irrelevant to both: a library configured as
/// `shared` would otherwise build a shared object with no test entry point, and
/// the runner would report every test file as ok having run no assertion. This
/// runs once, at the entry point, before any consumer of `artifact` or `runtime`
/// branches on them, so the test path cannot be steered by a manifest.
///
/// Returns `None` when the options already satisfy both, so the common case
/// borrows rather than clones.
fn normalize_test_build_options(options: &BuildOptions) -> Option<BuildOptions> {
    if !options.test_mode {
        return None;
    }
    let needs_artifact = !matches!(options.c_defs.artifact, LibType::Bin);
    let needs_runtime = matches!(options.c_defs.runtime, RuntimeTier::None);
    if !needs_artifact && !needs_runtime {
        return None;
    }
    Some(BuildOptions {
        c_defs: CDefs {
            artifact: LibType::Bin,
            runtime: match options.c_defs.runtime {
                RuntimeTier::None => RuntimeTier::Minimal,
                tier => tier,
            },
            ..options.c_defs.clone()
        },
        ..options.clone()
    })
}

fn compile_file_inner(
    source_path: &Path,
    options: &BuildOptions,
    source: &str,
    source_filename: &str,
) -> Result<BuildResult> {
    let build_start = std::time::Instant::now();
    let ui = BuildUi::for_build(options);
    ui.start(source_path, options);
    let output_dir = default_output_dir(source_path, options.mode);
    fs::create_dir_all(&output_dir).map_err(|err| {
        MireError::new(ErrorKind::Runtime {
            span: crate::error::Span::unknown(),
            message: format!(
                "Could not create build directory '{}': {}",
                output_dir.display(),
                err
            ),
        })
    })?;

    let stem = source_path
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("main");
    // For libraries, use project name with proper prefix/suffix
    let binary_path = if matches!(options.c_defs.artifact, LibType::Static | LibType::Shared) {
        // Try to get project name from manifest
        let project_name = find_project_root(source_path)
            .and_then(|root| load_project_manifest(&root).ok().flatten())
            .map(|m| m.project.name)
            .unwrap_or_else(|| stem.to_string());
        let (prefix, suffix) = match options.c_defs.artifact {
            LibType::Static => ("lib", ".a"),
            LibType::Shared => ("lib", ".so"),
            _ => ("", ""),
        };
        options
            .output
            .clone()
            .unwrap_or_else(|| output_dir.join(format!("{prefix}{project_name}{suffix}")))
    } else {
        options
            .output
            .clone()
            .unwrap_or_else(|| output_dir.join(stem))
    };
    let ir_path = options
        .persist_ir
        .then(|| output_dir.join(format!("{stem}.ll")));
    let optimized_ir_path = options
        .persist_ir
        .then(|| output_dir.join(format!("{stem}.opt.ll")));
    let runtime_base = runtime_base();
    set_c_defs(options.c_defs.clone());
    let (mut c_source_files, c_sources_hash) = if options.emit_binary {
        let mut files: Vec<String> = Vec::new();
        // Tier-aware C file collection:
        //   minimal: collect the runtime sources; after IR generation the set
        //             is filtered to the files the program actually needs.
        //   none:    compile no runtime C sources (freestanding; user
        //             provides their own).
        //
        // The removed `full` tier compiled every runtime source here,
        // except the `_minimal` variants. Measurement on the C2 allocation
        // kernel and the panic diagnostic smoke showed the same output and
        // diagnostics at ~74% of the binary size, so the unconditional
        // inclusion bought size rather than speed.
        let runtime_tier = options.c_defs.runtime;
        if !matches!(runtime_tier, RuntimeTier::None) {
            // Collect the runtime sources; the set is narrowed after IR
            // generation, when the symbols are known.
            let dir = runtime_base.join("runtime");
            for path in collect_c_sources(&dir).map_err(|err| {
                MireError::new(ErrorKind::Runtime {
                    span: crate::error::Span::unknown(),
                    message: format!("Could not read C sources from runtime: {err}"),
                })
            })? {
                let fname = path.file_name().unwrap().to_string_lossy();
                // A `_minimal.c` variant supersedes its full counterpart when
                // both are present; otherwise include the file unless its
                // non-minimal sibling is already selected.
                if fname.ends_with("_minimal.c")
                    || !files
                        .iter()
                        .any(|file| file.ends_with(&fname.replace("_minimal", "")))
                {
                    files.push(path.to_string_lossy().into_owned());
                }
            }

            // Also collect C sources from the compiler's runtime directory
            // (standard library). This belongs inside the same guard: it used to
            // sit outside it, so a `none` build still compiled twenty runtime
            // sources that allocate, and the freestanding tier could not link
            // because no runtime was present to satisfy them.
            let manifest_dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
            let compiler_runtime = manifest_dir.join("src/runtime");
            if compiler_runtime.exists() {
                for path in collect_c_sources(&compiler_runtime).map_err(|err| {
                    MireError::new(ErrorKind::Runtime {
                        span: crate::error::Span::unknown(),
                        message: format!("Could not read C sources from compiler runtime: {err}"),
                    })
                })? {
                    let fname = path.file_name().unwrap().to_string_lossy();
                    // A `_minimal.c` variant supersedes its full counterpart
                    // when both are present; otherwise include the file unless
                    // its non-minimal sibling is already selected. The previous
                    // `full` tier took the opposite branch and compiled every
                    // runtime source except the `_minimal` variants, which
                    // measurement showed was no faster and produced a larger
                    // binary.
                    if fname.ends_with("_minimal.c")
                        || !files
                            .iter()
                            .any(|file| file.ends_with(&fname.replace("_minimal", "")))
                    {
                        files.push(path.to_string_lossy().into_owned());
                    }
                }
            }
        }
        let (user_sources, missing_sources) =
            resolve_user_c_sources(source_path, &options.c_defs.sources);
        if let Some(missing) = missing_sources.first() {
            return Err(MireError::new(ErrorKind::Runtime {
                span: crate::error::Span::unknown(),
                message: format!(
                    "C source '{}' declared in [c] was not found",
                    missing.display()
                ),
            }));
        }
        files.extend(
            user_sources
                .into_iter()
                .map(|path| path.to_string_lossy().into_owned()),
        );
        files.sort();
        files.dedup();
        let hash = {
            let mut hasher = crate::incremental::FxHasher::new();
            for src in &files {
                if let Ok(meta) = fs::metadata(src) {
                    meta.len().hash(&mut hasher);
                    if let Ok(mtime) = meta.modified() {
                        mtime.hash(&mut hasher);
                    }
                }
            }
            hasher.finish()
        };
        (files, hash)
    } else {
        (Vec::new(), 0)
    };
    let cache_settings = CacheSettings::resolve_for(source_path, options.cache)?;
    let mut cache = IncrementalCache::load_with_settings(source_path, cache_settings)?;
    let mut loaded = load_program_with_cache(source_path, &mut cache, options.import_mode)?;
    ui.tree(&loaded, source_path);
    // An ignored test must not be compiled either, or a test quarantined for a
    // compile error still fails the build through its own body. This has to
    // happen here, before analysis, because the harness that skips the call is
    // injected into the codegen copy further down. Gated on test mode so a
    // normal build of the same file keeps the function intact.
    if options.test_mode {
        neutralise_ignored_tests(&mut loaded.program);
    }
    let phase_load = build_start.elapsed().as_millis() as u64;
    progress_phase("load", source_filename, phase_load, phase_load);
    ui.phase("load", phase_load, phase_load);
    let source_file_hash = source_hash(source);
    let policy = cache.policy();
    let dep_fingerprint = dependency_fingerprint(&loaded.files, policy);
    if options.debug_dump
        && let Some(report) =
            cache.analysis_invalidation_report(source_path, source_file_hash, &loaded.program)
    {
        eprintln!(
            "[AVENYS][incremental] changed_units={} invalidated_units={} added_units={} removed_units={}",
            report.changed_units.len(),
            report.invalidated_units.len(),
            report.added_units.len(),
            report.removed_units.len(),
        );
    }
    let fingerprint = build_fingerprint(
        source_path,
        &loaded.files,
        options.mode,
        options.import_mode,
        options.opt_level,
        options.emit_binary,
        &format!(
            "{:x}|artifact={:?}|runtime={:?}|target={:?}|cpu={:?}|nostartfiles={}|nostdlib={}|cflags={:?}|libs={:?}",
            c_sources_hash,
            options.c_defs.artifact,
            options.c_defs.runtime,
            options.c_defs.target,
            options.c_defs.cpu,
            options.c_defs.nostartfiles,
            options.c_defs.nostdlib,
            options.c_defs.cflags,
            options.c_defs.libs,
        ),
        policy,
    );

    if let Some(entry) = cache.build_entry(
        source_path,
        options.mode,
        options.import_mode,
        options.emit_binary,
        options.persist_ir,
        options.test_mode,
    ) && entry.fingerprint == fingerprint
        && (!options.emit_binary || entry.binary_path.exists())
        && entry.binary_path == binary_path
        && entry.ir_path == ir_path
        && entry.optimized_ir_path == optimized_ir_path
        && entry.ir_path.as_ref().is_none_or(|path| path.exists())
        && entry
            .optimized_ir_path
            .as_ref()
            .is_none_or(|path| path.exists())
    {
        cache.record_build_hit();
        if options.debug_dump {
            let metrics = cache.metrics();
            eprintln!(
                "[AVENYS][incremental] cache_metrics file_hit={} file_miss={} analysis_hit={} analysis_miss={} build_hit={} build_miss={} evictions={}",
                metrics.file_hits,
                metrics.file_misses,
                metrics.analysis_hits,
                metrics.analysis_misses,
                metrics.build_hits,
                metrics.build_misses,
                metrics.evictions,
            );
        }
        ui.cache_hit(build_start.elapsed().as_millis() as u64);
        return Ok(BuildResult {
            binary_path,
            ir_path,
            optimized_ir_path,
            used_optimizations: !matches!(options.opt_level, OptLevel::O0),
            warnings: Vec::new(),
            warnings_raw: Vec::new(),
        });
    }
    cache.record_build_miss();

    let mut phase_analyse_time = phase_load;
    let mut phase_mir_time = phase_load;
    let program = if let Some(cached) =
        cache.cached_analysis(source_path, source_file_hash, dep_fingerprint)
    {
        match cached {
            CachedAnalysis::Success(mut program) => {
                apply_cfg_filter(&mut program);
                // Macro injection is part of the effective program, not just
                // a first-build preprocessing step. Reapply it after loading
                // cached analysis so newly added or changed library macros
                // cannot disappear from incremental builds.
                inject_macros(&mut program, source_path);
                program
            }
            CachedAnalysis::Error(error) => return Err(error),
        }
    } else {
        let mut program = loaded.program;
        apply_cfg_filter(&mut program);
        inject_macros(&mut program, source_path);
        let analysis_result = if let Some(cached) =
            cache.latest_successful_analysis(source_path, source_file_hash)
        {
            let (selection, _) = prepare_program_with_partial_analysis_reuse(&mut program, cached);
            if selection
                .statement_mask
                .iter()
                .all(|should_check| !should_check)
            {
                Ok(())
            } else {
                analyze_program_with_origins_partial(
                    &mut program,
                    source,
                    &loaded.statement_origins,
                    &loaded.sources,
                    &selection,
                )
                .map(|_| ())
            }
        } else {
            analyze_program_with_origins(
                &mut program,
                source,
                &loaded.statement_origins,
                &loaded.sources,
            )
            .map(|_| ())
        };

        if let Err(err) = analysis_result {
            let err = if err.source().is_none() {
                err.with_source(source.to_string())
            } else {
                err
            };
            let err = if err.filename().is_none() {
                err.with_filename(source_filename.to_string())
            } else {
                err
            };
            cache.store_analysis_error(
                source_path,
                source_file_hash,
                dep_fingerprint,
                &program,
                &err,
            )?;
            cache.save()?;
            return Err(err);
        }
        cache.store_analysis(source_path, source_file_hash, dep_fingerprint, &program)?;
        phase_analyse_time = build_start.elapsed().as_millis() as u64;
        progress_phase(
            "analyse",
            source_filename,
            phase_analyse_time - phase_load,
            phase_analyse_time,
        );
        ui.phase(
            "analyse",
            phase_analyse_time - phase_load,
            phase_analyse_time,
        );
        program
    };

    // The test harness replaces the user's `main` with a runner. It is applied
    // only to the codegen copy AFTER analysis so the persisted analysis cache
    // entry always holds the clean program: a test-mode build stores clean
    // analysis, and a later `mire run`/`owl run` (same analysis key) must load
    // the user's real `main`, never a baked-in test runner.
    let mut program = program;
    if options.test_mode {
        inject_test_harness(&mut program);
    }

    let warnings = check_warnings_with_origins(
        &program,
        source,
        Some(source_filename),
        options.warning_filter.clone(),
        options.deny_warnings.clone(),
        &loaded.statement_origins,
        source_path,
    );
    // The loader resolves a short namespace to the first module that declared
    // it. The modules that lose the race are still reachable by their
    // canonical path; say so instead of letting the program silently mean one
    // of them. The diagnostic is always collected, so a build that denies
    // W0050 turns the collision into an error.
    let mut warnings = warnings;
    warnings.extend(namespace_diagnostics(
        &loaded.namespace_warnings,
        &options.deny_warnings,
    ));
    // The public API of the program and of the packages it loads: a `pub fn`
    // that can panic is a promise the caller has to recover, and the caller
    // cannot know unless the compiler says so.
    warnings.extend(check_panicking_public_apis(
        &program,
        source,
        source_filename,
        options.warning_filter.clone(),
        &options.deny_warnings,
        &loaded.statement_origins,
        source_path,
        &loaded.sources,
    ));
    let mut warning_strs = Vec::new();
    let warnings_raw: Vec<Diagnostic> = warnings.clone();
    for diagnostic in &warnings {
        warning_strs.push(format_diagnostic(diagnostic, true));
    }
    if let Some(err_diag) = warnings
        .iter()
        .find(|d| matches!(d.severity, Severity::Error))
    {
        return Err(MireError::from_diagnostic(err_diag));
    }

    let (mut ir, extern_libs) = {
        // A build that aborts on a panic has no catcher: the process stops
        // where the panic happened, and a `catch` could never answer. The
        // build says so instead of compiling a `catch` that cannot work.
        if matches!(options.c_defs.panic, PanicStrategy::Abort)
            && let Some((line, col)) = crate::compiler::catch_scan::find_first_catch(&program)
        {
            return Err(MireError::new(ErrorKind::Runtime {
                span: crate::error::Span::new(line, col),
                message:
                    "`catch` needs a build that unwinds on a panic: this build aborts. \
                     Use `panic = \"unwind\"` in the build configuration, or `--panic unwind` \
                     on the command line."
                        .to_string(),
            }));
        }

        // Every generic function gets a copy per concrete instantiation, so
        // the body of the copy has the types the call site was checked
        // against. The type checker resolved the type arguments of the calls,
        // which is what the copies are built from.
        crate::compiler::mir::monomorphize::monomorphize_generic_functions(
            &mut program.statements,
        );

        let mut mir = lower_program_with_filename(
            &program,
            source_filename,
            options.c_defs.runtime,
            options.c_defs.panic,
        );

        // Pre-codegen validation: surface calls to symbols the backend cannot
        // resolve (stale bare builtins, removed PAL functions, or unloaded
        // externs) at their source location instead of letting LLVM-opt fail
        // later with an opaque `use of undefined value '@x'` and
        // `<no source location available>`.
        if let Some((bad_name, (line, col))) =
            crate::compiler::mir::codegen::find_first_undefined_call(&mir)
        {
            return Err(MireError::new(ErrorKind::Runtime {
                span: crate::error::Span::new(line, col),
                message: format!(
                    "undefined function '{}': cannot resolve a codegen target for this \
                     call (the symbol is not loaded, was removed, or uses a bare name the \
                     compiler no longer emits). Use the namespaced form, e.g. `fs::exists`.",
                    bad_name
                ),
            }));
        }

        // Compute combined hash of all MIR function bodies for caching
        let mir_hash: u64 = {
            let mut hasher = crate::incremental::FxHasher::new();
            for func in &mir.functions {
                hasher.write_u64(func.body_hash);
            }
            Hasher::finish(&hasher)
        };

        // Check MIR program cache
        let cached_program_ir =
            cache.get_cached_mir_fn(source_path, "_program", mir_hash, options.opt_level);

        if let Some(cached_ir) = cached_program_ir {
            if options.debug_dump {
                eprintln!(
                    "[MIR] program cache hit ({} functions)",
                    mir.functions.len()
                );
            }
            (cached_ir, mir.extern_libs.clone())
        } else {
            let opt_count = optimize(&mut mir);
            if options.debug_dump && opt_count > 0 {
                eprintln!("[MIR] applied {} optimizations", opt_count);
            }
            if options.debug_dump && mir.functions.iter().any(|f| f.name.contains("complex")) {
                for f in &mir.functions {
                    eprintln!("[MIR] function: {} ({} blocks)", f.name, f.blocks.len());
                    for b in &f.blocks {
                        eprintln!("  block {} ({}):", b.id, b.label);
                        for inst in &b.insts {
                            eprintln!("    {:?} -> {:?}", inst.result, inst.op);
                        }
                        eprintln!("    term: {:?}", b.terminator);
                    }
                }
            }
            // `MIRE_DUMP_MIR=<name substring>` prints the optimized MIR of the
            // matching functions (all of them for an empty value). It is the
            // debugging counterpart of `MIRE_DUMP_IR` and, like it, inert
            // unless the variable is set.
            if let Ok(filter) = std::env::var("MIRE_DUMP_MIR") {
                for f in &mir.functions {
                    if !filter.is_empty() && !f.name.contains(filter.as_str()) {
                        continue;
                    }
                    eprintln!("[MIR] function: {} ({} blocks)", f.name, f.blocks.len());
                    for b in &f.blocks {
                        eprintln!("  block {} ({}):", b.id, b.label);
                        for inst in &b.insts {
                            eprintln!("    {:?} -> {:?}", inst.result, inst.op);
                        }
                        eprintln!("    term: {:?}", b.terminator);
                    }
                }
            }
            let (ir, extern_libs) =
                mir_to_llvm_with_filename(&mir, source_filename, options.c_defs.runtime);
            phase_mir_time = build_start.elapsed().as_millis() as u64;
            progress_phase(
                "mir",
                source_filename,
                phase_mir_time - phase_analyse_time,
                phase_mir_time,
            );
            ui.phase("mir", phase_mir_time - phase_analyse_time, phase_mir_time);
            if let Err(e) =
                cache.store_cached_mir_fn(source_path, "_program", mir_hash, options.opt_level, &ir)
                && options.debug_dump
            {
                eprintln!("[MIR] cache store error: {}", e);
            }
            (ir, extern_libs)
        }
    };
    // `MIRE_DUMP_IR=<path>` writes the generated LLVM module for inspection.
    // It is a debugging aid for codegen work (this is the only place the IR is
    // materialised before `opt`), and is inert unless the variable is set.
    if let Ok(path) = std::env::var("MIRE_DUMP_IR") {
        if let Err(e) = std::fs::write(&path, &ir) {
            eprintln!("[MIR] could not write {}: {}", path, e);
        }
    }
    // Scan IR for used symbols (used for both tier enforcement and selective .c compilation).
    let mut used = collect_used_symbols(&ir);
    // The generated native entry point captures the working directory before
    // calling user code: the sandbox root is the directory the program was
    // started in, and the platform layer reads it from the runtime. Keep the
    // runtime source in the selective minimal-runtime set even though the
    // call is injected below this scan.
    // Not for a freestanding build: there the entry point is emitted without
    // the handshake, so claiming the symbol made every `none` build report a
    // runtime dependency it does not have.
    if !matches!(options.c_defs.runtime, RuntimeTier::None) {
        used.runtime.insert("rt_capture_startup_cwd".to_string());
    }
    // The tier contract itself is enforced further down, against the final IR:
    // the struct and enum constructors and the entry-point wrapper are
    // injected after this scan, and they bring runtime dependencies of their
    // own (a struct constructor allocates, for instance).
    // R3.2 — Selective .c compilation for minimal tier:
    // After IR generation, we know which runtime symbols are actually used.
    // Filter runtime c_source_files to only needed files.
    // The c_sources_hash was computed from ALL runtime files (conservative fingerprint).
    if matches!(options.c_defs.runtime, RuntimeTier::Minimal) && !c_source_files.is_empty() {
        let needed = minimal_runtime_c_files(&used.runtime);
        let before = c_source_files.len();
        // Filter: keep only runtime files that are needed
        c_source_files.retain(|path| {
            let source_path = std::path::Path::new(path);
            let runtime_roots = [
                runtime_base.join("runtime"),
                PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("src/runtime"),
            ];
            runtime_roots.iter().any(|root| {
                source_path
                    .strip_prefix(root)
                    .ok()
                    .map(|relative| relative.to_string_lossy().replace('\\', "/"))
                    .is_some_and(|relative| needed.contains(&relative))
            })
        });
        // Always keep user-declared [c] sources
        let (user_sources, _) = resolve_user_c_sources(source_path, &options.c_defs.sources);
        for path in user_sources {
            let path_str = path.to_string_lossy().into_owned();
            if !c_source_files.contains(&path_str) {
                c_source_files.push(path_str);
            }
        }
        c_source_files.sort();
        c_source_files.dedup();
        if options.debug_dump {
            eprintln!(
                "[R3.2] minimal tier: {} → {} .c files ({} used rt symbols, {} used foreign symbols)",
                before,
                c_source_files.len(),
                used.runtime.len(),
                used.foreign.len(),
            );
        }
    }
    // Append runtime declarations and struct constructor functions (MIR codegen path)
    {
        let runtime_decls = generate_runtime_declarations(&ir);
        if !runtime_decls.is_empty() {
            if let Some(pos) = ir.find('\n') {
                ir.insert_str(pos + 1, &runtime_decls);
            } else {
                ir.push('\n');
                ir.push_str(&runtime_decls);
            }
        }
        let needs_ctors = program.statements.iter().any(|stmt| {
            if let Statement::Type { name, .. } = stmt {
                !ir.contains(&format!("define ptr @{}(", name))
            } else {
                false
            }
        });
        if needs_ctors {
            let struct_ctors = generate_struct_constructors(&program);
            if !struct_ctors.is_empty() {
                ir.push('\n');
                ir.push_str(&struct_ctors);
            }
        }
        let needs_enum_ctors = program.statements.iter().any(|stmt| {
            if let Statement::Enum { name, variants, .. } = stmt {
                variants
                    .iter()
                    .any(|v| !ir.contains(&format!("define ptr @{}.{}(", name, v.name)))
            } else {
                false
            }
        });
        if needs_enum_ctors {
            let enum_ctors = generate_enum_constructors(&program);
            if !enum_ctors.is_empty() {
                ir.push('\n');
                ir.push_str(&enum_ctors);
            }
        }
        // Add @main entry point wrapper if the program defines @fn_main
        // Respect @[no_main] attribute to skip wrapper generation (freestanding mode)
        let has_no_main = program.file_attributes.iter().any(|a| a.name == "no_main")
            || program.statements.iter().any(|s| {
                if let Statement::Function { attributes, .. } = s {
                    attributes.iter().any(|a| a.name == "no_main")
                } else {
                    false
                }
            });
        if !has_no_main
            && ir.contains("define")
            && ir.contains("@fn_main")
            && !ir.contains("define i32 @main(")
        {
            // `fn_main` is `void` for a unit `main` and `i64` for one that
            // returns a status. Reading a return value out of a `void` function
            // is undefined behaviour: the wrapper used to do it unconditionally
            // and the process then exited with whatever happened to be left in
            // the return register, so a program whose last call was e.g.
            // `proc::run_output` exited non-zero despite succeeding.
            let main_returns_void = ir
                .lines()
                .find(|line| line.contains("define") && line.contains("@fn_main("))
                .map(|line| line.split_whitespace().nth(1) == Some("void"))
                .unwrap_or(false);
            // The startup handshake and the argc/argv globals belong to the
            // runtime. Emitting them for every tier made `none` unusable: each
            // program referenced rt_capture_startup_cwd, and a tier that links no
            // runtime sources could never resolve it. A freestanding build gets a
            // bare entry point that calls user code and nothing else.
            let freestanding = matches!(options.c_defs.runtime, RuntimeTier::None);
            let unwinding = matches!(options.c_defs.panic, PanicStrategy::Unwind);
            if !freestanding {
                ir.push_str("\ndeclare void @rt_capture_startup_cwd()\n");
                ir.push_str("\ndeclare void @rt_capture_startup_args(i32, ptr)\n");
                if unwinding {
                    ir.push_str("\ndeclare void @rt_set_panic_strategy(i64)\n");
                }
            }
            ir.push_str("\n\ndefine i32 @main(i32 %argc, ptr %argv) {\n");
            if !freestanding {
                // Tell the runtime what a panic has to do before any user code
                // runs: a build that unwinds releases what the frames own on
                // the way out, and a catcher may take the panic back.
                if unwinding {
                    ir.push_str("  call void @rt_set_panic_strategy(i64 1)\n");
                }
                // Capture the working directory before user code can perform any
                // host filesystem operation: the sandbox root is the directory
                // the program was started in.
                ir.push_str("  call void @rt_capture_startup_cwd()\n");
                // Capture the command line the same way, so `env::args()` and
                // the platform layer report the arguments the program was
                // started with — not an empty list because /proc was not
                // mounted, and not the arguments of the process that loaded a
                // shared library.
                ir.push_str("  call void @rt_capture_startup_args(i32 %argc, ptr %argv)\n");
                ir.push_str("  store i32 %argc, ptr @.argc\n");
                ir.push_str("  store ptr %argv, ptr @.argv\n");
            }
            if main_returns_void {
                ir.push_str("  call void @fn_main(ptr null)\n");
                ir.push_str("  ret i32 0\n");
            } else {
                ir.push_str("  %call_main = call i64 @fn_main(ptr null)\n");
                ir.push_str("  %exit_code = trunc i64 %call_main to i32\n");
                ir.push_str("  ret i32 %exit_code\n");
            }
            ir.push_str("}\n");
        }
        ir = dedup_llvm_declarations(&ir);
    }
    // The freestanding contract is checked against the finished module: the
    // struct and enum constructors and the entry-point wrapper are injected
    // above, and they carry runtime dependencies the first scan did not see.
    check_freestanding_contract(source_path, options, &program, &ir)?;
    if let Some(path) = &ir_path {
        fs::write(path, &ir).map_err(|err| {
            MireError::new(ErrorKind::Runtime {
                span: crate::error::Span::unknown(),
                message: format!("Could not write '{}': {}", path.display(), err),
            })
        })?;
    }
    let final_ir = if matches!(options.opt_level, OptLevel::O0) {
        ir
    } else {
        optimize_ir(
            &ir,
            options.opt_level,
            source_filename,
            options.c_defs.target.as_deref(),
            options.c_defs.cpu.as_deref(),
        )?
    };
    let phase_llvm = build_start.elapsed().as_millis() as u64;
    progress_phase(
        "llvm",
        source_filename,
        phase_llvm - phase_mir_time,
        phase_llvm,
    );
    ui.phase("llvm", phase_llvm - phase_mir_time, phase_llvm);

    if let Some(path) = &optimized_ir_path {
        fs::write(path, &final_ir).map_err(|err| {
            MireError::new(ErrorKind::Runtime {
                span: crate::error::Span::unknown(),
                message: format!("Could not write '{}': {}", path.display(), err),
            })
        })?;
    }

    if options.emit_binary {
        let cache_dir = std::env::var_os("MIRE_CACHE_DIR")
            .map(PathBuf::from)
            .map(|path| path.join("cobjects"))
            .unwrap_or_else(|| runtime_base.join(".cobject_cache"));
        let cache_dir = if fs::create_dir_all(&cache_dir).is_ok() {
            cache_dir
        } else {
            let fallback = std::env::current_dir()
                .unwrap_or_else(|_| PathBuf::from("."))
                .join(".cobject_cache");
            let _ = fs::create_dir_all(&fallback);
            fallback
        };
        let c_objects: Vec<String> = if c_source_files.len() <= 1 {
            c_source_files
                .iter()
                .map(|src| precompile_c_object(src, &cache_dir, &runtime_base, options.opt_level))
                .collect::<Result<_>>()?
        } else {
            let results = std::sync::Mutex::new(vec![String::new(); c_source_files.len()]);
            std::thread::scope(|s| {
                for (i, src) in c_source_files.iter().enumerate() {
                    let results = &results;
                    let cache_dir = &cache_dir;
                    let runtime_base = &runtime_base;
                    let opt_level = options.opt_level;
                    s.spawn(move || {
                        match precompile_c_object(src, cache_dir, runtime_base, opt_level) {
                            Ok(obj) => {
                                results.lock().unwrap()[i] = obj;
                            }
                            Err(e) => {
                                let mut results = results.lock().unwrap();
                                results[i] = format!("<{}: {}>", src, e);
                            }
                        }
                    });
                }
            });
            let results = results.into_inner().unwrap();
            if results.iter().any(|s| s.is_empty() || s.starts_with('<')) {
                let failures: Vec<&str> = results
                    .iter()
                    .filter(|s| s.is_empty() || s.starts_with('<'))
                    .map(|s| s.as_str())
                    .collect();
                return Err(MireError::runtime(format!(
                    "C object compilation failed for: {}",
                    failures.join(", ")
                )));
            }
            results
        };
        // The cryptographic categories of the platform layer reach libsodium
        // through externs, and a program that loads them has to be linked
        // against it. A program that does not should not pay for it: the
        // library is only added when the module asks for it.
        let needs_sodium = ir_reaches_libsodium(&final_ir);
        compile_binary_from_ir(
            &final_ir,
            &c_objects,
            &binary_path,
            &extern_libs,
            options.opt_level,
            source_filename,
            needs_sodium,
        )?;
        let phase_link = build_start.elapsed().as_millis() as u64;
        progress_phase("link", source_filename, phase_link - phase_llvm, phase_link);
        ui.phase("link", phase_link - phase_llvm, phase_link);
    }
    let phase_done = build_start.elapsed().as_millis() as u64;
    progress_phase("done", source_filename, 0, phase_done);
    ui.done(phase_done);

    cache.store_build(
        source_path,
        BuildCacheEntry {
            fingerprint,
            mode: options.mode,
            import_mode: options.import_mode,
            opt_level: options.opt_level,
            emit_binary: options.emit_binary,
            persist_ir: options.persist_ir,
            binary_path: binary_path.clone(),
            ir_path: ir_path.clone(),
            optimized_ir_path: optimized_ir_path.clone(),
        },
        options.test_mode,
    );
    if options.debug_dump {
        let metrics = cache.metrics();
        eprintln!(
            "[AVENYS][incremental] cache_metrics file_hit={} file_miss={} analysis_hit={} analysis_miss={} build_hit={} build_miss={} evictions={}",
            metrics.file_hits,
            metrics.file_misses,
            metrics.analysis_hits,
            metrics.analysis_misses,
            metrics.build_hits,
            metrics.build_misses,
            metrics.evictions,
        );
    }
    cache.save()?;

    Ok(BuildResult {
        binary_path,
        ir_path,
        optimized_ir_path,
        used_optimizations: !matches!(options.opt_level, OptLevel::O0),
        warnings: warning_strs,
        warnings_raw,
    })
}

pub fn default_output_dir(source_path: &Path, mode: BuildMode) -> PathBuf {
    // Owl's normalized config supplies an exact output directory. It must win
    // over project auto-discovery so managed builds are reproducible.
    if let Some(output_dir) = std::env::var_os("MIRE_OUTPUT_DIR") {
        return PathBuf::from(output_dir);
    }
    if let Some(project_root) =
        find_project_root(source_path.parent().unwrap_or_else(|| Path::new(".")))
    {
        return project_root.join("bin").join(match mode {
            BuildMode::Debug => "debug",
            BuildMode::Release => "release",
        });
    }

    source_path
        .parent()
        .unwrap_or_else(|| Path::new("."))
        .join("bin")
        .join(match mode {
            BuildMode::Debug => "debug",
            BuildMode::Release => "release",
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn opts(artifact: LibType, runtime: RuntimeTier, test_mode: bool) -> BuildOptions {
        BuildOptions {
            c_defs: CDefs {
                artifact,
                runtime,
                ..CDefs::default()
            },
            test_mode,
            ..BuildOptions::default()
        }
    }

    #[test]
    fn a_namespace_collision_is_a_warning_unless_warnings_are_denied() {
        let message = "namespace 'fs' is declared by both 'a.fs' and 'b.fs'".to_string();

        let warnings = namespace_diagnostics(std::slice::from_ref(&message), &HashSet::new());
        assert_eq!(warnings.len(), 1);
        assert_eq!(warnings[0].code, DiagnosticCode::W0050);
        assert_eq!(warnings[0].severity, Severity::Warning);
        assert!(warnings[0].message.contains("namespace 'fs'"));

        let denied = HashSet::from([DiagnosticCode::W0050]);
        let errors = namespace_diagnostics(&[message], &denied);
        assert_eq!(errors.len(), 1);
        assert_eq!(errors[0].severity, Severity::Error);
    }

    #[test]
    fn a_test_build_is_artifact_independent() {
        // The library case that made `owl test` report every file as ok having
        // run nothing: kioto, mire, sdl, sqlite and blu all declare this.
        let shared =
            normalize_test_build_options(&opts(LibType::Shared, RuntimeTier::Minimal, true))
                .expect("shared artifact must be normalized for a test");
        assert!(matches!(shared.c_defs.artifact, LibType::Bin));

        let statik =
            normalize_test_build_options(&opts(LibType::Static, RuntimeTier::Minimal, true))
                .expect("static artifact must be normalized for a test");
        assert!(matches!(statik.c_defs.artifact, LibType::Bin));

        // Already an executable: nothing to do, so nothing is cloned.
        assert!(
            normalize_test_build_options(&opts(LibType::Bin, RuntimeTier::Minimal, true)).is_none()
        );
    }

    #[test]
    fn a_test_build_always_gets_a_runtime() {
        // A test needs the runtime to run on, so a manifest declaring the
        // freestanding tier is lifted to minimal.
        let freestanding =
            normalize_test_build_options(&opts(LibType::Bin, RuntimeTier::None, true))
                .expect("none runtime must be lifted for a test");
        assert!(matches!(freestanding.c_defs.runtime, RuntimeTier::Minimal));

        // A minimal-tier project keeps its tier. Paired with a shared artifact
        // so there is a normalization to observe: only the artifact moves.
        let minimal =
            normalize_test_build_options(&opts(LibType::Shared, RuntimeTier::Minimal, true))
                .expect("shared artifact must be normalized alongside a minimal tier");
        assert!(matches!(minimal.c_defs.runtime, RuntimeTier::Minimal));
        assert!(matches!(minimal.c_defs.artifact, LibType::Bin));

        // Bin + minimal needs no normalization at all, and must not clone to
        // say so.
        assert!(
            normalize_test_build_options(&opts(LibType::Bin, RuntimeTier::Minimal, true)).is_none()
        );
    }

    #[test]
    fn the_removed_full_tier_name_resolves_to_minimal() {
        // The `full` tier was removed after measurement. The name must keep
        // resolving so an existing project keeps building, and it must resolve
        // to the tier that exists rather than silently reaching a deleted one.
        assert!(matches!(
            RuntimeTier::parse("full"),
            Some(RuntimeTier::Minimal)
        ));
        assert!(matches!(
            RuntimeTier::parse("FULL"),
            Some(RuntimeTier::Minimal)
        ));
    }

    #[test]
    fn a_normal_build_is_never_touched() {
        // The whole point is that this applies to tests only. A library build
        // must keep the artifact it was configured with, or packages would
        // stop being able to publish.
        assert!(
            normalize_test_build_options(&opts(LibType::Shared, RuntimeTier::None, false))
                .is_none()
        );
        assert!(
            normalize_test_build_options(&opts(LibType::Static, RuntimeTier::Minimal, false))
                .is_none()
        );
    }
}
