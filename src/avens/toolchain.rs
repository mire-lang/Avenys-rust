use super::*;

#[allow(dead_code)]
pub(super) fn collect_c_files(
    dir: &std::path::Path,
    files: &mut Vec<String>,
) -> std::io::Result<()> {
    for entry in std::fs::read_dir(dir)? {
        let entry = entry?;
        let path = entry.path();
        if path.is_dir() {
            collect_c_files(&path, files)?;
        } else if path.extension().and_then(|extension| extension.to_str()) == Some("c") {
            files.push(path.to_string_lossy().into_owned());
        }
    }
    Ok(())
}

/// Tags every function definition with a size-preference attribute.
///
/// LLVM no longer has `-Os`/`-Oz` pipelines; the equivalent is O2 plus an
/// attribute on each function, so the flag alone was not enough and both
/// documented options failed on every build.
fn apply_size_attribute(ir: &str, attribute: &str) -> String {
    let mut out = String::with_capacity(ir.len() + 64);
    for line in ir.lines() {
        // Insert just before the body, which is the position LLVM reads
        // function attributes from. An existing attribute group (`#0`) stays
        // where it is; this just adds to the list.
        if line.starts_with("define ")
            && let Some(body) = line.rfind('{')
        {
            out.push_str(&line[..body]);
            out.push(' ');
            out.push_str(attribute);
            out.push(' ');
            out.push_str(&line[body..]);
            out.push('\n');
            continue;
        }
        out.push_str(line);
        out.push('\n');
    }
    out
}

fn optimizer_target_args(target: Option<&str>, cpu: Option<&str>) -> Vec<String> {
    let mut args = Vec::with_capacity(4);
    if let Some(target) = target {
        args.extend(["--mtriple".to_string(), target.to_string()]);
    }
    if let Some(cpu) = cpu {
        args.extend(["--mcpu".to_string(), cpu.to_string()]);
    }
    args
}

pub(super) fn optimize_ir(
    ir: &str,
    opt_level: OptLevel,
    source_filename: &str,
    target: Option<&str>,
    cpu: Option<&str>,
) -> Result<String> {
    let ir = match opt_level.size_attribute() {
        Some(attribute) => apply_size_attribute(ir, attribute),
        None => ir.to_string(),
    };
    let mut command = Command::new("opt");
    command
        .arg("-S")
        .arg(opt_level.as_opt_flag())
        .args(optimizer_target_args(target, cpu))
        .stdin(Stdio::piped())
        .stdout(Stdio::piped());
    let mut child = command.spawn().map_err(|err| {
        MireError::new(ErrorKind::Runtime {
            span: crate::error::Span::unknown(),
            message: format!("Failed to run opt: {}", err),
        })
        .with_filename(source_filename.to_string())
    })?;
    if let Some(stdin) = child.stdin.as_mut() {
        stdin.write_all(ir.as_bytes()).map_err(|err| {
            MireError::new(ErrorKind::Runtime {
                span: crate::error::Span::unknown(),
                message: format!("Failed to stream IR into opt: {}", err),
            })
            .with_filename(source_filename.to_string())
        })?;
    }
    if let Ok(path) = std::env::var("AVENYS_DUMP_IR") {
        let _ = std::fs::write(&path, ir.as_bytes());
    }
    let output = child.wait_with_output().map_err(|err| {
        MireError::new(ErrorKind::Runtime {
            span: crate::error::Span::unknown(),
            message: format!("Failed to wait for opt: {}", err),
        })
        .with_filename(source_filename.to_string())
    })?;
    if !output.status.success() {
        return Err(MireError::new(ErrorKind::Runtime {
            span: crate::error::Span::unknown(),
            message: format!(
                "opt failed for `{}` with status {}.\nstderr:\n{}",
                source_filename,
                output.status,
                String::from_utf8_lossy(&output.stderr).trim()
            ),
        })
        .with_filename(source_filename.to_string()));
    }
    let optimized = String::from_utf8_lossy(&output.stdout).into_owned();
    if let Ok(path) = std::env::var("MIRE_DUMP_OPT_IR_OUT") {
        let _ = std::fs::write(&path, optimized.as_bytes());
    }
    Ok(optimized)
}

