// SPDX-License-Identifier: MPL-2.0
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! Per-subject decision for the review issuer.
//!
//! The issuer decides each review subject separately. A draft is
//! issued only when every binding on it - candidate, parent,
//! provenance, owner receipt and repair diff - names the same
//! subject the issuer was asked to decide for. A draft whose
//! candidate is not that subject is refused before it can be
//! sent, however well-formed the rest of it is.

/// The subject the issuer was asked to decide for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Subject {
    /// The candidate hash the subject names.
    pub candidate: String,
    /// The parent hash of the candidate.
    pub parent: String,
    /// The base hash the diff is taken from.
    pub base: String,
    /// The commission or question the review belongs to.
    pub provenance: String,
}

/// One draft packet for a review, as assembled from git facts.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Draft {
    /// Candidate the draft packet claims.
    pub candidate: String,
    /// Parent the draft claims for that candidate.
    pub parent: String,
    /// Base the draft claims the diff is taken from.
    pub base: String,
    /// Commission or question the draft claims.
    pub provenance: String,
    /// Candidate the owner receipt is bound to.
    pub receipt_candidate: String,
    /// Base of the diff range the packet carries.
    pub diff_base: String,
    /// Candidate of the diff range the packet carries.
    pub diff_candidate: String,
}

/// The issuer's decision on one draft.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Decision {
    /// The draft may be sent for this subject.
    Issue,
    /// The draft is refused before send; names the binding.
    Refuse(&'static str),
}

/// Decide one draft against one subject. Refusals name the
/// binding that does not match; the first mismatch wins.
pub fn decide(subject: &Subject, draft: &Draft) -> Decision {
    if draft.candidate != subject.candidate {
        return Decision::Refuse("wrong-candidate");
    }
    if draft.parent != subject.parent {
        return Decision::Refuse("parent-mismatch");
    }
    if draft.base != subject.base {
        return Decision::Refuse("base-mismatch");
    }
    if draft.provenance != subject.provenance {
        return Decision::Refuse("provenance-mismatch");
    }
    if draft.receipt_candidate != draft.candidate {
        return Decision::Refuse("receipt-mismatch");
    }
    if draft.diff_base != subject.base || draft.diff_candidate != draft.candidate {
        return Decision::Refuse("diff-mismatch");
    }
    Decision::Issue
}

#[cfg(test)]
mod tests {
    use super::*;

    fn subject() -> Subject {
        Subject {
            candidate: "c421b442".to_owned(),
            parent: "eaedecad".to_owned(),
            base: "eaedecad".to_owned(),
            provenance: "phase-closure-1/R63".to_owned(),
        }
    }

    fn draft_for(subject: &Subject) -> Draft {
        Draft {
            candidate: subject.candidate.clone(),
            parent: subject.parent.clone(),
            base: subject.base.clone(),
            provenance: subject.provenance.clone(),
            receipt_candidate: subject.candidate.clone(),
            diff_base: subject.base.clone(),
            diff_candidate: subject.candidate.clone(),
        }
    }

    #[test]
    fn correctly_scoped_packet_is_issued() {
        let subject = subject();
        assert_eq!(decide(&subject, &draft_for(&subject)), Decision::Issue);
    }

    #[test]
    fn wrong_candidate_draft_is_refused_before_send() {
        let subject = subject();
        let mut draft = draft_for(&subject);
        // Every binding except the candidate is sound, and the
        // receipt and diff follow the wrong candidate: the
        // draft is still refused, on the candidate itself.
        draft.candidate = "0d4e09b8".to_owned();
        draft.receipt_candidate = "0d4e09b8".to_owned();
        draft.diff_candidate = "0d4e09b8".to_owned();
        assert_eq!(
            decide(&subject, &draft),
            Decision::Refuse("wrong-candidate")
        );
    }

    type Case = (fn(&mut Draft), &'static str);

    #[test]
    fn each_binding_refuses_with_its_own_reason() {
        let subject = subject();
        let cases: [Case; 5] = [
            (|d| d.parent = "ffffffff".to_owned(), "parent-mismatch"),
            (|d| d.base = "ffffffff".to_owned(), "base-mismatch"),
            (
                |d| d.provenance = "phase-closure-1/R62".to_owned(),
                "provenance-mismatch",
            ),
            (
                |d| d.receipt_candidate = "ffffffff".to_owned(),
                "receipt-mismatch",
            ),
            (|d| d.diff_base = "ffffffff".to_owned(), "diff-mismatch"),
        ];
        for (mutate, reason) in cases {
            let mut draft = draft_for(&subject);
            mutate(&mut draft);
            assert_eq!(
                decide(&subject, &draft),
                Decision::Refuse(reason),
                "{reason}"
            );
        }
    }

    #[test]
    fn decision_is_per_subject() {
        let first = subject();
        let mut second = subject();
        second.candidate = "0d4e09b8".to_owned();
        second.parent = "d2dec687".to_owned();
        second.base = "d2dec687".to_owned();
        // A draft assembled for the first subject is refused
        // for the second, and the second's own draft issues.
        assert_eq!(
            decide(&second, &draft_for(&first)),
            Decision::Refuse("wrong-candidate")
        );
        assert_eq!(decide(&second, &draft_for(&second)), Decision::Issue);
    }
}
