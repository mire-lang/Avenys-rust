use super::*;
use std::fs;

pub fn cache_file_path(source_path: &Path) -> PathBuf {
    if let Ok(path) = std::env::var("MIRE_CACHE_DIR")
        && !path.is_empty()
    {
        return PathBuf::from(path);
    }
    let base = if let Some(project_root) =
        find_project_root(source_path.parent().unwrap_or_else(|| Path::new(".")))
    {
        project_root.join("bin")
    } else {
        source_path
            .parent()
            .unwrap_or_else(|| Path::new("."))
            .join("bin")
    };
    base.join(CACHE_DIR_NAME)
}

pub fn source_hash(source: &str) -> u64 {
    let mut hasher = FxHasher::new();
    source.hash(&mut hasher);
    hasher.finish()
}

pub fn source_hash2(source: &str) -> u64 {
    let mut hasher = FxHasher::with_seed(0x9e3779b97f4a7c15);
    source.hash(&mut hasher);
    hasher.finish()
}

/// Identity of the running compiler binary.
///
/// The package version alone is not enough: during development the version
/// often stays put while the compiler changes, and a cache keyed only on
/// `CARGO_PKG_VERSION` then serves artifacts produced by the previous build.
/// Use the executable's size and modification time so a rebuilt compiler
/// invalidates every cache derived from it.
fn compiler_fingerprint() -> u64 {
    static FINGERPRINT: std::sync::OnceLock<u64> = std::sync::OnceLock::new();
    *FINGERPRINT.get_or_init(|| {
        let Ok(exe) = std::env::current_exe() else {
            return 0;
        };
        let Ok(metadata) = fs::metadata(exe) else {
            return 0;
        };
        let mut hasher = FxHasher::new();
        metadata.len().hash(&mut hasher);
        if let Ok(modified) = metadata.modified()
            && let Ok(age) = modified.duration_since(std::time::UNIX_EPOCH)
        {
            age.as_nanos().hash(&mut hasher);
        }
        hasher.finish()
    })
}

pub fn build_fingerprint(
    source_path: &Path,
    files: &HashMap<PathBuf, LoadedFile>,
    mode: BuildMode,
    import_mode: ImportMode,
    opt_level: OptLevel,
    emit_binary: bool,
    c_sources_combined: &str,
    policy: u64,
) -> u64 {
    let mut hasher = FxHasher::new();
    normalize_path_key(source_path).hash(&mut hasher);
    mode.hash(&mut hasher);
    import_mode.hash(&mut hasher);
    opt_level.hash(&mut hasher);
    emit_binary.hash(&mut hasher);
    env!("CARGO_PKG_VERSION").hash(&mut hasher);
    compiler_fingerprint().hash(&mut hasher);
    policy.hash(&mut hasher);
    c_sources_combined.hash(&mut hasher);

    let mut file_entries: Vec<_> = files.iter().collect();
    file_entries.sort_by_key(|(left, _)| *left);
    for (path, info) in file_entries {
        normalize_path_key(path).hash(&mut hasher);
        info.hash.hash(&mut hasher);

        let mut deps = info.direct_dependencies.clone();
        deps.sort();
        for dependency in deps {
            normalize_path_key(&dependency).hash(&mut hasher);
        }
    }

    hasher.finish()
}

pub(crate) fn build_cache_key(
    source_path: &Path,
    mode: BuildMode,
    import_mode: ImportMode,
    emit_binary: bool,
    persist_ir: bool,
    test_mode: bool,
) -> String {
    format!(
        "{}::{mode:?}::{import_mode:?}::{emit_binary}::{persist_ir}::test={test_mode}",
        normalize_path_key(source_path)
    )
}

pub(crate) fn mir_cache_key(
    source_path: &Path,
    fn_name: &str,
    body_hash: u64,
    opt_level: OptLevel,
) -> String {
    format!(
        "{}::mir::{}::{:#x}::opt={opt_level:?}::c={:#x}",
        normalize_path_key(source_path),
        fn_name,
        body_hash,
        compiler_fingerprint(),
    )
}

/// Identity of the security policy in force.
///
/// The analysis cache holds the answer of the typecheck, and the typecheck
/// answers differently under a different policy: a symbol the policy allows
/// is accepted and one it does not is refused. A cached answer from another
/// policy would answer for a policy that is not in force, so the policy is
/// part of the fingerprint.
///
/// The policy comes from two places. `MIRE_SECURITY` is what the command line
/// published — the merged form of `--security-mode`, `--extern`,
/// `--extern-lib`, `--allow-macro` and `--allow-unsafe`. `MIRE_CONFIG` is the
/// manifest, whose `[security]` section is the policy when the command line
/// published none. Both are hashed: a build that changes the policy changes
/// the fingerprint and misses the cache.
pub(crate) fn security_fingerprint() -> u64 {
    security_fingerprint_of(
        std::env::var("MIRE_SECURITY").ok(),
        std::env::var("MIRE_CONFIG").ok(),
    )
}

