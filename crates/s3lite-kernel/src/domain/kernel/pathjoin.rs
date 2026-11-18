//! Slash-separated path helpers shared by every layer that builds object and config paths (relocated from
//! `cmd::object_api_utils`, relocation step R9/R12 of the W3 plan). Behaviour is that of Go `path.Join` with the object
//! store's twist: the trailing slash of the last element is kept.
#![warn(unused_must_use)]
use super::objnames::{SLASH_SEPARATOR, SLASH_SEPARATOR_CHAR};
use super::pathx;

// pathJoin - like path.Join() but retains trailing SlashSeparator of the last element
pub fn path_join(element: &[&str]) -> String {
    let trailing_slash = element.last().is_some_and(|element| has_suffix_byte(element, SLASH_SEPARATOR_CHAR));
    let mut destination = String::with_capacity(element.iter().map(|part| part.len() + 1).sum());
    let mut added = 0;
    for part in element.iter() {
        if added > 0 || !part.is_empty() {
            if added > 0 {
                destination.push(SLASH_SEPARATOR_CHAR as char);
            }
            destination.push_str(part);
            added += part.len();
        }
    }

    if path_needs_clean(destination.as_bytes()) {
        let cleaned = pathx::clean(&destination);
        return if trailing_slash { cleaned + SLASH_SEPARATOR } else { cleaned };
    }
    if trailing_slash {
        destination.push(SLASH_SEPARATOR_CHAR as char);
    }
    destination
}

// hasSuffixByte returns true if the last byte of s is 'suffix'
pub fn has_suffix_byte(text: &str, suffix: u8) -> bool {
    text.len() > 0 && text.as_bytes()[text.len() - 1] == suffix
}

// pathNeedsClean returns whether path.Clean may change the path.
// Will detect all cases that will be cleaned,
// but may produce false positives on non-trivial paths.
pub fn path_needs_clean(path: &[u8]) -> bool {
    if path.len() == 0 {
        return true;
    }

    let rooted = path[0] == b'/';
    let n = path.len();

    let (mut read_index, mut w) = (0usize, 0usize);
    if rooted {
        read_index = 1;
        w = 1;
    }

    while read_index < n {
        if path_element_needs_clean(path, read_index) {
            return true;
        }
        // real path element.
        // add slash if needed
        if (rooted && w != 1) || (!rooted && w != 0) {
            w += 1;
        }
        // copy element
        while read_index < n && path[read_index] != b'/' {
            w += 1;
            read_index += 1;
        }
        // allow one slash, not at end
        if read_index < n - 1 && path[read_index] == b'/' {
            read_index += 1;
        }
    }

    // Turn empty string into "."
    if w == 0 {
        return true;
    }

    false
}

/// Whether the element starting at `r` is one that path.Clean would change (see `pathNeedsClean`).
fn path_element_needs_clean(path: &[u8], index: usize) -> bool {
    let n = path.len();
    // Non ascii.
    path[index] > 127
        // multiple / elements
        || path[index] == b'/'
        // . element - assume it has to be cleaned.
        || (path[index] == b'.' && (index + 1 == n || path[index + 1] == b'/'))
        // .. element: remove to last / - assume it has to be cleaned.
        || (path[index] == b'.' && path[index + 1] == b'.' && (index + 2 == n || path[index + 2] == b'/'))
}
