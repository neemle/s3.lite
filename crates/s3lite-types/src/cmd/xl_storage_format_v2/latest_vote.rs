use crate::cmd::xl_storage_format_v2::count_xlv2_versions;
use crate::cmd::xl_storage_format_v2::XlMetaV2ShallowVersion;

/// The latest version found among the tops, and how many of them agree on it.
#[derive(Default)]
pub(super) struct LatestVote {
    pub(super) latest: XlMetaV2ShallowVersion,
    pub(super) count: usize,
}

impl LatestVote {
/// Takes the top at index i into account. Returns true when the counting is settled.
    pub(super) fn consider(
        &mut self,
        i: usize,
        ver: &XlMetaV2ShallowVersion,
        tops: &[XlMetaV2ShallowVersion],
        strict: bool,
    ) -> bool {
        if ver.header == self.latest.header {
            self.count += 1;
            return false;
        }
        if i == 0 || ver.header.sorts_before(self.latest.header) {
            let matches_latest = !strict && ver.header.matches_not_strict(self.latest.header);
            self.count = if i == 0 || !matches_latest { 1 } else { self.count + 1 };
            self.latest = ver.clone();
            return false;
        }

        // Mismatch, but older.
        if !strict && ver.header.matches_not_strict(self.latest.header) {
            self.count += 1;
            return false;
        }
        if ver.header.version_id == self.latest.header.version_id {
            // Version IDs match, but otherwise unable to resolve.
            // We are either strict, or don't have enough information to match.
            // Switch to a pure counting algo.
            (self.latest, self.count) = count_xlv2_versions(tops, ver.header, self.latest.clone(), strict, false);
            return true;
        }
        false
    }
}
