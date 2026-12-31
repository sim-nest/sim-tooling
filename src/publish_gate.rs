// SPDX-License-Identifier: MPL-2.0
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! Publish gate at the merge bytes. Publish closes
//! only when the merge commit carries a review bound
//! to `diff(base..candidate)` and the candidate tree
//! identity, a disclosure, and an admission receipt,
//! with no open same-component pull request and the
//! trunk head unchanged since the check rollup. The
//! gate decides from supplied facts alone; gathering
//! them from git and the forge is the caller's work.

/// Facts about one publish attempt, as gathered by
/// the caller.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PublishFacts {
    /// The merge commit to publish.
    pub merge_commit: String,
    /// The candidate the merge carries.
    pub candidate: String,
    /// The candidate tree identity the review binds.
    pub tree: String,
    /// Whether a review is bound to
    /// `diff(base..candidate)` and the tree.
    pub review_bound: bool,
    /// Whether the disclosure is present.
    pub disclosure_present: bool,
    /// Whether an admission receipt is present.
    pub admission_present: bool,
    /// Whether a same-component pull request is open.
    pub open_same_component_pr: bool,
    /// Trunk head at the moment of publish.
    pub trunk_head: String,
    /// Trunk head at the check rollup.
    pub expected_trunk_head: String,
}

/// The gate's decision.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum GateDecision {
    /// The merge bytes may publish.
    Publish,
    /// Publish is refused; names the failed check.
    Refuse(&'static str),
}

/// Decide one publish attempt from its facts. Checks
/// run in publish order; the first refusal wins.
pub fn gate(facts: &PublishFacts) -> GateDecision {
    if !facts.review_bound {
        return GateDecision::Refuse("review-unbound");
    }
    if !facts.disclosure_present {
        return GateDecision::Refuse("no-disclosure");
    }
    if !facts.admission_present {
        return GateDecision::Refuse("no-admission");
    }
    if facts.open_same_component_pr {
        return GateDecision::Refuse("open-pr");
    }
    if facts.trunk_head != facts.expected_trunk_head {
        return GateDecision::Refuse("trunk-moved");
    }
    GateDecision::Publish
}

#[cfg(test)]
mod tests {
    use super::*;

    fn full_gate_receipt() -> PublishFacts {
        // The healthy control: every ground present.
        PublishFacts {
            merge_commit: "merge-0001".to_owned(),
            candidate: "7078c9234cc0ad9c034e48bb91a46c756f91a628".to_owned(),
            tree: "3ca33b36c58976c755a768313c6ea0157c726af8".to_owned(),
            review_bound: true,
            disclosure_present: true,
            admission_present: true,
            open_same_component_pr: false,
            trunk_head: "trunk-0001".to_owned(),
            expected_trunk_head: "trunk-0001".to_owned(),
        }
    }

    #[test]
    fn full_gate_receipt_publishes() {
        assert_eq!(gate(&full_gate_receipt()), GateDecision::Publish);
    }

    #[test]
    fn each_missing_ground_refuses_with_its_reason() {
        type Case = (fn(&mut PublishFacts), &'static str);
        let cases: [Case; 5] = [
            (|f| f.review_bound = false, "review-unbound"),
            (|f| f.disclosure_present = false, "no-disclosure"),
            (|f| f.admission_present = false, "no-admission"),
            (|f| f.open_same_component_pr = true, "open-pr"),
            (|f| f.trunk_head = "trunk-0002".to_owned(), "trunk-moved"),
        ];
        for (mutate, reason) in cases {
            let mut facts = full_gate_receipt();
            mutate(&mut facts);
            assert_eq!(gate(&facts), GateDecision::Refuse(reason), "{reason}");
        }
    }

    #[test]
    fn trunk_advancing_after_rollup_refuses() {
        // The checks rolled up against trunk-0001, but
        // the trunk has since advanced: the merge
        // bytes are no longer the checked bytes.
        let mut facts = full_gate_receipt();
        facts.trunk_head = "trunk-0002".to_owned();
        assert_eq!(gate(&facts), GateDecision::Refuse("trunk-moved"));
    }
}
