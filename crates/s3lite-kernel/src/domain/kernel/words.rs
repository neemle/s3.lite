//! pkg shim `words` (owner: G5) -- pkg/words
#![warn(unused_must_use)]
use std::collections::HashMap;
use base64::Engine as _;

/// DamerauLevenshteinDistance calculates distance between two strings using an algorithm
/// described in https://en.wikipedia.org/wiki/Damerau%E2%80%93Levenshtein_distance
/// (unrestricted variant, supporting transpositions).
pub fn damerau_levenshtein_distance(first: &str, second: &str) -> usize {
    let first: Vec<char> = first.chars().collect();
    let second: Vec<char> = second.chars().collect();
    if first.is_empty() || second.is_empty() {
        return first.len().max(second.len());
    }
    let (la, lb) = (first.len(), second.len());
    // da: last row where each char was seen in a
    let mut da: HashMap<char, usize> = HashMap::new();
    let mut distances = dl_matrix(la, lb);
    for i in 1..=la {
        let mut db = 0usize;
        for j in 1..=lb {
            let k = *da.get(&second[j - 1]).unwrap_or(&0);
            let last = db;
            let cost = if first[i - 1] == second[j - 1] {
                db = j;
                0
            } else {
                1
            };
            let sub = distances[i][j] + cost;
            let ins = distances[i + 1][j] + 1;
            let del = distances[i][j + 1] + 1;
            let trans = distances[k][last] + (i - k - 1) + 1 + (j - last - 1);
            distances[i + 1][j + 1] = sub.min(ins).min(del).min(trans);
        }
        da.insert(first[i - 1], i);
    }
    distances[la + 1][lb + 1]
}

/// dlMatrix - the (la+2) x (lb+2) distance matrix with its borders initialised.
fn dl_matrix(la: usize, lb: usize) -> Vec<Vec<usize>> {
    let maxdist = la + lb;
    let mut distances = vec![vec![0usize; lb + 2]; la + 2];
    distances[0][0] = maxdist;
    for i in 0..=la {
        distances[i + 1][0] = maxdist;
        distances[i + 1][1] = i;
    }
    for j in 0..=lb {
        distances[0][j + 1] = maxdist;
        distances[1][j + 1] = j;
    }
    distances
}
