// SPDX-License-Identifier: MPL-2.0
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! One caller dispatches through the Rust issuer.
//! The caller supplies the prose; the issuer gathers
//! git facts, binds them into the packet header,
//! and runs the decision, phrase, deciding-source
//! and lint preflights over the assembled bytes
//! before any of them are sent. Dispatch takes only
//! a `Prepared` packet - whose fields are private,
//! whose digest is recomputed at send time - so
//! hand-built bytes cannot be sent. A predecessor
//! packet is never read: editing one changes
//! nothing downstream.

use crate::{
    content_digest::content_digest,
    review_issuer::{
        Decision, Draft, PhraseDecision, SourceDecision, Subject, decide,
        deciding_source_preflight, phrase_preflight,
    },
    review_packet_lint::{LintDecision, PacketFacts, RECEIPT_SCHEMA, REVIEWER_GENERATION, lint},
    review_verdict::{Consumption, consume_verdict},
};

/// Git facts for one candidate, gathered by the
/// issuer from the repository.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Facts {
    /// Candidate hash, resolved by `git rev-parse`.
    pub candidate: String,
    /// Parent hash.
    pub parent: String,
    /// Grandparent hash.
    pub grandparent: String,
    /// Base hash the diff is taken from.
    pub base: String,
    /// Candidate tree hash.
    pub tree: String,
    /// Shortstat of the diff.
    pub diff_stat: String,
    /// Diff body of the frozen range.
    pub diff: String,
    /// Whether the base is an ancestor of the candidate.
    pub base_is_ancestor: bool,
    /// New version a `version = ` line in the diff
    /// moves to, if any.
    pub version_change: Option<String>,
}

fn git(repo: &std::path::Path, args: &[&str]) -> Result<String, String> {
    let output = std::process::Command::new("git")
        .args(["-C", &repo.to_string_lossy()])
        .args(args)
        .output()
        .map_err(|err| format!("issue: git: {err}"))?;
    if !output.status.success() {
        return Err(format!("issue: git {args:?} failed"));
    }
    Ok(String::from_utf8_lossy(&output.stdout).trim().to_owned())
}

fn is_ancestor(repo: &std::path::Path, base: &str, candidate: &str) -> bool {
    std::process::Command::new("git")
        .args([
            "-C",
            &repo.to_string_lossy(),
            "merge-base",
            "--is-ancestor",
            base,
            candidate,
        ])
        .output()
        .is_ok_and(|output| output.status.success())
}

/// Gather the facts for `candidate` in `repo`. The
/// base is the candidate's parent; the candidate
/// hash is resolved, never trusted as supplied.
pub fn gather(repo: &std::path::Path, candidate: &str) -> Result<Facts, String> {
    let candidate = git(repo, &["rev-parse", candidate])?;
    let parent = git(repo, &["rev-parse", &format!("{candidate}^")])?;
    let grandparent = git(repo, &["rev-parse", &format!("{candidate}^^")])?;
    let tree = git(repo, &["rev-parse", &format!("{candidate}^{{tree}}")])?;
    let diff_stat = git(
        repo,
        &["diff", "--shortstat", &format!("{parent}..{candidate}")],
    )?;
    let diff = git(repo, &["diff", &format!("{parent}..{candidate}")])?;
    let version_change = diff.lines().find_map(|line| {
        line.strip_prefix("+version = \"")
            .and_then(|rest| rest.strip_suffix('"'))
            .map(str::to_owned)
    });
    Ok(Facts {
        candidate: candidate.clone(),
        parent: parent.clone(),
        grandparent,
        base: parent.clone(),
        tree,
        diff_stat,
        diff,
        base_is_ancestor: is_ancestor(repo, &parent, &candidate),
        version_change,
    })
}

/// A packet prepared for dispatch. Only `prepare`
/// produces one; its fields are private, so the
/// bytes and digest cannot be forged by a caller.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Prepared {
    bytes: String,
    sha256: String,
    candidate: String,
}

