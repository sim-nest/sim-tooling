// SPDX-License-Identifier: MPL-2.0
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! The record at one authority. The run's handoff is
//! one `CURRENT.md` / `RUN.md` pair: `CURRENT.md`
//! carries exactly one live action, `RUN.md` appends
//! sections in order with unique headers, and a
//! snapshot is taken only on a decision change -
//! never on a timer. This module checks those shape
//! rules over the pair's text; the pair itself stays
//! the single authority.

/// What a snapshot request is responding to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SnapshotTrigger {
    /// A decision changed: the snapshot is owed.
    DecisionChange,
    /// A timer or heartbeat fired: no snapshot is owed.
    Timer,
}

/// Whether a snapshot may be taken.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SnapshotDecision {
    /// Take the snapshot now.
    Take,
    /// Refuse: only decision changes snapshot.
    Refuse(&'static str),
}

/// Snapshots are taken only on decision change.
pub fn snapshot_decision(trigger: &SnapshotTrigger) -> SnapshotDecision {
    match trigger {
        SnapshotTrigger::DecisionChange => SnapshotDecision::Take,
        SnapshotTrigger::Timer => SnapshotDecision::Refuse("timer-scheduled"),
    }
}

/// One authority violation found in the pair.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AuthorityFinding {
    /// `CURRENT.md` does not carry exactly one live action.
    LiveActions(usize),
    /// `RUN.md` repeats a section header.
    DuplicateSection(String),
    /// `RUN.md` sections are out of order.
    OutOfOrder(String),
}

/// Check the handoff pair's shape. `current` must
/// carry exactly one `Next:` live action; `run` must
/// append `## ` sections in order with unique
/// headers.
pub fn check_pair(current: &str, run: &str) -> Vec<AuthorityFinding> {
    let mut findings = Vec::new();
    let live_actions = current
        .lines()
        .filter(|line| line.starts_with("Next: "))
        .count();
    if live_actions != 1 {
        findings.push(AuthorityFinding::LiveActions(live_actions));
    }
    let mut seen: Vec<&str> = Vec::new();
    for line in run.lines() {
        let Some(header) = line.strip_prefix("## ") else {
            continue;
        };
        if seen.contains(&header) {
            findings.push(AuthorityFinding::DuplicateSection(header.to_owned()));
        }
        if let Some(last) = seen.last()
            && header < *last
        {
            findings.push(AuthorityFinding::OutOfOrder(header.to_owned()));
        }
        seen.push(header);
    }
    findings
}

#[cfg(test)]
mod tests {
    use super::*;

    const CURRENT: &str = "# CURRENT\n\n## Live action\n\nR71 closed.\n\nNext: R72. Disclosure closes at the writer.\n";
    const RUN: &str =
        "# RUN\n\n## 2026-12-30 - R71 closed\n\nDone.\n\n## 2026-12-30 - R72 open\n\nNext.\n";

    #[test]
    fn live_entry_plus_index_is_one_authority() {
        assert!(check_pair(CURRENT, RUN).is_empty());
    }

    #[test]
    fn two_live_actions_are_not_one_authority() {
        let current = format!("{CURRENT}Next: R73. Another live action.\n");
        assert_eq!(
            check_pair(&current, RUN),
            vec![AuthorityFinding::LiveActions(2)]
        );
    }

    #[test]
    fn no_live_action_is_not_one_authority() {
        assert_eq!(
            check_pair("# CURRENT\n", RUN),
            vec![AuthorityFinding::LiveActions(0)]
        );
    }

    #[test]
    fn duplicate_and_out_of_order_sections_refuse() {
        let run = "## 2026-12-30 - R72 open\n\n## 2026-12-30 - R71 closed\n\n## 2026-12-30 - R71 closed\n";
        assert_eq!(
            check_pair(CURRENT, run),
            vec![
                AuthorityFinding::OutOfOrder("2026-12-30 - R71 closed".to_owned()),
                AuthorityFinding::DuplicateSection("2026-12-30 - R71 closed".to_owned()),
            ]
        );
    }

    #[test]
    fn snapshot_only_on_decision_change() {
        assert_eq!(
            snapshot_decision(&SnapshotTrigger::DecisionChange),
            SnapshotDecision::Take
        );
        assert_eq!(
            snapshot_decision(&SnapshotTrigger::Timer),
            SnapshotDecision::Refuse("timer-scheduled")
        );
    }
}
