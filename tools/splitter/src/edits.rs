use super::Edit;

/// text of src[range] with (sorted) edits applied
pub(super) fn apply(source: &str, range: (usize, usize), edits: &[Edit]) -> String {
    let (a, b) = range;
    let lo = edits.partition_point(|e| e.0 < a);
    let mut out = String::new();
    let mut p = a;
    for e in &edits[lo..] {
        if e.0 >= b {
            break;
        }
        out.push_str(&source[p..e.0]);
        out.push_str(&e.2);
        p = e.1;
    }
    out.push_str(&source[p..b]);
    out
}

pub(super) fn cut_after(source: &str, e: usize) -> usize {
    let rest = &source[e..];
    let nl = rest.find('\n');
    let line = nl.map_or(rest, |i| &rest[..i]);
    let t = line.trim();
    if t.is_empty() || t.starts_with("//") {
        nl.map_or(source.len(), |i| e + i + 1)
    } else {
        e
    }
}

pub(super) struct Info {
    pub(super) chunk_start: usize,
    pub(super) start: usize,
    pub(super) end: usize,
    pub(super) cut: usize,
}

pub(super) fn mk_infos(source: &str, ranges: &[(usize, usize)], region_start: usize, region_end: usize) -> Vec<Info> {
    let mut v = Vec::new();
    let mut previous = region_start;
    for (i, &(s, e)) in ranges.iter().enumerate() {
        let cut = if i + 1 == ranges.len() { region_end } else { cut_after(source, e) };
        v.push(Info { chunk_start: previous, start: s, end: e, cut });
        previous = cut;
    }
    v
}