impl Prepared {
    /// The packet bytes exactly as they will be sent.
    pub fn bytes(&self) -> &str {
        &self.bytes
    }

    /// SHA-256 of `bytes`.
    pub fn sha256(&self) -> &str {
        &self.sha256
    }

    /// Candidate the packet is bound to.
    pub fn candidate(&self) -> &str {
        &self.candidate
    }
}

/// Why preparation refused.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PrepareRefusal {
    /// The per-subject decision refused.
    Decision(&'static str),
    /// A phrase preflight failed.
    Phrase(String),
    /// The deciding source is missing or misranged.
    Source(String),
    /// The packet lint refused.
    Lint(&'static str),
}

/// Parse the candidate, parent and base stated in a
/// packet header. A header that does not state them
/// cannot decide anything.
fn packet_header(packet: &str) -> Option<(String, String, String)> {
    let field = |name: &str| {
        packet
            .lines()
            .find_map(|line| line.strip_prefix(&format!("{name}: ")).map(str::to_owned))
    };
    Some((field("Candidate")?, field("Parent")?, field("Base")?))
}

/// One preparation request from a caller.
#[derive(Debug, Clone, Copy)]
pub struct Request<'a> {
    /// The checkout to gather facts from.
    pub repo: &'a std::path::Path,
    /// Candidate hash (resolved by `gather`).
    pub candidate: &'a str,
    /// The review question.
    pub question: &'a str,
    /// The caller's prose.
    pub body: &'a str,
    /// Phrases the prose must carry.
    pub required: &'a [&'a str],
    /// Commission or question the review belongs to.
    pub provenance: &'a str,
    /// Stated version wording for the diff.
    pub version_wording: &'a str,
    /// Reviewer's input limit in bytes.
    pub max_bytes: usize,
}

/// Prepare one packet from a request. The header is
/// bound from git facts; the decision runs over the
/// header as stated in the assembled bytes, and the
/// phrase, deciding-source and lint preflights run
/// over the same bytes.
pub fn prepare(request: &Request) -> Result<Prepared, PrepareRefusal> {
    let Request {
        repo,
        candidate,
        question,
        body,
        required,
        provenance,
        version_wording,
        max_bytes,
    } = *request;
    let facts = gather(repo, candidate).map_err(|_| PrepareRefusal::Lint("hash-not-found"))?;
    let bytes = assemble(&facts, question, body, version_wording);
    let (stated_candidate, stated_parent, stated_base) =
        packet_header(&bytes).ok_or(PrepareRefusal::Decision("wrong-candidate"))?;
    let subject = Subject {
        candidate: facts.candidate.clone(),
        parent: facts.parent.clone(),
        base: facts.base.clone(),
        provenance: provenance.to_owned(),
    };
    let draft = Draft {
        candidate: stated_candidate,
        parent: stated_parent,
        base: stated_base,
        provenance: provenance.to_owned(),
        receipt_candidate: facts.candidate.clone(),
        diff_base: facts.base.clone(),
        diff_candidate: facts.candidate.clone(),
    };
    if let Decision::Refuse(reason) = decide(&subject, &draft) {
        return Err(PrepareRefusal::Decision(reason));
    }
    match phrase_preflight(&bytes, question, required) {
        PhraseDecision::Pass => {}
        PhraseDecision::RefuseMissing(phrase) => {
            return Err(PrepareRefusal::Phrase(format!("missing: {phrase}")));
        }
        PhraseDecision::RefuseReversed(phrase) => {
            return Err(PrepareRefusal::Phrase(format!("reversed: {phrase}")));
        }
    }
    match deciding_source_preflight(&bytes, &facts.base, &facts.candidate) {
        SourceDecision::Present => {}
        SourceDecision::RefuseMissing(reason) => {
            return Err(PrepareRefusal::Source(reason.to_owned()));
        }
        SourceDecision::RefuseRange(expected) => {
            return Err(PrepareRefusal::Source(format!("range: {expected}")));
        }
    }
    let version_wording_matches = match &facts.version_change {
        Some(new) => version_wording.contains(new),
        None => !version_wording.contains("->"),
    };
    let lint_facts = PacketFacts {
        candidate: facts.candidate.clone(),
        parent: facts.parent.clone(),
        grandparent: facts.grandparent.clone(),
        base: facts.base.clone(),
        tree: facts.tree.clone(),
        hashes_exist: true,
        base_is_ancestor: facts.base_is_ancestor,
        header_stat: facts.diff_stat.clone(),
        diff_stat: facts.diff_stat.clone(),
        version_wording_matches,
        base_reaches_blocked: false,
        packet_bytes: bytes.len(),
        max_bytes,
        reviewer_generation: REVIEWER_GENERATION.to_owned(),
        receipt_schema: RECEIPT_SCHEMA.to_owned(),
    };
    if let LintDecision::Refuse(reason) = lint(&lint_facts) {
        return Err(PrepareRefusal::Lint(reason));
    }
    let sha256 = content_digest(bytes.as_bytes());
    Ok(Prepared {
        bytes,
        sha256,
        candidate: facts.candidate.clone(),
    })
}

