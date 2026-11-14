//! silo-pkg shim `words` (owner: G5) -- github.com/pgsty/silo-pkg/v3/words
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
use crate::prelude::*;

/// DamerauLevenshteinDistance calculates distance between two strings using an algorithm
/// described in https://en.wikipedia.org/wiki/Damerau%E2%80%93Levenshtein_distance
/// (unrestricted variant, supporting transpositions).
pub fn DamerauLevenshteinDistance(a: &str, b: &str) -> usize {
    let a: Vec<char> = a.chars().collect();
    let b: Vec<char> = b.chars().collect();
    if a.is_empty() || b.is_empty() {
        return a.len().max(b.len());
    }
    let (la, lb) = (a.len(), b.len());
    // da: last row where each char was seen in a
    let mut da: HashMap<char, usize> = HashMap::new();
    let mut d = dlMatrix(la, lb);
    for i in 1..=la {
        let mut db = 0usize;
        for j in 1..=lb {
            let k = *da.get(&b[j - 1]).unwrap_or(&0);
            let l = db;
            let cost = if a[i - 1] == b[j - 1] {
                db = j;
                0
            } else {
                1
            };
            let sub = d[i][j] + cost;
            let ins = d[i + 1][j] + 1;
            let del = d[i][j + 1] + 1;
            let trans = d[k][l] + (i - k - 1) + 1 + (j - l - 1);
            d[i + 1][j + 1] = sub.min(ins).min(del).min(trans);
        }
        da.insert(a[i - 1], i);
    }
    d[la + 1][lb + 1]
}

/// dlMatrix - the (la+2) x (lb+2) distance matrix with its borders initialised.
fn dlMatrix(la: usize, lb: usize) -> Vec<Vec<usize>> {
    let maxdist = la + lb;
    let mut d = vec![vec![0usize; lb + 2]; la + 2];
    d[0][0] = maxdist;
    for i in 0..=la {
        d[i + 1][0] = maxdist;
        d[i + 1][1] = i;
    }
    for j in 0..=lb {
        d[0][j + 1] = maxdist;
        d[1][j + 1] = j;
    }
    d
}
