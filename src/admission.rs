// SPDX-License-Identifier: MPL-2.0
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! Admission for the owner run. The run starts only
//! on an admitted environment: the candidate's
//! expected footprint, directory modes, registry,
//! lock and contract currency are checked before
//! launch, and the admission receipt is bound to
//! the candidate. Stage exits are read from the
//! owner log, never from the launcher's own view.

/// Environment facts for one candidate, as gathered
/// by the caller before launch.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AdmissionFacts {
    /// The candidate the run would exercise.
    pub candidate: String,
    /// Whether the expected footprint is present.
    pub footprint_present: bool,
    /// Whether directory modes are as expected.
    pub modes_ok: bool,
    /// Whether the registry matches the candidate.
    pub registry_ok: bool,
    /// Whether the lock matches the candidate.
    pub lock_ok: bool,
    /// Whether the contract is current.
    pub contract_current: bool,
}

/// The admission decision, bound to the candidate.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Admission {
    /// Admitted; the receipt binds this candidate.
    Receipt(String),
    /// Refused; names the failed check.
    Refuse(&'static str),
}

/// Admit one environment for one candidate. Checks
/// run in launch order; the first refusal wins.
pub fn admit(facts: &AdmissionFacts) -> Admission {
    if !facts.footprint_present {
        return Admission::Refuse("footprint-missing");
    }
    if !facts.modes_ok {
        return Admission::Refuse("directory-mode");
    }
    if !facts.registry_ok {
        return Admission::Refuse("registry-mismatch");
    }
    if !facts.lock_ok {
        return Admission::Refuse("lock-mismatch");
    }
    if !facts.contract_current {
        return Admission::Refuse("contract-stale");
    }
    Admission::Receipt(facts.candidate.clone())
}

/// Read one stage's exit from the owner log, as
/// written by the stage itself. A stage absent from
/// the log has no exit to report.
pub fn stage_exit(owner_log: &str, stage: &str) -> Option<i32> {
    owner_log.lines().find_map(|line| {
        let rest = line.strip_prefix(&format!("STAGE {stage} exit="))?;
        rest.trim().parse::<i32>().ok()
    })
}

/// Gather admission facts for `repo` from the local
/// environment. Anything that cannot be verified
/// locally fails closed: the candidate comes from
/// `git rev-parse HEAD`, the footprint and lock from
/// the checkout, directory modes from metadata, and
/// the registry from `CARGO_HOME`. Contract currency
/// is an operator attestation (`--contract-current`)
/// because the contract check itself is a separate
/// owner run.
pub fn gather_facts(
    repo: &std::path::Path,
    contract_current: bool,
    expected_candidate: Option<&str>,
    cargo_home: Option<&std::path::Path>,
) -> Result<AdmissionFacts, String> {
    let output = std::process::Command::new("git")
        .args(["-C", &repo.to_string_lossy(), "rev-parse", "HEAD"])
        .output()
        .map_err(|err| format!("admit: git rev-parse: {err}"))?;
    if !output.status.success() {
        return Err("admit: repo has no HEAD".to_owned());
    }
    let candidate = String::from_utf8_lossy(&output.stdout).trim().to_owned();
    if let Some(expected) = expected_candidate
        && candidate != expected
    {
        return Err(format!(
            "admit: HEAD {candidate} is not expected candidate {expected}"
        ));
    }
    let non_empty = |path: &std::path::Path| {
        std::fs::metadata(path).is_ok_and(|meta| meta.is_file() && meta.len() > 0)
    };
    let not_world_writable = |path: &std::path::Path| {
        use std::os::unix::fs::PermissionsExt;
        std::fs::metadata(path).is_ok_and(|meta| meta.permissions().mode() & 0o002 == 0)
    };
    let cargo_home = cargo_home.map(std::path::Path::to_path_buf);
    let package_name = std::fs::read_to_string(repo.join("Cargo.toml"))
        .ok()
        .and_then(|toml| {
            toml.lines()
                .find(|line| line.trim_start().starts_with("name = "))
                .and_then(|line| line.split('"').nth(1).map(str::to_owned))
        });
    let lock_ok = package_name.is_some_and(|name| {
        std::fs::read_to_string(repo.join("Cargo.lock"))
            .is_ok_and(|lock| lock.contains(&format!("name = \"{name}\"")))
    });
    Ok(AdmissionFacts {
        candidate,
        footprint_present: non_empty(&repo.join("Cargo.toml"))
            && (repo.join("src/lib.rs").is_file() || repo.join("src/main.rs").is_file()),
        modes_ok: not_world_writable(repo),
        registry_ok: cargo_home.is_some_and(|home| {
            home.join("registry").join("index").is_dir()
                || home.join("registry").join("cache").is_dir()
        }),
        lock_ok,
        contract_current,
    })
}