/// The fingerprint of a policy, given what the environment says.
///
/// The policy is a JSON document, and the fingerprint is over its meaning:
/// two documents that say the same thing in another order or with another
/// spacing are the same policy and have the same fingerprint. A document
/// that does not parse is hashed as it is written.
fn security_fingerprint_of(security_json: Option<String>, config_path: Option<String>) -> u64 {
    let mut hasher = FxHasher::new();
    if let Some(json) = security_json {
        canonical_policy(&json).hash(&mut hasher);
    }
    if let Some(path) = config_path.filter(|p| !p.is_empty()) {
        path.hash(&mut hasher);
        if let Ok(content) = fs::read_to_string(&path) {
            content.hash(&mut hasher);
        }
    }
    hasher.finish()
}

/// The canonical form of a policy document.
///
/// The keys of an object are put in order, so the order they were written in
/// does not change the form. A document that is not JSON keeps the form it
/// was written in.
fn canonical_policy(json: &str) -> String {
    match serde_json::from_str::<serde_json::Value>(json) {
        Ok(value) => canonical_json(&value),
        Err(_) => json.to_string(),
    }
}

/// The canonical form of a JSON value.
fn canonical_json(value: &serde_json::Value) -> String {
    match value {
        serde_json::Value::Object(entries) => {
            let mut keys: Vec<&String> = entries.keys().collect();
            keys.sort();
            let mut out = String::from("{");
            for (index, key) in keys.iter().enumerate() {
                if index > 0 {
                    out.push(',');
                }
                out.push_str(&serde_json::to_string(key).unwrap_or_default());
                out.push(':');
                out.push_str(&canonical_json(&entries[*key]));
            }
            out.push('}');
            out
        }
        serde_json::Value::Array(items) => {
            let mut out = String::from("[");
            for (index, item) in items.iter().enumerate() {
                if index > 0 {
                    out.push(',');
                }
                out.push_str(&canonical_json(item));
            }
            out.push(']');
            out
        }
        other => other.to_string(),
    }
}

pub fn dependency_fingerprint(files: &HashMap<PathBuf, LoadedFile>, policy: u64) -> u64 {
    let mut hasher = FxHasher::new();
    env!("CARGO_PKG_VERSION").hash(&mut hasher);
    compiler_fingerprint().hash(&mut hasher);
    policy.hash(&mut hasher);

    let mut file_entries: Vec<_> = files.iter().collect();
    file_entries.sort_by_key(|(left, _)| *left);
    for (path, info) in file_entries {
        normalize_path_key(path).hash(&mut hasher);
        info.hash.hash(&mut hasher);

        let mut deps = info.direct_dependencies.clone();
        deps.sort();
        for dependency in deps {
            normalize_path_key(&dependency).hash(&mut hasher);
        }
    }

    hasher.finish()
}

pub(crate) fn analysis_cache_key(
    source_path: &Path,
    source_hash: u64,
    dep_fingerprint: u64,
) -> String {
    format!(
        "{}::analysis::{:#x}::{:#x}",
        normalize_path_key(source_path),
        source_hash,
        dep_fingerprint,
    )
}

pub(crate) fn latest_analysis_key(source_path: &Path, policy: u64) -> String {
    // The alias names the most recent analysis of the file, and the analysis
    // answers under the policy in force. The policy is part of the name, so a
    // build under another policy does not reuse the statements of this one.
    format!(
        "{}::analysis::latest::{:#x}",
        normalize_path_key(source_path),
        policy,
    )
}

pub(crate) fn normalize_path_key(path: &Path) -> String {
    std::fs::canonicalize(path)
        .unwrap_or_else(|_| path.to_path_buf())
        .to_string_lossy()
        .to_string()
}

pub fn statement_export_name(statement: &Statement) -> Option<&str> {
    match statement {
        Statement::Let {
            name, visibility, ..
        } => {
            if *visibility == Visibility::Public {
                Some(name.as_str())
            } else {
                None
            }
        }
        Statement::Function {
            name, visibility, ..
        } => {
            if *visibility == Visibility::Public {
                Some(name.as_str())
            } else {
                None
            }
        }
        Statement::Type {
            name, visibility, ..
        }
        | Statement::Skill {
            name, visibility, ..
        }
        | Statement::Enum {
            name, visibility, ..
        } => {
            if *visibility == Visibility::Public {
                Some(name.as_str())
            } else {
                None
            }
        }
        Statement::Module { name, .. } | Statement::ExternLib { name, .. } => Some(name.as_str()),
        Statement::ExternFunction {
            name, visibility, ..
        } => {
            if *visibility == Visibility::Public {
                Some(name.as_str())
            } else {
                None
            }
        }
        Statement::Load { path, alias, .. } => Some(
            alias
                .as_deref()
                .unwrap_or_else(|| path.last().map(|s| s.as_str()).unwrap_or("")),
        ),
        _ => None,
    }
}

