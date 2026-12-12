use crate::prelude::*;
use crate::*;

/// Picks, for each part, what the drives agree on.
pub struct PartsQuorum<'a> {
    pub(super) reported: Vec<Vec<Option<ObjectPartInfo>>>,
    pub(super) part_meta_paths: &'a [String],
    pub(super) part_numbers: &'a [i32],
    pub(super) read_quorum: isize,
}

impl PartsQuorum<'_> {
/// The part as a quorum of the drives reports it, or a part that carries the error.
    pub(super) fn part_in_quorum(&self, index: usize) -> ObjectPartInfo {
        let (votes, reports) = self.tally(index);
        let winner = Self::most_voted(&votes);
        // A representative report has the maximally occurring ETag.
        if let Some((found, held)) = Self::most_held(&reports, &winner)
            && held >= self.read_quorum
        {
            return found.clone();
        }
        ObjectPartInfo {
            number: self.part_numbers[index] as usize,
            error: InvalidPart { part_number: self.part_numbers[index], ..Default::default() }.to_string(),
            ..Default::default()
        }
    }

/// The votes per part ETag or, for a drive that has no usable report, per part meta path
    /// (partMetaQuorumMap collates the errors of failed drives under path/to/part.N), and the usable reports.
    fn tally(&self, index: usize) -> (HashMap<String, i32>, Vec<ObjectPartInfo>) {
        let mut votes: HashMap<String, i32> = HashMap::with_capacity(self.part_numbers.len());
        let mut reports: Vec<ObjectPartInfo> = Vec::new();
        for per_disk in &self.reported {
            let usable = if per_disk.len() == self.part_meta_paths.len() { per_disk[index].as_ref().filter(|report| !report.e_tag.is_empty()) } else { None };
            match usable {
                Some(report) => {
                    reports.push(report.clone());
                    *votes.entry(report.e_tag.clone()).or_insert(0) += 1;
                }
                None => *votes.entry(self.part_meta_paths[index].clone()).or_insert(0) += 1,
            }
        }
        (votes, reports)
    }

/// Of the reports with this ETag, the upload that most drives hold, the newest of equals, and how many hold it. Uploads of
    /// one part can share an ETag and still differ in the bytes they stored, so the ETag alone does not name one.
    fn most_held<'r>(reports: &'r [ObjectPartInfo], e_tag: &str) -> Option<(&'r ObjectPartInfo, isize)> {
        let held = |wanted: &ObjectPartInfo| reports.iter().filter(|report| same_upload(report, wanted)).count() as isize;
        reports
            .iter()
            .filter(|report| report.e_tag == e_tag)
            .map(|report| (report, held(report)))
            .max_by_key(|(report, count)| (*count, report.mod_time))
    }

fn most_voted(votes: &HashMap<String, i32>) -> String {
        let mut max_votes: i32 = 0;
        let mut winner = String::new();
        for (key, count) in votes {
            if max_votes < *count {
                max_votes = *count;
                winner = key.clone();
            }
        }
        winner
    }
}

/// Whether two drives report the same upload of a part. Each upload records its own modification time.
pub(super) fn same_upload(held: &ObjectPartInfo, wanted: &ObjectPartInfo) -> bool {
    (held.number, &held.e_tag, held.size, held.mod_time) == (wanted.number, &wanted.e_tag, wanted.size, wanted.mod_time)
}