pub(super) fn compile_binary_from_ir(
    ir: &str,
    c_object_files: &[String],
    binary_path: &Path,
    extern_libs: &[(String, String)],
    opt_level: OptLevel,
    source_filename: &str,
    link_crypto_libs: bool,
) -> Result<()> {
    let c_defs = super::build_support::c_defs();
    if matches!(c_defs.artifact, super::config::LibType::Static) {
        // A static library is an archive of objects, not a linked executable
        // with an `.a` suffix. Compile the generated LLVM IR separately and
        // package it together with the runtime/PAL objects using llvm-ar.
        let ir_object = binary_path.with_extension("mire.ir.o");
        // LLVM owns IR-to-object lowering here. Clang is intentionally not
        // involved in producing the Mire object; the runtime C objects are
        // still compiled separately by the C compiler below.
        //
        // The lowering goes through `lower_ir_to_object`, like every other
        // artifact. The target is passed as `-mtriple`, which is the spelling
        // llc knows: `--target` is not one of llc's options, and llc refused
        // the whole command line when it saw it. The archive was never built
        // and the compiler reported a broken pipe on the IR rather than the
        // option llc complained about.
        //
        // The objects of a static archive are not position-independent: the C
        // objects beside them are compiled without `-fPIC` too.
        lower_ir_to_object(
            ir,
            &ir_object,
            c_defs.target.as_deref(),
            c_defs.cpu.as_deref(),
            opt_level,
            source_filename,
            false,
            false,
        )?;

        // The destination may be a stale executable from an older compiler
        // version; llvm-ar otherwise tries to update it as an archive.
        let _ = std::fs::remove_file(binary_path);
        let mut archive = Command::new("llvm-ar");
        archive.arg("rcs").arg(binary_path).arg(&ir_object);
        for object in c_object_files {
            archive.arg(object);
        }
        let status = archive.status().map_err(|err| {
            MireError::new(ErrorKind::Runtime {
                span: crate::error::Span::unknown(),
                message: format!("Failed to run llvm-ar: {}", err),
            })
            .with_filename(source_filename.to_string())
        })?;
        let _ = std::fs::remove_file(&ir_object);
        if !status.success() {
            return Err(MireError::new(ErrorKind::Runtime {
                span: crate::error::Span::unknown(),
                message: format!(
                    "llvm-ar failed while creating {} ({status})",
                    binary_path.display()
                ),
            })
            .with_filename(source_filename.to_string()));
        }
        return Ok(());
    }

    if matches!(c_defs.artifact, super::config::LibType::Shared) {
        // A shared library has no process startup objects. Lower Mire IR with
        // LLVM and link the resulting object with the C PAL/runtime objects.
        let is_none_tier = matches!(c_defs.runtime, super::config::RuntimeTier::None);
        let ir_object = binary_path.with_extension("mire.ir.o");
        lower_ir_to_object(
            ir,
            &ir_object,
            c_defs.target.as_deref(),
            c_defs.cpu.as_deref(),
            opt_level,
            source_filename,
            true,
            false,
        )?;

        let mut linker = Command::new("ld.lld");
        linker.arg("-shared").arg("-o").arg(binary_path);
        let tcc_path = build_support::find_tcc().unwrap_or_else(|| "tcc".to_string());
        add_tcc_library_search_paths(&tcc_path, &mut linker);
        linker.arg(&ir_object);
        for object in c_object_files {
            linker.arg(object);
        }
        if !is_none_tier {
            linker.arg("-lm");
            if link_crypto_libs {
                linker.args(["-lssl", "-lcrypto", "-lsodium"]);
            }
        }
        for (lib_name, lib_path) in extern_libs {
            let native = std::path::Path::new(lib_path);
            if native.exists() {
                linker.arg(native);
                if let Some(parent) = native.parent() {
                    linker.arg(format!("-L{}", parent.display()));
                }
            } else if !lib_path.is_empty() {
                let clean_name = if lib_name.contains('.') {
                    lib_name.rsplit('.').next().unwrap_or(lib_name)
                } else {
                    lib_name
                };
                linker.arg(format!("-l{}", clean_name));
            }
        }
        let mut bundle_warned = std::collections::HashSet::new();
        for lib in &c_defs.libs {
            let clean_name = if lib.contains('.') {
                lib.rsplit('.').next().unwrap_or(lib)
            } else {
                lib
            };
            push_bundled_library(
                &mut linker,
                clean_name.trim_start_matches("lib"),
                &c_defs.cflags,
                c_defs.bundle,
                &mut bundle_warned,
            )?;
        }
        let output = linker.output().map_err(|err| {
            MireError::runtime(format!("Failed to run ld.lld: {err}"))
                .with_filename(source_filename.to_string())
        })?;
        let _ = std::fs::remove_file(&ir_object);
        if !output.status.success() {
            return Err(MireError::runtime(format!(
                "ld.lld failed while building shared library:\n{}",
                String::from_utf8_lossy(&output.stderr).trim()
            ))
            .with_filename(source_filename.to_string()));
        }
        return Ok(());
    }

    // Lower Mire IR independently of the native link driver. Tcc is
    // responsible for target-aware CRT/libc/native-library linking.
    //
    // tcc's aarch64/riscv64 linkers cannot relocate the GOT entries that
    // LLVM emits for PIC code ("Unknown relocation type for got: N"), so use
    // non-PIC codegen for executables on those targets. Shared libraries go
    // through ld.lld above and stay PIC.
    let static_executable = c_defs
        .target
        .as_deref()
        .map(|triple| triple.starts_with("aarch64") || triple.starts_with("riscv64"))
        .unwrap_or(cfg!(any(target_arch = "aarch64", target_arch = "riscv64")));
    // A build that asks for no start files or no libc cannot be linked by tcc:
    // tcc rejects `-nostartfiles` outright ("invalid option -- '-nostartfiles'")
    // and only knows `-nostdlib`. clang understands both, so the freestanding
    // path is driven by clang.
    let freestanding_link = c_defs.nostartfiles || c_defs.nostdlib;
    let is_binary = matches!(c_defs.artifact, super::config::LibType::Bin);
    // A freestanding binary starts at a user-provided `_start`. Without the C
    // runtime there is nothing to hand control to `main`, and the process
    // entry point must not return: a `ret` there jumps to address zero.
    let freestanding_binary = freestanding_link && is_binary;
    let ir_object = binary_path.with_extension("mire.ir.o");
    lower_ir_to_object(
        ir,
        &ir_object,
        c_defs.target.as_deref(),
        c_defs.cpu.as_deref(),
        opt_level,
        source_filename,
        !static_executable && !freestanding_binary,
        freestanding_binary,
    )?;

    let link_program = if static_executable || freestanding_link {
        build_support::find_clang().ok_or_else(|| {
            MireError::new(ErrorKind::Runtime {
                span: crate::error::Span::unknown(),
                message: "clang not found. A freestanding build (nostartfiles/nostdlib) is linked with clang: install clang or set the CLANG_PATH environment variable."
                    .to_string(),
            })
        })?
    } else {
        build_support::find_tcc().ok_or_else(|| {
            MireError::new(ErrorKind::Runtime {
                span: crate::error::Span::unknown(),
                message: "libtcc (tcc) not found. Install tcc or set the TCC_PATH environment variable. Native linking requires libtcc."
                    .to_string(),
            })
        })?
    };
    let mut linker = Command::new(&link_program);
    if static_executable || freestanding_binary {
        // The IR was lowered non-PIC; pairing it with a PIE link would fail.
        // `-fno-pie` rather than `-no-pie`: the latter is a link-only spelling
        // and clang warns that it went unused when the link has no source to
        // compile, which is the case for a freestanding binary.
        linker.arg("-fno-pie");
        if let Some(triple) = c_defs.target.as_deref() {
            linker.arg(format!("--target={triple}"));
        }
    }
    let mut seen_objects = std::collections::HashSet::new();

    // Pass the LLVM object and native objects to the target-aware linker.
    linker.arg(&ir_object);
    seen_objects.insert(ir_object.to_string_lossy().into_owned());
    for obj in c_object_files {
        if seen_objects.insert(obj.clone()) {
            linker.arg(obj);
        }
    }
    linker.stdout(Stdio::piped()).stderr(Stdio::piped());

    linker.arg("-o").arg(binary_path);
    linker.arg(opt_level.as_opt_flag());

    let is_none_tier = matches!(c_defs.runtime, super::config::RuntimeTier::None);
    let is_library = matches!(
        c_defs.artifact,
        super::config::LibType::Static | super::config::LibType::Shared
    );
    let is_shared = matches!(c_defs.artifact, super::config::LibType::Shared);

    // For shared libraries, pass -shared and -fPIC to tcc
    if is_shared {
        linker.arg("-shared");
        linker.arg("-fPIC");
    }

    // In freestanding mode (none tier), skip runtime libraries — the program
    // provides its own implementations.  In full/minimal tiers, link the
    // standard runtime dependencies.  Crypto libs (libssl/libcrypto/libsodium)
    // are only linked when PAL files are actually compiled.
    if !is_none_tier {
        // Neither -lm nor the crypto libraries go on the first attempt. Each
        // one costs start-up time in the dynamic loader -- mapping and
        // relocating libm, libmvec, libsodium, libssl and libcrypto, plus
        // whatever libcrypto drags in -- and a program that prints an integer
        // needs none of them. Both are added back only if the link says a
        // symbol is missing.
    }

    // Skip C runtime startup files for libraries (shared/static) and when
    // explicitly requested via nostartfiles.  Libraries don't need a main entry point.
    let needs_nostartfiles = c_defs.nostartfiles || (is_library && !is_shared);
    if needs_nostartfiles {
        // Allow nostartfiles for libraries regardless of tier; for binaries it requires none tier.
        if c_defs.nostartfiles && !is_none_tier && !is_library {
            return Err(MireError::new(ErrorKind::Runtime {
                span: crate::error::Span::unknown(),
                message: "`nostartfiles = true` requires `runtime = \"none\"` or library type (static/shared)".to_string(),
            }).with_filename(source_filename.to_string()));
        }
        linker.arg("-nostartfiles");
    }
    // True no-libc: skip standard library (libc, libgcc, etc.)
    if c_defs.nostdlib {
        if !is_none_tier {
            return Err(MireError::new(ErrorKind::Runtime {
                span: crate::error::Span::unknown(),
                message: "`nostdlib = true` requires `runtime = \"none\"`".to_string(),
            })
            .with_filename(source_filename.to_string()));
        }
        if !c_defs.nostartfiles {
            return Err(MireError::new(ErrorKind::Runtime {
                span: crate::error::Span::unknown(),
                message: "`nostdlib = true` requires `nostartfiles = true`".to_string(),
            })
            .with_filename(source_filename.to_string()));
        }
        linker.arg("-nostdlib");
    }

    // Pass user-defined cflags
    for flag in &c_defs.cflags {
        linker.arg(flag);
    }

    // Add -ffreestanding for none tier or when nostartfiles is set
    if is_none_tier || c_defs.nostartfiles {
        linker.arg("-ffreestanding");
    }

    if freestanding_binary {
        // No dynamic loader and no C runtime: the result is a static ELF that
        // starts at the symbol the program provides. `-e` names that symbol;
        // without it the linker looks for `_start` anyway, but the explicit
        // form says what the build expects and survives a toolchain whose
        // default entry differs.
        linker.arg("-static");
        linker.arg("-Wl,-e,_start");
        // A linker that cannot find the entry symbol only warns and falls
        // back to the first byte of the text segment. The result is a binary
        // that starts in the middle of whatever function happens to be there,
        // so the warning has to be the end of the build rather than a note
        // the user scrolls past.
        linker.arg("-Wl,--fatal-warnings");
        // Drop the functions the program never calls. Together with the
        // per-function sections of the IR object, this keeps the standard
        // macros -- which reach the runtime -- out of a binary that links no
        // runtime.
        linker.arg("-Wl,--gc-sections");
        // The unwind table header indexes the frames of the program. With the
        // functions in separate sections the header can point at overlapping
        // frames, and the linker refuses the result. A freestanding binary
        // has no unwinder to serve.
        linker.arg("-Wl,--no-eh-frame-hdr");
    }

    // A freestanding binary links no C library, so there is no pthread to ask
    // for. Passing `-pthread` there is harmless for clang but would define
    // `_REENTRANT` for a program that has no libc headers.
    if !freestanding_binary {
        linker.arg("-pthread");
    }

    // `-x ir -` applies to subsequent inputs in clang. Reset the language
    // before passing native .so/.a files, otherwise clang parses archives as
    // LLVM text and reports a misleading IR syntax error. The reset is added
    // where the first native library follows it: clang warns when `-x none`
    // trails the last input, and a freestanding link has no native library.
    let mut language_reset = false;
    for (lib_name, lib_path) in extern_libs {
        let clean_name = if lib_name.contains('.') {
            lib_name.rsplit('.').next().unwrap_or(lib_name)
        } else {
            lib_name
        };
        let explicit_native =
            lib_path.ends_with(".so") || lib_path.ends_with(".dylib") || lib_path.ends_with(".a");
        if explicit_native {
            if !language_reset {
                linker.arg("-x").arg("none");
                language_reset = true;
            }
            let native_path = std::path::Path::new(&lib_path);
            // Resolve to an absolute path so the linker finds the file
            // regardless of the process working directory and regardless of
            // the tcc version's `-l` basename handling (Ubuntu's tcc rejects
            // `-l<name>.so` where Arch's accepts it).
            let resolved = native_path
                .canonicalize()
                .unwrap_or_else(|_| native_path.to_path_buf());
            if let Some(parent) = resolved.parent() {
                linker.arg(format!("-L{}", parent.display()));
                if lib_path.ends_with(".so") || lib_path.ends_with(".dylib") {
                    // Keep explicit fixture/shared-library dependencies
                    // runnable without LD_LIBRARY_PATH. Absolute rpaths are
                    // intentional for project-local test libraries.
                    linker.arg(format!("-Wl,-rpath,{}", parent.display()));
                }
            }
            // Pass the full path to the .so/.a directly. tcc accepts native
            // library files as inputs and does not need the GNU `-l:filename`
            // syntax, which it does not support. This avoids relying on the
            // file being discoverable by basename through `-l`.
            linker.arg(&resolved);
        } else if lib_path.as_str() != clean_name && !lib_path.is_empty() {
            // Pass the path directly rather than `-l:<path>`: tcc does not
            // accept the GNU `-l:filename` syntax.
            linker.arg(format!("-l{}", clean_name.trim_start_matches("lib")));
        }
        if !explicit_native {
            linker.arg("-l");
            linker.arg(clean_name);
        }
    }

    let mut bundle_warned = std::collections::HashSet::new();
    for lib in c_defs.libs.iter() {
        let clean_name = if lib.contains('.') {
            lib.rsplit('.').next().unwrap_or(lib)
        } else {
            lib
        };
        // A bundled library may be handed to the linker as an archive or a
        // shared object rather than as `-lname`, so the language reset has to
        // be in place before it.
        if !language_reset {
            linker.arg("-x").arg("none");
            language_reset = true;
        }
        push_bundled_library(
            &mut linker,
            clean_name.trim_start_matches("lib"),
            &c_defs.cflags,
            c_defs.bundle,
            &mut bundle_warned,
        )?;
    }

    // Some tcc builds refuse to mix an LLVM-emitted object with their own
    // startup objects because the two disagree on the `.note.GNU-stack`
    // section flags ("section type conflict: .note.GNU-stack 01 <> 07").
    // Neither the compile flags nor -Wl,-z,noexecstack change the note; only
    // dropping the section does, and tcc's linker emits no GNU_STACK program
    // header of its own, so nothing is lost. Retrying once keeps the normal
    // path free of an extra process.
    let link_args = linker
        .get_args()
        .map(|a| a.to_os_string())
        .collect::<Vec<_>>();
    let mut output = run_link(&link_program, &link_args)?;
    if link_failed_on_gnu_stack_note(&output) {
        output = retry_link_without_gnu_stack_note(&link_program, &link_args, &ir_object)?;
    }
    // Only now add the crypto libraries, and only if the link without them
    // failed for want of a crypto symbol. `link_crypto_libs` is the caller's
    // guess that some PAL object might need them; a link that succeeds
    // without them has proved the guess wrong.
    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        let mut extra: Vec<&str> = Vec::new();
        if stderr.contains("undefined symbol")
            || stderr.contains("unresolved reference to")
            || stderr.contains("undefined reference to")
        {
            // Ask which library could define what is missing rather than
            // guessing: a real error leaves both lists empty and is reported
            // unchanged below.
            if missing_symbols_resolve_to_libm(&stderr) {
                extra.push("-lm");
            }
            if link_crypto_libs {
                extra.extend(crypto_libs_for(&stderr));
            }
        }
        if !extra.is_empty() {
            let mut retry = link_args.clone();
            retry.extend(extra.iter().map(|lib| std::ffi::OsString::from(*lib)));
            output = run_link(&link_program, &retry)?;
        }
    }

    let _ = std::fs::remove_file(&ir_object);
    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        let mut message = format!(
            "{} failed building `{}` (source: {}) with status {}.\nstdout:\n{}\nstderr:\n{}",
            link_program,
            binary_path.display(),
            source_filename,
            output.status,
            String::from_utf8_lossy(&output.stdout).trim(),
            stderr.trim()
        );
        if freestanding_binary && stderr.contains("_start") {
            message.push_str(
                "\nA freestanding binary starts at `_start`, the symbol the C runtime would normally provide. \
                 Declare `_start` in a [c] source and let it call the program's `main`.",
            );
        }
        return Err(MireError::new(ErrorKind::Runtime {
            span: crate::error::Span::new(1, 1),
            message,
        })
        .with_filename(source_filename.to_string()));
    }

    // Give the finished binary the same identity a rustc-built one carries, so
    // `file` reports a BuildID and a bug report can be matched to a build.
    // Best effort: an artifact this cannot rewrite (an `ar` archive, a
    // non-ELF output) is not a reason to fail a link that succeeded.
    if let Some(id) = crate::avens::build_id::embed_in(binary_path) {
        if std::env::var("MIRE_QUIET").is_err() {
            eprintln!("build-id: {}", crate::avens::build_id::to_hex(&id));
        }
    }

    Ok(())
}

