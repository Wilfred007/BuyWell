//! Local developer tasks, run via `cargo xtask <command>`.
//!
//! Commands:
//!   check-layers   Assert the crate dependency boundaries between crates.
//!   openapi        Regenerate docs/openapi/{user,admin}.json from the live
//! `UserApiDoc`/`AdminApiDoc` definitions.
//!   db-reset       Drop, recreate, and re-migrate the local dev database
//!                  from DATABASE_URL. Destructive — local dev use only.

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

fn main() {
    let command = std::env::args().nth(1).unwrap_or_default();
    let exit = match command.as_str() {
        "check-layers" => check_layers(),
        "openapi" => generate_openapi(),
        "db-reset" => db_reset(),
        other => {
            eprintln!(
                "unknown xtask command: {other:?}\navailable commands: check-layers, openapi, db-reset"
            );
            2
        }
    };
    std::process::exit(exit);
}

/// The workspace root, derived from this crate's manifest directory at
/// compile time so the command works regardless of the caller's cwd.
fn repo_root() -> PathBuf {
    // SAFETY: xtask is always a member of the kudicall-backend workspace, one
    // directory below the repo root — CARGO_MANIFEST_DIR always has a parent.
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .expect("xtask's manifest dir has a workspace-root parent")
        .to_path_buf()
}

/// Regenerate both committed OpenAPI documents from the live `#[derive(OpenApi)]`
/// definitions. A handler present in a route but missing from a `paths(...)`
/// list, or a tag missing from `tags.rs`, fails to compile before this ever runs
/// — this command only serialises what already built.
fn generate_openapi() -> i32 {
    use utoipa::OpenApi;

    let out_dir = repo_root().join("docs").join("openapi");
    if let Err(e) = fs::create_dir_all(&out_dir) {
        eprintln!("could not create {}: {e}", out_dir.display());
        return 2;
    }

    let docs: [(&str, Result<String, serde_json::Error>); 2] = [
        (
            "user.json",
            kudicall_api::UserApiDoc::openapi().to_pretty_json(),
        ),
        (
            "admin.json",
            kudicall_api::AdminApiDoc::openapi().to_pretty_json(),
        ),
    ];

    let mut failures = 0;
    for (file_name, json) in docs {
        let path = out_dir.join(file_name);
        match json {
            Ok(json) => {
                if let Err(e) = fs::write(&path, json) {
                    eprintln!("could not write {}: {e}", path.display());
                    failures += 1;
                } else {
                    println!("wrote {}", path.display());
                }
            }
            Err(e) => {
                eprintln!("could not serialise {file_name}: {e}");
                failures += 1;
            }
        }
    }

    if failures == 0 {
        0
    } else {
        2
    }
}

/// Drop, recreate, and re-migrate the local dev database. Shells out to
/// `sqlx-cli` (already a local dev dependency) rather than linking sqlx's
/// `migrate` feature into this binary. DATABASE_URL is read by `sqlx-cli`
/// itself (env or `.env`); this command does not read or log it.
fn db_reset() -> i32 {
    let migrations = repo_root().join("migrations");
    let migrations = match migrations.to_str() {
        Some(s) => s,
        None => {
            eprintln!(
                "migrations path is not valid UTF-8: {}",
                migrations.display()
            );
            return 2;
        }
    };

    let steps: [&[&str]; 3] = [
        &["database", "drop", "-y"],
        &["database", "create"],
        &["migrate", "run", "--source", migrations],
    ];

    for args in steps {
        match Command::new("sqlx").args(args).status() {
            Ok(status) if status.success() => {}
            Ok(status) => {
                eprintln!("sqlx {} failed: {status}", args.join(" "));
                return status.code().unwrap_or(1);
            }
            Err(e) => {
                eprintln!(
                    "could not run sqlx {}: {e} (is sqlx-cli installed?)",
                    args.join(" ")
                );
                return 2;
            }
        }
    }

    println!("db-reset: OK — database dropped, recreated, and migrated");
    0
}