/// Require an admitted environment for a launch.
/// `repo` is the launcher's checkout; `args` are the
/// launcher's own arguments, from which the
/// `--contract-current` attestation is read. Returns
/// the candidate-bound receipt, or refuses before
/// any work starts.
pub fn require_admitted(repo: &std::path::Path, args: &[String]) -> Result<String, String> {
    let contract_current = args.iter().any(|arg| arg == "--contract-current");
    let facts = gather_facts(
        repo,
        contract_current,
        None,
        std::env::var_os("CARGO_HOME")
            .map(std::path::PathBuf::from)
            .or_else(|| {
                std::env::var_os("HOME").map(|home| std::path::PathBuf::from(home).join(".cargo"))
            })
            .as_deref(),
    )?;
    match admit(&facts) {
        Admission::Receipt(candidate) => Ok(candidate),
        Admission::Refuse(reason) => Err(format!("admission refused: {reason}")),
    }
}

/// `admit [--repo <path>] [--contract-current]`: the
/// validation launcher's pre-launch gate. Prints the
/// candidate-bound receipt, or refuses before any run.
pub(crate) fn run(args: Vec<String>) -> Result<(), String> {
    let mut repo = std::path::PathBuf::from(".");
    let mut contract_current = false;
    let mut expected: Option<String> = None;
    let mut rest = args.iter().skip(2);
    while let Some(arg) = rest.next() {
        match arg.as_str() {
            "--repo" => {
                repo = std::path::PathBuf::from(
                    rest.next()
                        .ok_or_else(|| "admit: --repo needs a path".to_owned())?,
                );
            }
            "--expect" => {
                expected = Some(
                    rest.next()
                        .ok_or_else(|| "admit: --expect needs a candidate".to_owned())?
                        .clone(),
                );
            }
            "--contract-current" => contract_current = true,
            other => return Err(format!("admit: unknown argument {other}")),
        }
    }
    let facts = gather_facts(
        &repo,
        contract_current,
        expected.as_deref(),
        std::env::var_os("CARGO_HOME")
            .map(std::path::PathBuf::from)
            .or_else(|| {
                std::env::var_os("HOME").map(|home| std::path::PathBuf::from(home).join(".cargo"))
            })
            .as_deref(),
    )?;
    match admit(&facts) {
        Admission::Receipt(candidate) => {
            println!("ADMITTED {candidate}");
            Ok(())
        }
        Admission::Refuse(reason) => Err(format!("admit: refused: {reason}")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn admitted() -> AdmissionFacts {
        AdmissionFacts {
            candidate: "d1af1ac91d2d25dd9996c9b8c96810cef6455551".to_owned(),
            footprint_present: true,
            modes_ok: true,
            registry_ok: true,
            lock_ok: true,
            contract_current: true,
        }
    }

    #[test]
    fn fully_admitted_environment_gets_a_candidate_receipt() {
        assert_eq!(
            admit(&admitted()),
            Admission::Receipt("d1af1ac91d2d25dd9996c9b8c96810cef6455551".to_owned())
        );
    }

    #[test]
    fn each_failed_check_refuses_with_its_reason() {
        type Case = (fn(&mut AdmissionFacts), &'static str);
        let cases: [Case; 5] = [
            (|f| f.footprint_present = false, "footprint-missing"),
            (|f| f.modes_ok = false, "directory-mode"),
            (|f| f.registry_ok = false, "registry-mismatch"),
            (|f| f.lock_ok = false, "lock-mismatch"),
            (|f| f.contract_current = false, "contract-stale"),
        ];
        for (mutate, reason) in cases {
            let mut facts = admitted();
            mutate(&mut facts);
            assert_eq!(admit(&facts), Admission::Refuse(reason), "{reason}");
        }
    }

    #[test]
    fn stage_exits_are_read_from_the_owner_log() {
        let log = "STAGE fmt exit=0\nSTAGE suite exit=101\n";
        assert_eq!(stage_exit(log, "fmt"), Some(0));
        assert_eq!(stage_exit(log, "suite"), Some(101));
        assert_eq!(stage_exit(log, "clippy"), None);
    }

    #[test]
    fn first_failed_check_wins() {
        let mut facts = admitted();
        facts.modes_ok = false;
        facts.lock_ok = false;
        assert_eq!(admit(&facts), Admission::Refuse("directory-mode"));
    }

    #[test]
    fn malformed_stage_lines_are_not_exits() {
        let log = "STAGE suite exit=not-a-number\nSTAGE suite exit=7\n";
        assert_eq!(stage_exit(log, "suite"), Some(7));
    }

    #[test]
    fn gather_facts_reads_a_real_checkout() {
        use std::os::unix::fs::PermissionsExt;
        use std::process::Command;
        let dir = std::env::temp_dir().join(format!("admit-fixture-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("src")).expect("src");
        std::fs::write(dir.join("src/lib.rs"), "").expect("lib");
        std::fs::write(dir.join("Cargo.toml"), "[package]\nname = \"fixture\"\n").expect("toml");
        std::fs::write(dir.join("Cargo.lock"), "[[package]]\nname = \"fixture\"\n").expect("lock");
        let cargo_home = dir.join("cargo-home");
        std::fs::create_dir_all(cargo_home.join("registry/index")).expect("registry");
        let git = |args: &[&str]| {
            Command::new("git")
                .args(["-C", &dir.to_string_lossy()])
                .args(args)
                .env("GIT_AUTHOR_NAME", "fixture")
                .env("GIT_AUTHOR_EMAIL", "fixture@example.invalid")
                .env("GIT_COMMITTER_NAME", "fixture")
                .env("GIT_COMMITTER_EMAIL", "fixture@example.invalid")
                .output()
                .expect("git")
        };
        assert!(git(&["init", "-q"]).status.success());
        assert!(git(&["add", "."]).status.success());
        assert!(git(&["commit", "-q", "-m", "fixture"]).status.success());
        let head = String::from_utf8_lossy(&git(&["rev-parse", "HEAD"]).stdout)
            .trim()
            .to_owned();
        // cargo_home is passed explicitly, no env mutation.
        let facts = gather_facts(&dir, true, None, Some(&cargo_home)).expect("gather");
        assert_eq!(facts.candidate, head);
        assert!(facts.footprint_present && facts.modes_ok && facts.registry_ok && facts.lock_ok);
        assert_eq!(admit(&facts), Admission::Receipt(head.clone()));
        // The expected candidate binds: a wrong one
        // refuses before admission.
        assert!(
            gather_facts(
                &dir,
                true,
                Some("0000000000000000000000000000000000000000"),
                Some(&cargo_home)
            )
            .is_err()
        );
        // Without the contract attestation the same
        // checkout is refused, failing closed.
        let unattested = gather_facts(&dir, false, None, Some(&cargo_home)).expect("gather");
        assert_eq!(admit(&unattested), Admission::Refuse("contract-stale"));
        // A world-writable root is refused on modes.
        std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o777)).expect("mode");
        let writable = gather_facts(&dir, true, None, Some(&cargo_home)).expect("gather");
        assert_eq!(admit(&writable), Admission::Refuse("directory-mode"));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn require_admitted_refuses_before_any_launch() {
        // An empty directory has no HEAD: the launcher
        // refuses before reading or launching a request.
        let dir = std::env::temp_dir().join(format!("admit-empty-{}", std::process::id()));
        std::fs::create_dir_all(&dir).expect("dir");
        assert!(require_admitted(&dir, &["--contract-current".to_owned()]).is_err());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