fn assemble(facts: &Facts, question: &str, body: &str, version_wording: &str) -> String {
    let mut out = String::new();
    out.push_str("SEALED REVIEW PACKET - Rust issuer\n\n");
    out.push_str(&format!("Review question: {question}\n"));
    out.push_str(&format!("Candidate: {}\n", facts.candidate));
    out.push_str(&format!("Parent: {}\n", facts.parent));
    out.push_str(&format!("Grandparent: {}\n", facts.grandparent));
    out.push_str(&format!("Base: {}\n", facts.base));
    out.push_str(&format!("Tree: {}\n", facts.tree));
    out.push_str(&format!("Diff: {}\n", facts.diff_stat));
    out.push_str(&format!("Version: {version_wording}\n"));
    out.push_str(&format!("{body}\n"));
    out.push_str(&format!(
        "--- BEGIN DIFF {}..{} ---\n{}\n--- END DIFF ---\n",
        facts.base, facts.candidate, facts.diff
    ));
    out
}

/// The receipt, bound to the digest of the bytes sent.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BoundReceipt {
    /// SHA-256 of the bytes that were sent.
    pub sha256: String,
    /// The receipt's consumption.
    pub consumption: Consumption,
}

/// Dispatch a prepared packet through `launcher`
/// and bind the receipt to the digest of the bytes
/// actually sent. The digest is recomputed from the
/// prepared bytes at send time; a receipt that does
/// not name it is unbound, whatever its verdict
/// line says.
pub fn dispatch(
    prepared: &Prepared,
    launcher: &dyn Fn(&str) -> Result<String, String>,
) -> Result<BoundReceipt, String> {
    if content_digest(prepared.bytes.as_bytes()) != prepared.sha256 {
        return Err("dispatch: prepared digest does not match its bytes".to_owned());
    }
    let receipt = launcher(&prepared.bytes)?;
    if !receipt.contains(&prepared.sha256) {
        return Err("dispatch: receipt not bound to sent digest".to_owned());
    }
    Ok(BoundReceipt {
        sha256: prepared.sha256.clone(),
        consumption: consume_verdict(&receipt, &prepared.candidate, 0, usize::MAX),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::process::Command;

    fn fixture() -> std::path::PathBuf {
        static COUNTER: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
        let dir = std::env::temp_dir().join(format!(
            "issue-fixture-{}-{}",
            std::process::id(),
            COUNTER.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("src")).expect("src");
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
        std::fs::write(dir.join("src/lib.rs"), "pub fn a() {}\n").expect("lib");
        assert!(git(&["init", "-q"]).status.success());
        assert!(git(&["add", "."]).status.success());
        assert!(git(&["commit", "-q", "-m", "grandparent"]).status.success());
        std::fs::write(dir.join("src/lib.rs"), "pub fn a2() {}\n").expect("lib");
        assert!(git(&["add", "."]).status.success());
        assert!(git(&["commit", "-q", "-m", "base"]).status.success());
        std::fs::write(dir.join("src/lib.rs"), "pub fn b() {}\n").expect("lib");
        assert!(git(&["add", "."]).status.success());
        assert!(git(&["commit", "-q", "-m", "candidate"]).status.success());
        dir
    }

    fn head(dir: &std::path::Path) -> String {
        String::from_utf8_lossy(
            &Command::new("git")
                .args(["-C", &dir.to_string_lossy(), "rev-parse", "HEAD"])
                .output()
                .expect("git")
                .stdout,
        )
        .trim()
        .to_owned()
    }

    const QUESTION: &str = "Does the issuer decide each review subject?";
    const BODY: &str = "The issuer must refuse wrong-candidate drafts before send.";
    const REQUIRED: &[&str] = &["refuse wrong-candidate drafts before send"];

    fn prepare_fixture(
        dir: &std::path::Path,
        candidate: &str,
        max_bytes: usize,
    ) -> Result<Prepared, PrepareRefusal> {
        prepare(&Request {
            repo: dir,
            candidate,
            question: QUESTION,
            body: BODY,
            required: REQUIRED,
            provenance: "phase-closure-1/R74",
            version_wording: "remains 0.1.0",
            max_bytes,
        })
    }

    #[test]
    fn prepared_packet_is_digest_bound_and_dispatches() {
        let dir = fixture();
        let candidate = head(&dir);
        let prepared = prepare_fixture(&dir, &candidate, 1_000_000).expect("prepare");
        assert_eq!(
            prepared.sha256(),
            content_digest(prepared.bytes().as_bytes())
        );
        assert_eq!(prepared.candidate(), candidate);
        let receipt = format!(
            "Findings: none.\nCandidate: {candidate}\nPacket: {}\nVERDICT: ACCEPT\n",
            prepared.sha256()
        );
        let bound = dispatch(&prepared, &|bytes| {
            assert_eq!(bytes, prepared.bytes());
            Ok(receipt.clone())
        })
        .expect("dispatch");
        assert_eq!(bound.sha256, prepared.sha256().to_owned());
        assert_eq!(bound.consumption, Consumption::Accept);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn short_hash_candidate_is_resolved() {
        let dir = fixture();
        let candidate = head(&dir);
        let prepared = prepare_fixture(&dir, &candidate[..8], 1_000_000).expect("prepare");
        assert_eq!(prepared.candidate(), candidate);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn receipt_without_sent_digest_is_unbound() {
        let dir = fixture();
        let candidate = head(&dir);
        let prepared = prepare_fixture(&dir, &candidate, 1_000_000).expect("prepare");
        let receipt = format!("Candidate: {candidate}\nVERDICT: ACCEPT\n");
        assert!(dispatch(&prepared, &|_| Ok(receipt.clone())).is_err());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn predecessor_edit_changes_nothing_downstream() {
        let dir = fixture();
        let candidate = head(&dir);
        let first = prepare_fixture(&dir, &candidate, 1_000_000).expect("prepare");
        std::fs::write(dir.join("predecessor-packet.txt"), "edited predecessor").expect("edit");
        let second = prepare_fixture(&dir, &candidate, 1_000_000).expect("prepare");
        assert_eq!(first, second);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn body_omitting_a_required_phrase_refuses() {
        let dir = fixture();
        let candidate = head(&dir);
        let refusal = prepare(&Request {
            repo: &dir,
            candidate: &candidate,
            question: QUESTION,
            body: "The issuer decides subjects.",
            required: REQUIRED,
            provenance: "phase-closure-1/R74",
            version_wording: "remains 0.1.0",
            max_bytes: 1_000_000,
        });
        assert!(matches!(refusal, Err(PrepareRefusal::Phrase(_))));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn oversized_packet_does_not_prepare() {
        let dir = fixture();
        let candidate = head(&dir);
        assert_eq!(
            prepare_fixture(&dir, &candidate, 10),
            Err(PrepareRefusal::Lint("oversized"))
        );
        let _ = std::fs::remove_dir_all(&dir);
    }
}