fn run_link(linker_path: &str, args: &[std::ffi::OsString]) -> Result<std::process::Output> {
    Command::new(linker_path)
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .output()
        .map_err(|err| {
            MireError::new(ErrorKind::Runtime {
                span: crate::error::Span::unknown(),
                message: format!("Failed to run {}: {}", linker_path, err),
            })
        })
}

/// Version tags that glibc's libm stamps onto the symbols it provides.
///
/// Matching on the tag rather than on symbol names is what separates "needs
/// libm" from "some other library is missing": an undefined `sqrt` says
/// nothing about which library should define it, but `@GLIBC_2.29` does,
/// because every versioned symbol at or above 2.29 lives in libm/libmvec and
/// the base 2.2.5 set is plain libc.
fn missing_symbols_resolve_to_libm(link_error: &str) -> bool {
    // tcc says "undefined symbol 'sin'"; ld/clang say "undefined reference to `sin'".
    let mentions_missing = |line: &str| {
        line.contains("undefined symbol")
            || line.contains("unresolved reference to")
            || line.contains("undefined reference to")
    };
    if !link_error.lines().any(mentions_missing) {
        return false;
    }
    link_error
        .lines()
        .filter(|line| mentions_missing(line))
        .any(|line| {
            libm_version_tags().any(|tag| line.contains(tag)) || line_names_libm_symbol(line)
        })
}

