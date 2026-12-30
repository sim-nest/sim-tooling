// SPDX-License-Identifier: MPL-2.0
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! Durable disposition and verdict consumption for
//! the restart and phase owners. The per-subject
//! decision and preflight checks live in
//! `review_issuer`.

/// The action a disposition names for one finding.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Disposition {
    /// A scope failure: one replacement review on the
    /// same frozen candidate.
    ReplacementReview,
    /// A selected defect: one repair.
    Repair,
    /// Outside the threat model: a note or follow-up.
    Note,
}

/// One finding on a terminal verdict.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Finding {
    /// The finding text, as recorded in the receipt.
    pub text: String,
    /// Whether the finding is a scope failure, a
    /// selected defect, or outside the threat model.
    pub class: Disposition,
}

/// Derive the durable disposition of a terminal
/// verdict: one action per finding, in receipt
/// order. The derivation is a function of the
/// verdict alone, so a redelivery derives the same
/// disposition.
pub fn disposition_of(_verdict_digest: &str, findings: &[Finding]) -> Vec<Disposition> {
    findings
        .iter()
        .map(|finding| finding.class.clone())
        .collect()
}

/// The restart owner's durable disposition log.
///
/// A verdict's disposition is recorded once, by
/// verdict digest. Redelivery of the same verdict
/// returns the recorded disposition without
/// duplicating it, and the log round-trips through
/// text so a restart recovers it.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct DispositionLog {
    entries: Vec<(String, Vec<Disposition>)>,
}

impl DispositionLog {
    /// Record a verdict's disposition, or return the
    /// already-recorded one on redelivery.
    pub fn record(
        &mut self,
        verdict_digest: &str,
        dispositions: Vec<Disposition>,
    ) -> Vec<Disposition> {
        if let Some((_, recorded)) = self
            .entries
            .iter()
            .find(|(digest, _)| digest == verdict_digest)
        {
            return recorded.clone();
        }
        self.entries
            .push((verdict_digest.to_owned(), dispositions.clone()));
        dispositions
    }

    /// All recorded dispositions, in verdict order.
    pub fn dispositions(&self) -> Vec<Disposition> {
        self.entries.iter().flat_map(|(_, d)| d.clone()).collect()
    }

    /// Serialize the log, one disposition per line,
    /// for durable storage across interruption.
    pub fn serialize(&self) -> String {
        let mut out = String::new();
        for (digest, dispositions) in &self.entries {
            for disposition in dispositions {
                let kind = match disposition {
                    Disposition::ReplacementReview => "replacement-review",
                    Disposition::Repair => "repair",
                    Disposition::Note => "note",
                };
                out.push_str(&format!("{digest}\t{kind}\n"));
            }
        }
        out
    }

    /// Restore a log from `serialize` output. Lines
    /// are grouped by verdict digest in first-seen
    /// order.
    pub fn restore(text: &str) -> Self {
        let mut log = Self::default();
        for line in text.lines() {
            let Some((digest, kind)) = line.split_once('\t') else {
                continue;
            };
            let Some(disposition) = (match kind {
                "replacement-review" => Some(Disposition::ReplacementReview),
                "repair" => Some(Disposition::Repair),
                "note" => Some(Disposition::Note),
                _ => None,
            }) else {
                continue;
            };
            if let Some((_, recorded)) = log.entries.iter_mut().find(|(d, _)| d == digest) {
                recorded.push(disposition);
            } else {
                log.entries.push((digest.to_owned(), vec![disposition]));
            }
        }
        log
    }
}

/// The phase owner's consumption of a review receipt.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Consumption {
    /// Last line is exactly `VERDICT: ACCEPT` and the
    /// receipt binds the expected candidate.
    Accept,
    /// Last line is exactly `VERDICT: REJECT`.
    Reject,
    /// Not a consumable verdict; names why.
    Invalid(&'static str),
}

