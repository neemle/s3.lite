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
        if let Some(found) = reports.iter().find(|report| report.e_tag == winner)
            && (votes.get(&winner).copied().unwrap_or(0) as isize) >= self.read_quorum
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