/// Math functions that exist in libm.
///
/// tcc, the default linker, does not stamp undefined symbols with `@GLIBC_*`
/// version tags the way ld does: it reports a bare `undefined symbol 'sinh'`
/// and nothing else. The function name is then the only signal that libm (and
/// not some other library) is what is missing. This list is the set
/// `core/math.c` forwards to libc/libm; the C89 members (`sin`, `sqrt`, ...)
/// are also provided by glibc's libc, so a program using only those still
/// links without -lm, but a tcc build that reaches the C99 members
/// (`sinh`/`erf`/`tgamma`/...) needs it.
const LIBM_SYMBOLS: &[&str] = &[
    "sin",
    "cos",
    "tan",
    "asin",
    "acos",
    "atan",
    "atan2",
    "sinh",
    "cosh",
    "tanh",
    "asinh",
    "acosh",
    "atanh",
    "sqrt",
    "cbrt",
    "pow",
    "exp",
    "exp2",
    "expm1",
    "log",
    "log2",
    "log10",
    "log1p",
    "erf",
    "erfc",
    "tgamma",
    "lgamma",
    "hypot",
    "fabs",
    "fmod",
    "remainder",
    "fma",
    "copysign",
    "frexp",
    "ldexp",
    "nextafter",
    "modf",
    "floor",
    "ceil",
    "trunc",
    "llround",
    "fmax",
];