/// Forbidden dependency names per crate. An entry `"actix"`
/// matches any crate whose name starts with `actix`.
fn rules() -> Vec<(&'static str, Vec<&'static str>)> {
    vec![
        (
            "kudicall-common",
            vec![
                "kudicall-domain",
                "kudicall-app",
                "kudicall-infra",
                "kudicall-api",
                "kudicall-server",
            ],
        ),
        (
            "kudicall-domain",
            vec![
                "kudicall-app",
                "kudicall-infra",
                "kudicall-api",
                "kudicall-server",
                "sqlx",
                "reqwest",
                "redis",
                "actix",
            ],
        ),
        (
            "kudicall-app",
            vec![
                "kudicall-infra",
                "kudicall-api",
                "kudicall-server",
                "sqlx",
                "actix",
            ],
        ),
        (
            "kudicall-infra",
            vec!["kudicall-app", "kudicall-api", "kudicall-server"],
        ),
        ("kudicall-api", vec!["kudicall-infra", "kudicall-server"]),
    ]
}

/// Runs `cargo metadata`, computes each crate's transitive dependency name set,
/// and reports any that violate the layering rules. Returns a process exit code.
fn check_layers() -> i32 {
    let cargo = std::env::var("CARGO").unwrap_or_else(|_| "cargo".to_string());
    let output = match Command::new(cargo)
        .args(["metadata", "--format-version", "1"])
        .output()
    {
        Ok(o) if o.status.success() => o,
        Ok(o) => {
            eprintln!(
                "cargo metadata failed:\n{}",
                String::from_utf8_lossy(&o.stderr)
            );
            return 2;
        }
        Err(e) => {
            eprintln!("could not run cargo metadata: {e}");
            return 2;
        }
    };

    let meta: serde_json::Value = match serde_json::from_slice(&output.stdout) {
        Ok(v) => v,
        Err(e) => {
            eprintln!("could not parse cargo metadata: {e}");
            return 2;
        }
    };

    // package id -> package name
    let mut name_of: BTreeMap<String, String> = BTreeMap::new();
    for pkg in meta["packages"].as_array().into_iter().flatten() {
        if let (Some(id), Some(name)) = (pkg["id"].as_str(), pkg["name"].as_str()) {
            name_of.insert(id.to_string(), name.to_string());
        }
    }

    // package id -> resolved dependency ids
    let mut deps_of: BTreeMap<String, Vec<String>> = BTreeMap::new();
    for node in meta["resolve"]["nodes"].as_array().into_iter().flatten() {
        if let Some(id) = node["id"].as_str() {
            let deps = node["dependencies"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(|d| d.as_str().map(str::to_string))
                .collect();
            deps_of.insert(id.to_string(), deps);
        }
    }

    // crate name -> package id
    let id_of: BTreeMap<&str, &str> = name_of
        .iter()
        .map(|(id, name)| (name.as_str(), id.as_str()))
        .collect();

    let mut violations = 0usize;
    for (crate_name, forbidden) in rules() {
        let Some(&root_id) = id_of.get(crate_name) else {
            eprintln!("warning: crate {crate_name} not found in metadata");
            continue;
        };

        // transitive closure of dependency names
        let mut seen: BTreeSet<String> = BTreeSet::new();
        let mut stack = vec![root_id.to_string()];
        while let Some(id) = stack.pop() {
            for dep in deps_of.get(&id).into_iter().flatten() {
                if seen.insert(dep.clone()) {
                    stack.push(dep.clone());
                }
            }
        }
        let dep_names: BTreeSet<&str> = seen
            .iter()
            .filter_map(|id| name_of.get(id).map(String::as_str))
            .collect();

        for banned in &forbidden {
            let hit: Option<&str> = if *banned == "actix" {
                dep_names.iter().copied().find(|n| n.starts_with("actix"))
            } else if dep_names.contains(*banned) {
                Some(*banned)
            } else {
                None
            };
            if let Some(found) = hit {
                eprintln!("LAYER VIOLATION: {crate_name} must not depend on {found}");
                violations += 1;
            }
        }
    }

    if violations == 0 {
        println!("check-layers: OK — all crate boundaries hold");
        0
    } else {
        eprintln!("check-layers: {violations} violation(s) found");
        1
    }
}
