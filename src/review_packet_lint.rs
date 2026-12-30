// SPDX-License-Identifier: MPL-2.0
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! Packet lint at dispatch. The lint decides from
//! git facts alone - supplied by the caller, never
//! read here - whether a packet may be dispatched.
//! It refuses unless every stated hash exists, the
//! base is an ancestor of the candidate, the packet
//! header's diff wording matches the actual diff,
//! the base clears the blocked-blob set, and the
//! packet fits the reviewer's input limit. One
//! reviewer generation and one receipt schema are
//! pinned by the run; a launch that ends without a
//! receipt ends with an `ABANDONED` marker.

/// Git facts about one packet, as gathered by the
/// caller from the repository.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PacketFacts {
    /// Candidate hash the packet claims.
    pub candidate: String,
    /// Parent hash the packet claims.
    pub parent: String,
    /// Grandparent hash the packet claims.
    pub grandparent: String,
    /// Base hash the diff is taken from.
    pub base: String,
    /// Candidate tree hash the packet claims.
    pub tree: String,
    /// Whether each stated hash resolves in the repo.
    pub hashes_exist: bool,
    /// Whether the base is an ancestor of the candidate.
    pub base_is_ancestor: bool,
    /// Diff stat as stated in the packet header.
    pub header_stat: String,
    /// Diff stat as computed from the actual diff.
    pub diff_stat: String,
    /// Whether the packet's version wording matches
    /// what the diff actually changes.
    pub version_wording_matches: bool,
    /// Whether the base reaches a blocked blob.
    pub base_reaches_blocked: bool,
    /// Packet size in bytes.
    pub packet_bytes: usize,
    /// Reviewer's actual input limit in bytes.
    pub max_bytes: usize,
    /// Reviewer generation the packet is issued for.
    pub reviewer_generation: String,
    /// Receipt schema the packet is issued under.
    pub receipt_schema: String,
}

/// The reviewer generation the run pins.
pub const REVIEWER_GENERATION: &str = "unsloth-ru/reviewer-xhigh";
/// The receipt schema the run pins.
pub const RECEIPT_SCHEMA: &str = "sealed-review-receipt-v1";

/// The lint's decision at dispatch.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LintDecision {
    /// The packet may be dispatched.
    Pass,
    /// The packet is refused; names the failed check.
    Refuse(&'static str),
}

/// Lint one packet from its git facts. Checks run
/// in dispatch order; the first refusal wins.
pub fn lint(facts: &PacketFacts) -> LintDecision {
    if !facts.hashes_exist {
        return LintDecision::Refuse("hash-not-found");
    }
    if !facts.base_is_ancestor {
        return LintDecision::Refuse("base-not-ancestor");
    }
    if facts.header_stat != facts.diff_stat {
        return LintDecision::Refuse("wording-mismatch");
    }
    if !facts.version_wording_matches {
        return LintDecision::Refuse("version-wording");
    }
    if facts.base_reaches_blocked {
        return LintDecision::Refuse("blocked-blob");
    }
    if facts.packet_bytes > facts.max_bytes {
        return LintDecision::Refuse("oversized");
    }
    if facts.reviewer_generation != REVIEWER_GENERATION {
        return LintDecision::Refuse("reviewer-generation");
    }
    if facts.receipt_schema != RECEIPT_SCHEMA {
        return LintDecision::Refuse("receipt-schema");
    }
    LintDecision::Pass
}

/// The marker a launch ends with when it produces no
/// receipt.
pub fn abandoned(reason: &str) -> String {
    format!("ABANDONED {reason}")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn dispatched_packet() -> PacketFacts {
        // The first dispatched packet under this lint:
        // the R67 candidate's facts.
        PacketFacts {
            candidate: "b41f650261e0bc0bf9629448f6e45049900f0ae2".to_owned(),
            parent: "b95b194940cda461e2800fe69e2b74808ee4866c".to_owned(),
            grandparent: "d37ffd7d120378e6ad679b727439af4315c7099a".to_owned(),
            base: "b95b194940cda461e2800fe69e2b74808ee4866c".to_owned(),
            tree: "466ce7c79706b3c375607b35d9432d85ff1cce39".to_owned(),
            hashes_exist: true,
            base_is_ancestor: true,
            header_stat: "3 files, 339 insertions, 180 deletions".to_owned(),
            diff_stat: "3 files, 339 insertions, 180 deletions".to_owned(),
            version_wording_matches: true,
            base_reaches_blocked: false,
            packet_bytes: 22_161,
            max_bytes: 1_000_000,
            reviewer_generation: REVIEWER_GENERATION.to_owned(),
            receipt_schema: RECEIPT_SCHEMA.to_owned(),
        }
    }

    #[test]
    fn first_dispatched_packet_passes_lint() {
        assert_eq!(lint(&dispatched_packet()), LintDecision::Pass);
    }

    #[test]
    fn each_failed_check_refuses_with_its_reason() {
        type Case = (fn(&mut PacketFacts), &'static str);
        let cases: [Case; 8] = [
            (|f| f.hashes_exist = false, "hash-not-found"),
            (|f| f.base_is_ancestor = false, "base-not-ancestor"),
            (
                |f| f.header_stat = "2 files, 339 insertions".to_owned(),
                "wording-mismatch",
            ),
            (|f| f.version_wording_matches = false, "version-wording"),
            (|f| f.base_reaches_blocked = true, "blocked-blob"),
            (|f| f.packet_bytes = f.max_bytes + 1, "oversized"),
            (
                |f| f.reviewer_generation = "unsloth-ru/worker".to_owned(),
                "reviewer-generation",
            ),
            (
                |f| f.receipt_schema = "receipt-v0".to_owned(),
                "receipt-schema",
            ),
        ];
        for (mutate, reason) in cases {
            let mut facts = dispatched_packet();
            mutate(&mut facts);
            assert_eq!(lint(&facts), LintDecision::Refuse(reason), "{reason}");
        }
    }

    #[test]
    fn launch_without_receipt_ends_abandoned() {
        assert_eq!(
            abandoned("reviewer unavailable"),
            "ABANDONED reviewer unavailable"
        );
    }
}