/// Pull the symbol name out of a linker's `undefined symbol 'NAME'` diagnostic
/// and report whether libm defines it.
fn line_names_libm_symbol(line: &str) -> bool {
    // Handles both `undefined symbol 'sin'` (tcc) and
    // `undefined reference to \`sin'` (ld/clang).
    let Some(start) = line.find(['\'', '`']) else {
        return false;
    };
    let rest = &line[start + 1..];
    let Some(end) = rest.find(['\'', '`']) else {
        return false;
    };
    LIBM_SYMBOLS.contains(&&rest[..end])
}

fn libm_version_tags() -> impl Iterator<Item = &'static str> {
    // libm gained versioned symbols across these releases; the first is
    // libmvec, the last covers everything since.
    ["@GLIBC_2.35", "@GLIBC_2.34", "@GLIBC_2.32", "@GLIBC_2.29"].into_iter()
}

/// Which libraries the crypto PAL ends up needing, and how to recognise each.
///
/// Split rather than "add all three" because the cost is very uneven.
/// libsodium depends on nothing but libc; libcrypto pulls in libz, libzstd and
/// four brotli objects, and every one of those has to be mapped and relocated
/// before `main` runs. Linking -lcrypto for a program whose only undefined
/// crypto symbol is `sodium_init` costs about 2 ms of start-up for nothing.
///
/// `crypto_` is deliberately not a marker: libsodium exports `crypto_hash_*`
/// and `crypto_sign_*` alongside the `sodium_*` names.
fn crypto_libs_for(link_error: &str) -> Vec<&'static str> {
    let mut libs = Vec::new();
    if ["sodium_", "randombytes_", "argon2_"]
        .iter()
        .any(|marker| link_error.contains(marker))
    {
        libs.push("-lsodium");
    }
    if ["SSL_", "EVP_", "OPENSSL_", "X509_", "BN_"]
        .iter()
        .any(|marker| link_error.contains(marker))
    {
        libs.push("-lssl");
        libs.push("-lcrypto");
    }
    libs
}