/// Consume a review receipt at the phase owner. The
/// verdict is read only from the receipt's last line;
/// the process exit code never substitutes for it.
/// Oversized or empty dispatches are not verdicts.
/// A replacement review on the same immutable
/// candidate consumes through the same rule.
pub fn consume_verdict(
    receipt: &str,
    expected_candidate: &str,
    process_exit: i32,
    max_bytes: usize,
) -> Consumption {
    let _ = process_exit;
    if receipt.is_empty() {
        return Consumption::Invalid("empty-receipt");
    }
    if receipt.len() > max_bytes {
        return Consumption::Invalid("oversized");
    }
    let Some(last) = receipt.lines().last() else {
        return Consumption::Invalid("empty-receipt");
    };
    match last {
        "VERDICT: ACCEPT" => {
            if receipt.contains(expected_candidate) {
                Consumption::Accept
            } else {
                Consumption::Invalid("wrong-candidate")
            }
        }
        "VERDICT: REJECT" => Consumption::Reject,
        _ => Consumption::Invalid("no-verdict-line"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn finding(text: &str, class: Disposition) -> Finding {
        Finding {
            text: text.to_owned(),
            class,
        }
    }

    #[test]
    fn two_rejections_take_different_actions() {
        // A scope failure takes one same-source
        // replacement review; a selected defect takes
        // one repair.
        let scope = vec![finding(
            "packet omits deciding code",
            Disposition::ReplacementReview,
        )];
        let defect = vec![finding("receipt digest not bound", Disposition::Repair)];
        assert_eq!(
            disposition_of("verdict-scope", &scope),
            vec![Disposition::ReplacementReview]
        );
        assert_eq!(
            disposition_of("verdict-defect", &defect),
            vec![Disposition::Repair]
        );
    }

    #[test]
    fn disposition_is_recovered_after_interruption() {
        // Record, serialize, restart from the text:
        // the disposition survives.
        let findings = vec![
            finding("scope failure", Disposition::ReplacementReview),
            finding("selected defect", Disposition::Repair),
            finding("outside threat model", Disposition::Note),
        ];
        let mut log = DispositionLog::default();
        log.record("verdict-1", disposition_of("verdict-1", &findings));
        let restored = DispositionLog::restore(&log.serialize());
        assert_eq!(
            restored.dispositions(),
            vec![
                Disposition::ReplacementReview,
                Disposition::Repair,
                Disposition::Note,
            ]
        );
    }

    #[test]
    fn redelivery_does_not_duplicate_the_disposition() {
        // Verdict intake interrupted and redelivered:
        // the same digest records once.
        let findings = vec![finding("selected defect", Disposition::Repair)];
        let mut log = DispositionLog::default();
        let first = log.record("verdict-1", disposition_of("verdict-1", &findings));
        let second = log.record("verdict-1", disposition_of("verdict-1", &findings));
        assert_eq!(first, second);
        assert_eq!(log.dispositions(), vec![Disposition::Repair]);
        // After a restart, redelivery is still a no-op.
        let mut restored = DispositionLog::restore(&log.serialize());
        restored.record("verdict-1", disposition_of("verdict-1", &findings));
        assert_eq!(restored.dispositions(), vec![Disposition::Repair]);
    }

    fn accept_receipt(candidate: &str) -> String {
        format!("Findings: none blocking.\nCandidate: {candidate}\nVERDICT: ACCEPT\n")
    }

    #[test]
    fn accept_only_on_last_line() {
        let receipt = accept_receipt("b95b194940cda461e2800fe69e2b74808ee4866c");
        assert_eq!(
            consume_verdict(
                &receipt,
                "b95b194940cda461e2800fe69e2b74808ee4866c",
                0,
                1_000_000
            ),
            Consumption::Accept
        );
        // The verdict followed by a wrapper summary is
        // not an acceptance: the last line governs.
        let trailed = format!("{receipt}review complete\n");
        assert_eq!(
            consume_verdict(
                &trailed,
                "b95b194940cda461e2800fe69e2b74808ee4866c",
                0,
                1_000_000
            ),
            Consumption::Invalid("no-verdict-line")
        );
    }

    #[test]
    fn exit_zero_is_not_acceptance() {
        let receipt = "Findings: none.\nCandidate: b95b194940cda461e2800fe69e2b74808ee4866c\n";
        assert_eq!(
            consume_verdict(
                receipt,
                "b95b194940cda461e2800fe69e2b74808ee4866c",
                0,
                1_000_000
            ),
            Consumption::Invalid("no-verdict-line")
        );
    }

    #[test]
    fn reject_is_consumed_as_reject() {
        let receipt = "Findings: one blocking.\nCandidate: b95b194940cda461e2800fe69e2b74808ee4866c\nVERDICT: REJECT\n";
        assert_eq!(
            consume_verdict(
                receipt,
                "b95b194940cda461e2800fe69e2b74808ee4866c",
                0,
                1_000_000
            ),
            Consumption::Reject
        );
    }

    #[test]
    fn verdict_for_another_candidate_is_invalid() {
        let receipt = accept_receipt("0d4e09b81952f04081833144afd56c5b4e170704");
        assert_eq!(
            consume_verdict(
                &receipt,
                "b95b194940cda461e2800fe69e2b74808ee4866c",
                0,
                1_000_000
            ),
            Consumption::Invalid("wrong-candidate")
        );
    }

    #[test]
    fn empty_and_oversized_dispatches_are_not_verdicts() {
        assert_eq!(
            consume_verdict("", "b95b1949", 0, 1_000_000),
            Consumption::Invalid("empty-receipt")
        );
        let oversized = format!("{}\n", "x".repeat(1_000_001));
        assert_eq!(
            consume_verdict(&oversized, "b95b1949", 0, 1_000_000),
            Consumption::Invalid("oversized")
        );
    }

    #[test]
    fn pre_launch_trial_passes_before_first_real_commission() {
        // The consumption rule is exercised on a
        // disposable candidate before any real
        // commission depends on it.
        let trial = accept_receipt("trial-candidate-0001");
        assert_eq!(
            consume_verdict(&trial, "trial-candidate-0001", 0, 1_000_000),
            Consumption::Accept
        );
    }
}