pub(crate) fn manifest_cache_settings(source_path: &Path) -> Result<CacheSettings> {
    let Some(project_root) =
        find_project_root(source_path.parent().unwrap_or_else(|| Path::new(".")))
    else {
        return Ok(CacheSettings::defaults());
    };

    let manifest_path = project_root.join("owl.toml");
    let raw = match fs::read_to_string(&manifest_path) {
        Ok(raw) => raw,
        Err(_) => return Ok(CacheSettings::defaults()),
    };

    #[derive(Deserialize)]
    struct ManifestFile {
        cache: Option<ManifestCache>,
        security: Option<ManifestSecurity>,
    }

    #[derive(Deserialize)]
    struct ManifestCache {
        max_units: Option<usize>,
        analysis_cache: Option<bool>,
        compression: Option<bool>,
        blob_checksum: Option<bool>,
    }

    #[derive(Deserialize)]
    struct ManifestSecurity {
        mode: Option<crate::avens::SecurityMode>,
    }

    let manifest = toml::from_str::<ManifestFile>(&raw).map_err(|err| {
        MireError::new(ErrorKind::Runtime {
            span: crate::error::Span::unknown(),
            message: format!("Invalid owl.toml cache configuration: {}", err),
        })
    })?;
    let defaults = CacheSettings::defaults();
    let cache = manifest.cache;
    let max_units = cache
        .as_ref()
        .and_then(|cache| cache.max_units)
        .unwrap_or(DEFAULT_MAX_UNITS);

    // In strict security mode, cache blobs are validated with a checksum on
    // read (see docs/SECURITY.md). Explicit `[cache].blob_checksum` overrides
    // the security-mode default.
    let strict_mode = manifest
        .security
        .as_ref()
        .and_then(|security| security.mode)
        == Some(crate::avens::SecurityMode::Strict);
    let blob_checksum = cache
        .as_ref()
        .and_then(|cache| cache.blob_checksum)
        .unwrap_or(strict_mode);

    Ok(CacheSettings {
        max_units: (max_units != 0).then_some(max_units),
        analysis_cache: cache
            .as_ref()
            .and_then(|cache| cache.analysis_cache)
            .unwrap_or(defaults.analysis_cache),
        compression: cache
            .as_ref()
            .and_then(|cache| cache.compression)
            .unwrap_or(defaults.compression),
        blob_checksum,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The policy is part of the key of every cached answer.
    ///
    /// The typecheck answers under the policy in force: a symbol the policy
    /// allows is accepted and one it does not is refused. A cached answer
    /// from another policy answers a question that was not asked, so the
    /// policy has to be in the key.
    #[test]
    fn the_policy_is_part_of_the_cache_keys() {
        let strict = security_fingerprint_of(
            Some(r#"{"mode":"strict","externs":["rt_*"]}"#.to_string()),
            None,
        );
        let open =
            security_fingerprint_of(Some(r#"{"mode":"open","externs":[]}"#.to_string()), None);
        assert_ne!(strict, open, "two policies have one fingerprint");

        let files: HashMap<PathBuf, LoadedFile> = HashMap::new();
        assert_ne!(
            dependency_fingerprint(&files, strict),
            dependency_fingerprint(&files, open),
            "the dependency fingerprint ignores the policy"
        );

        let path = Path::new("/tmp/avenys-policy-test.mire");
        assert_ne!(
            latest_analysis_key(path, strict),
            latest_analysis_key(path, open),
            "the latest analysis alias ignores the policy"
        );
    }

    /// The same policy has one fingerprint, whatever the environment says.
    #[test]
    fn a_policy_has_one_fingerprint() {
        // The same document, written in another order and with another
        // spacing. The policy is what it says, not how it is written, so the
        // fingerprint is the same.
        let first = security_fingerprint_of(
            Some(r#"{"mode":"strict","externs":["rt_*"]}"#.to_string()),
            None,
        );
        let second = security_fingerprint_of(
            Some("{\n  \"externs\": [ \"rt_*\" ],\n  \"mode\": \"strict\"\n}".to_string()),
            None,
        );
        assert_eq!(
            first, second,
            "the spelling of a policy is not the meaning of the policy"
        );

        // A policy that says something else has another fingerprint.
        let third = security_fingerprint_of(
            Some(r#"{"mode":"open","externs":["rt_*"]}"#.to_string()),
            None,
        );
        assert_ne!(first, third, "two policies have one fingerprint");
    }
}