fn link_failed_on_gnu_stack_note(output: &std::process::Output) -> bool {
    if output.status.success() {
        return false;
    }
    let stderr = String::from_utf8_lossy(&output.stderr);
    stderr.contains("section type conflict") && stderr.contains(".note.GNU-stack")
}

/// A number that tells one link attempt's scratch directory from another's.
///
/// The scratch directory holds the stripped copies of the archives on the link
/// line, and it is removed when the link is done. Two links that ran at the
/// same time - a test suite building several binaries - shared one directory
/// when it was named after the process alone, and the first link to finish
/// took the copies the second link was still using away from it.
fn next_gnu_stack_scratch_id() -> u64 {
    static COUNTER: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    COUNTER.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
}

/// Drop `.note.GNU-stack` from every object and archive on the link line and
/// run the same link again.
///
/// The note is the disagreement: LLVM writes it as a PROGBITS section, the C
/// library's startup objects write it as a NOTE section, and tcc merges the
/// two by name and refuses the pair. The IR object is one half of it; an
/// archive that contributes a member is the other, because the member carries
/// the note the compiler that built the archive wrote.
///
/// An archive belongs to the project, so it is copied rather than rewritten:
/// the copy is what the link sees, and the file on disk stays as it was.
fn retry_link_without_gnu_stack_note(
    tcc_path: &str,
    link_args: &[std::ffi::OsString],
    ir_object: &Path,
) -> Result<std::process::Output> {
    let scratch = std::env::temp_dir().join(format!(
        "mire-gnu-stack-{}-{}",
        std::process::id(),
        next_gnu_stack_scratch_id()
    ));
    let _ = std::fs::create_dir_all(&scratch);
    let mut replacement: Vec<std::ffi::OsString> = Vec::with_capacity(link_args.len());
    for arg in link_args {
        let path = Path::new(arg);
        let is_object = path.is_file()
            && matches!(
                path.extension().and_then(|extension| extension.to_str()),
                Some("o") | Some("a")
            );
        if !is_object {
            replacement.push(arg.clone());
            continue;
        }
        if path == ir_object {
            // The IR object is the compiler's own scratch file: it can be
            // rewritten in place.
            if let Err(err) = strip_gnu_stack_note(path) {
                let _ = std::fs::remove_dir_all(&scratch);
                return Err(MireError::new(ErrorKind::Runtime {
                    span: crate::error::Span::unknown(),
                    message: format!(
                        "tcc rejected the LLVM object over .note.GNU-stack and the section \
                         could not be removed: {}",
                        err
                    ),
                }));
            }
            replacement.push(arg.clone());
            continue;
        }
        // The archive is the project's own file: it is copied into the scratch
        // directory and the copy is stripped.
        let Some(name) = path.file_name() else {
            replacement.push(arg.clone());
            continue;
        };
        let copy = scratch.join(name);
        let stripped = std::fs::copy(path, &copy)
            .ok()
            .filter(|_| strip_gnu_stack_note(&copy).is_ok());
        match stripped {
            Some(_) => replacement.push(copy.into_os_string()),
            None => replacement.push(arg.clone()),
        }
    }
    let output = run_link(tcc_path, &replacement);
    let _ = std::fs::remove_dir_all(&scratch);
    Ok(output?)
}

