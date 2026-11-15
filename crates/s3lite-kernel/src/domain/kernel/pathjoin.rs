//! Slash-separated path helpers shared by every layer that builds object and config paths (relocated from
//! `cmd::object_api_utils`, relocation step R9/R12 of the W3 plan). Behaviour is that of Go `path.Join` with the object
//! store's twist: the trailing slash of the last element is kept.
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
use super::objnames::{SlashSeparator, SlashSeparatorChar};
use super::pathx;

// pathJoin - like path.Join() but retains trailing SlashSeparator of the last element
pub fn pathJoin(elem: &[&str]) -> String {
    let trailingSlash = elem.last().map_or(false, |e| hasSuffixByte(e, SlashSeparatorChar));
    let mut dst = String::with_capacity(elem.iter().map(|e| e.len() + 1).sum());
    let mut added = 0;
    for e in elem.iter() {
        if added > 0 || !e.is_empty() {
            if added > 0 {
                dst.push(SlashSeparatorChar as char);
            }
            dst.push_str(e);
            added += e.len();
        }
    }

    if pathNeedsClean(dst.as_bytes()) {
        let s = pathx::clean(&dst);
        return if trailingSlash { s + SlashSeparator } else { s };
    }
    if trailingSlash {
        dst.push(SlashSeparatorChar as char);
    }
    dst
}

// hasSuffixByte returns true if the last byte of s is 'suffix'
pub fn hasSuffixByte(s: &str, suffix: u8) -> bool {
    s.len() > 0 && s.as_bytes()[s.len() - 1] == suffix
}

// pathNeedsClean returns whether path.Clean may change the path.
// Will detect all cases that will be cleaned,
// but may produce false positives on non-trivial paths.
pub fn pathNeedsClean(path: &[u8]) -> bool {
    if path.len() == 0 {
        return true;
    }

    let rooted = path[0] == b'/';
    let n = path.len();

    let (mut r, mut w) = (0usize, 0usize);
    if rooted {
        r = 1;
        w = 1;
    }

    while r < n {
        if path[r] > 127 {
            // Non ascii.
            return true;
        } else if path[r] == b'/' {
            // multiple / elements
            return true;
        } else if path[r] == b'.' && (r + 1 == n || path[r + 1] == b'/') {
            // . element - assume it has to be cleaned.
            return true;
        } else if path[r] == b'.' && path[r + 1] == b'.' && (r + 2 == n || path[r + 2] == b'/') {
            // .. element: remove to last / - assume it has to be cleaned.
            return true;
        } else {
            // real path element.
            // add slash if needed
            if (rooted && w != 1) || (!rooted && w != 0) {
                w += 1;
            }
            // copy element
            while r < n && path[r] != b'/' {
                w += 1;
                r += 1;
            }
            // allow one slash, not at end
            if r < n - 1 && path[r] == b'/' {
                r += 1;
            }
        }
    }

    // Turn empty string into "."
    if w == 0 {
        return true;
    }

    false
}
