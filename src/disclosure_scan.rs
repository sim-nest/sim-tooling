// SPDX-License-Identifier: MPL-2.0
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! Disclosure closes at the writer. Pre-commit,
//! pre-push and package-assembly scans refuse
//! reachable blocked blobs: reachability is
//! computed from every parent, not only the tip,
//! and a base that reaches a blocked blob is
//! ineligible even when the tip itself is clean.
//! The scan decides from supplied facts - the
//! blocked-set registry and the reachable blob
//! sets - never from git itself.

use std::collections::HashSet;

/// The scan's decision over one outward object.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ScanDecision {
    /// No reachable blocked blob.
    Clean,
    /// Reachable blocked blobs; the scan refuses.
    Refuse(Vec<String>),
}

/// Scan one outward object. `reachable` is the set
/// of blobs reachable from the object; any member
/// of the blocked set refuses.
pub fn scan(reachable: &[String], blocked: &HashSet<String>) -> ScanDecision {
    let mut hits: Vec<String> = reachable
        .iter()
        .filter(|blob| blocked.contains(*blob))
        .cloned()
        .collect();
    hits.sort();
    hits.dedup();
    if hits.is_empty() {
        ScanDecision::Clean
    } else {
        ScanDecision::Refuse(hits)
    }
}

/// Scan a commit from all of its parents. A tainted
/// second parent refuses even under a clean tip.
pub fn scan_commit(parents: &[Vec<String>], blocked: &HashSet<String>) -> ScanDecision {
    let mut all: Vec<String> = Vec::new();
    for parent_reachable in parents {
        all.extend(parent_reachable.iter().cloned());
    }
    scan(&all, blocked)
}

/// Whether a base is eligible for an outward
/// effect. A base reaching a blocked blob is a
/// refusal regardless of the tip's cleanliness.
pub fn base_eligible(base_reaches_blocked: bool) -> bool {
    !base_reaches_blocked
}

#[cfg(test)]
mod tests {
    use super::*;

    fn blocked() -> HashSet<String> {
        HashSet::from(["blocked-1".to_owned(), "blocked-2".to_owned()])
    }

    #[test]
    fn clean_control_starts_exactly_once() {
        let reachable = vec!["clean-1".to_owned(), "clean-2".to_owned()];
        assert_eq!(scan(&reachable, &blocked()), ScanDecision::Clean);
    }

    #[test]
    fn reachable_blocked_blob_refuses() {
        let reachable = vec!["clean-1".to_owned(), "blocked-1".to_owned()];
        assert_eq!(
            scan(&reachable, &blocked()),
            ScanDecision::Refuse(vec!["blocked-1".to_owned()])
        );
    }

    #[test]
    fn tainted_second_parent_refuses_under_clean_tip() {
        let parents = vec![vec!["clean-1".to_owned()], vec!["blocked-2".to_owned()]];
        assert_eq!(
            scan_commit(&parents, &blocked()),
            ScanDecision::Refuse(vec!["blocked-2".to_owned()])
        );
    }

    #[test]
    fn base_reaching_blocked_is_ineligible() {
        assert!(!base_eligible(true));
        assert!(base_eligible(false));
    }
}