fn strip_gnu_stack_note(object: &Path) -> std::io::Result<()> {
    for tool in ["llvm-objcopy", "objcopy"] {
        let ran = Command::new(tool)
            .arg("--remove-section=.note.GNU-stack")
            .arg(object)
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status();
        if let Ok(status) = ran
            && status.success()
        {
            return Ok(());
        }
    }
    Err(std::io::Error::new(
        std::io::ErrorKind::NotFound,
        "neither llvm-objcopy nor objcopy could remove the section",
    ))
}

fn lower_ir_to_object(
    ir: &str,
    output: &Path,
    target: Option<&str>,
    cpu: Option<&str>,
    opt_level: OptLevel,
    source_filename: &str,
    position_independent: bool,
    function_sections: bool,
) -> Result<()> {
    let mut command = Command::new("llc");
    command
        .arg("-filetype=obj")
        .arg("-o")
        .arg(output)
        .arg(opt_level.as_opt_flag())
        // Align every block that has no fall-through predecessor (loop
        // headers, join points, branch targets) to a 64-byte cache line.
        // LLVM's default leaves them at whatever offset the surrounding code
        // produces, so adding a few instructions to an unrelated function can
        // move a hot loop across a cache line and change its throughput by
        // double digits even though the executed instructions are identical.
        // A 42-byte loop that straddles a line boundary is the common case
        // here; aligning the header keeps the whole loop in one line.
        .arg("--align-all-nofallthru-blocks=6")
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::piped());
    if position_independent {
        command.arg("-relocation-model=pic");
    }
    if function_sections {
        // One section per function, so the linker can drop the functions the
        // program never calls. A freestanding binary needs this: the standard
        // macros the project declares reach the runtime, and a binary that
        // links no runtime cannot resolve them even when nothing calls them.
        command.arg("-function-sections");
    }
    if let Some(target) = target {
        command.arg("-mtriple").arg(target);
    }
    // Instruction selection. Without this LLVM stays on its generic x86-64
    // baseline, so a build never emits andn/shrx/rorx/lzcnt or any vector
    // instruction even on a host that has them. The C leg of the benchmark
    // suite compiles with -march=native; matching it is the only way the two
    // numbers mean the same thing.
    if let Some(cpu) = cpu {
        command.arg("-mcpu").arg(cpu);
    }
    let mut child = command.spawn().map_err(|err| {
        MireError::runtime(format!("Failed to run llc: {err}"))
            .with_filename(source_filename.to_string())
    })?;
    if let Some(stdin) = child.stdin.as_mut() {
        stdin.write_all(ir.as_bytes()).map_err(|err| {
            MireError::runtime(format!("Failed to stream LLVM IR into llc: {err}"))
                .with_filename(source_filename.to_string())
        })?;
    }
    drop(child.stdin.take());
    let output_result = child.wait_with_output().map_err(|err| {
        MireError::runtime(format!("Failed to wait for llc: {err}"))
            .with_filename(source_filename.to_string())
    })?;
    if !output_result.status.success() {
        return Err(MireError::runtime(format!(
            "llc failed for {}:\n{}",
            source_filename,
            String::from_utf8_lossy(&output_result.stderr).trim()
        ))
        .with_filename(source_filename.to_string()));
    }
    Ok(())
}

/// Adds the host toolchain's library directories when `ld.lld` is used
/// directly. Tcc normally supplies these implicitly; bypassing Tcc means
/// that common libraries such as sqlite3 would otherwise be invisible to the
/// linker even though they are installed and available to normal C builds.
/// Library names that belong to the C runtime itself. Static-linking `libc.a`
/// or `libm.a` is a different decision from bundling a library dependency, and
/// doing it implicitly breaks the CRT setup on most hosts.
fn is_runtime_library(name: &str) -> bool {
    matches!(
        name,
        "c" | "m" | "pthread" | "dl" | "rt" | "gcc" | "gcc_s" | "stdc++" | "util"
    )
}

fn library_file_name(name: &str, extension: &str) -> String {
    format!("lib{}.{extension}", name.trim_start_matches("lib"))
}

