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

/// Collapse every run of whitespace to a single space, so a
/// harmless reflow - line breaks, indentation, double spaces -
/// cannot change what a phrase check sees.
fn normalize(text: &str) -> String {
    text.split_whitespace()
        .map(str::to_lowercase)
        .collect::<Vec<_>>()
        .join(" ")
}

/// The preflight decision on a packet's operative phrases.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PhraseDecision {
    /// The question and every required phrase survive.
    Pass,
    /// A required phrase is absent from the packet.
    RefuseMissing(String),
    /// A reversed form of a required phrase is present.
    RefuseReversed(String),
}

/// Polarity pairs a reversal swaps. A required phrase
/// containing the left form is reversed when the packet
/// carries the right form in its place.
const REVERSALS: [(&str, &str); 5] = [
    ("refuse", "issue"),
    ("must not", "must"),
    ("never", "always"),
    ("preserve", "drop"),
    ("only", "except"),
];

/// Check the packet's operative phrases against the
/// issued question and the required cases. Whitespace
/// reflow preserves the question; a reversal or an
/// omitted case fails preflight.
pub fn phrase_preflight(packet: &str, question: &str, required: &[&'static str]) -> PhraseDecision {
    let normalized = normalize(packet);
    if !normalized.contains(&normalize(question)) {
        return PhraseDecision::RefuseMissing("question".to_owned());
    }
    for phrase in required {
        if !normalized.contains(&normalize(phrase)) {
            return PhraseDecision::RefuseMissing(phrase.to_string());
        }
        for (kept, reversed) in REVERSALS {
            let reversed_phrase = normalize(phrase).replace(kept, reversed);
            if reversed_phrase != normalize(phrase) && normalized.contains(&reversed_phrase) {
                return PhraseDecision::RefuseReversed(reversed_phrase);
            }
        }
    }
    PhraseDecision::Pass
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

    const QUESTION: &str = "Does the issuer decide each review subject?";
    const REQUIRED: &[&str] = &[
        "refuse wrong-candidate drafts before send",
        "the packet must not issue a draft for another candidate",
        "preserve the genuine lost-A finding",
        "only replies the caller's obligation permits",
    ];

    fn issued_packet() -> &'static str {
        "Review question: Does the issuer decide each review subject?\n\
         The issuer must refuse wrong-candidate drafts before send.\n\
         The packet must not issue a draft for another candidate.\n\
         At the crash, preserve the genuine lost-A finding.\n\
         Only replies the caller's obligation permits are allowed."
    }

    #[test]
    fn original_issued_packet_passes_preflight() {
        assert_eq!(
            phrase_preflight(issued_packet(), QUESTION, REQUIRED),
            PhraseDecision::Pass
        );
    }

    #[test]
    fn reflow_preserves_the_question() {
        // Same words, re-broken across lines with extra
        // indentation and double spaces: still passes.
        let reflowed = "Review question:   Does the issuer\n    decide each review\nsubject?\n\
            The issuer must refuse wrong-candidate drafts\nbefore   send.\n\
            The packet must not issue a draft for\nanother candidate.\n\
            At the crash, preserve the genuine lost-A\nfinding.\n\
            Only replies the caller's obligation permits\nare allowed.";
        assert_eq!(
            phrase_preflight(reflowed, QUESTION, REQUIRED),
            PhraseDecision::Pass
        );
    }

    #[test]
    fn reversed_instruction_fails_preflight() {
        // The packet carries the required phrase and, in
        // addition, its reversed form: the reversal is
        // what preflight must catch.
        let reversed = format!(
            "{}\nThe issuer must issue wrong-candidate drafts before send.",
            issued_packet()
        );
        assert_eq!(
            phrase_preflight(&reversed, QUESTION, REQUIRED),
            PhraseDecision::RefuseReversed("issue wrong-candidate drafts before send".to_owned())
        );
    }

    #[test]
    fn omitted_case_fails_preflight() {
        // The crash case is dropped entirely.
        let omitted = "Review question: Does the issuer decide each review subject?\n\
            The issuer must refuse wrong-candidate drafts before send.\n\
            The packet must not issue a draft for another candidate.\n\
            Only replies the caller's obligation permits are allowed.";
        assert_eq!(
            phrase_preflight(omitted, QUESTION, REQUIRED),
            PhraseDecision::RefuseMissing("preserve the genuine lost-A finding".to_owned())
        );
    }
}
