// SPDX-License-Identifier: MPL-2.0
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! The validation view is qualified across worktrees.
//! A view is qualified only when the fixture it was
//! built from matches the current source digest. A
//! stale fixture fails as stale - never as a source
//! defect - so a tooling call against an old view
//! cannot be mistaken for a regression in the
//! source under test.

/// Qualification of one validation view.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Qualification {
    /// The fixture matches the current source.
    Qualified,
    /// The fixture predates the current source.
    StaleFixture,
}

/// Qualify a validation view. `fixture_digest` is
/// the digest of the fixture the view was built
/// from; `source_digest` is the current source's.
/// Equal digests qualify; any difference is stale.
pub fn qualify(fixture_digest: &str, source_digest: &str) -> Qualification {
    if fixture_digest == source_digest {
        Qualification::Qualified
    } else {
        Qualification::StaleFixture
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn same_exact_test_passes_twice_across_processes() {
        // Two independent tooling calls against the
        // same source and fixture qualify identically.
        let first = qualify("digest-1", "digest-1");
        let second = qualify("digest-1", "digest-1");
        assert_eq!(first, Qualification::Qualified);
        assert_eq!(first, second);
    }

    #[test]
    fn unchanged_source_stays_qualified() {
        assert_eq!(qualify("digest-1", "digest-1"), Qualification::Qualified);
    }

    #[test]
    fn stale_fixture_fails_as_stale_not_as_defect() {
        // The fixture predates the source: the view is
        // stale, which is not a source defect.
        assert_eq!(
            qualify("digest-old", "digest-1"),
            Qualification::StaleFixture
        );
    }

    #[test]
    fn stale_fixture_is_stable_across_calls() {
        assert_eq!(
            qualify("digest-old", "digest-1"),
            qualify("digest-old", "digest-1")
        );
    }
}