fn library_search_dirs(cflags: &[String]) -> Vec<std::path::PathBuf> {
    let mut dirs = Vec::new();
    let mut i = 0;
    while i < cflags.len() {
        let flag = &cflags[i];
        if let Some(rest) = flag.strip_prefix("-L") {
            if !rest.is_empty() {
                dirs.push(std::path::PathBuf::from(rest));
            } else if let Some(next) = cflags.get(i + 1) {
                dirs.push(std::path::PathBuf::from(next));
                i += 1;
            }
        }
        i += 1;
    }
    for dir in [
        "/usr/lib",
        "/usr/lib64",
        "/usr/local/lib",
        "/usr/lib/x86_64-linux-gnu",
        "/lib",
        "/lib64",
        "/lib/x86_64-linux-gnu",
    ] {
        dirs.push(std::path::PathBuf::from(dir));
    }
    dirs
}

fn find_library_file(name: &str, extension: &str, cflags: &[String]) -> Option<std::path::PathBuf> {
    let file = library_file_name(name, extension);
    library_search_dirs(cflags)
        .into_iter()
        .map(|dir| dir.join(&file))
        .find(|candidate| candidate.is_file())
}

/// Resolve one `-l<name>` according to `--bundle`.
///
/// `static` prefers the archive and falls back to the shared object with
/// W0069; `static-strict` refuses the fallback with E0404; `dynamic` keeps the
/// linker's normal `-l` lookup. Runtime libraries and already-absolute paths
/// are left alone.
fn push_bundled_library(
    linker: &mut Command,
    name: &str,
    cflags: &[String],
    bundle: super::config::BundleMode,
    warned: &mut std::collections::HashSet<String>,
) -> Result<()> {
    use super::config::BundleMode;

    if matches!(bundle, BundleMode::Dynamic) || is_runtime_library(name) {
        // `-l` and the name are separate arguments on purpose: tcc treats
        // `-lfoo` and `-l foo` differently in a few versions.
        linker.arg("-l");
        linker.arg(name);
        return Ok(());
    }

    if let Some(archive) = find_library_file(name, "a", cflags) {
        linker.arg(archive);
        return Ok(());
    }

    let shared = find_library_file(name, "so", cflags);
    if matches!(bundle, BundleMode::StaticStrict) || shared.is_none() {
        let detail = match shared {
            Some(path) => format!("only the shared object `{}` was found", path.display()),
            None => "neither a static archive nor a shared object was found".to_string(),
        };
        return Err(MireError::native_dependency(
            format!(
                "native dependency `{name}` is missing a static archive\n  = note: {:?} requires `{}`\n  = note: {detail}\n  = help: install the static archive, or use `--bundle dynamic` to link the shared object on purpose",
                bundle,
                library_file_name(name, "a")
            ),
            crate::error::diagnostic::DiagnosticCode::E0404,
        ));
    }

    if warned.insert(name.to_string()) {
        let shared = shared.expect("checked above");
        eprintln!(
            "warning[W0069 static_bundle_fallback]: no static archive for `{name}`; linking dynamically\n  = note: `--bundle static` prefers `{}`; only `{}` was found\n  = help: install the static archive, or request dynamic linking explicitly with `--bundle dynamic`\n  = help: use `--bundle static-strict` to fail instead of falling back in CI",
            library_file_name(name, "a"),
            shared.display()
        );
    }
    linker.arg("-l");
    linker.arg(name);
    Ok(())
}

fn add_tcc_library_search_paths(tcc_path: &str, linker: &mut Command) {
    let output = match Command::new(tcc_path).arg("-print-search-dirs").output() {
        Ok(output) if output.status.success() => output,
        _ => return,
    };
    let text = String::from_utf8_lossy(&output.stdout);
    let mut in_libs = false;
    for line in text.lines() {
        if line.starts_with("libraries:") {
            in_libs = true;
            continue;
        }
        if in_libs {
            let trimmed = line.trim();
            if trimmed.is_empty() || trimmed.starts_with("libtcc1:") || trimmed.starts_with("crt:")
            {
                in_libs = false;
                continue;
            }
            if !trimmed.is_empty() {
                linker.arg(format!("-L{trimmed}"));
            }
        }
    }
}

#[allow(dead_code)]
pub(super) fn llvm_version() -> Result<String> {
    let output = Command::new("llvm-config")
        .arg("--version")
        .output()
        .map_err(|err| {
            MireError::new(ErrorKind::Runtime {
                span: crate::error::Span::unknown(),
                message: format!("Failed to run llvm-config: {}", err),
            })
        })?;
    if !output.status.success() {
        return Err(MireError::new(ErrorKind::Runtime {
            span: crate::error::Span::unknown(),
            message: "llvm-config --version failed".to_string(),
        }));
    }
    Ok(String::from_utf8_lossy(&output.stdout).trim().to_string())
}

#[cfg(test)]
mod optimizer_target_tests {
    use super::optimizer_target_args;

    #[test]
    fn optimizer_receives_the_selected_target_and_cpu() {
        assert_eq!(
            optimizer_target_args(Some("aarch64-unknown-linux-gnu"), Some("neoverse-n1")),
            [
                "--mtriple",
                "aarch64-unknown-linux-gnu",
                "--mcpu",
                "neoverse-n1"
            ]
        );
    }

    #[test]
    fn generic_optimizer_keeps_the_portable_default() {
        assert!(optimizer_target_args(None, None).is_empty());
    }
}
