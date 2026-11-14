//! vendor shim `filepathx` (owner: G1) -- github.com/klauspost/filepathx: `Glob` with `**` support.
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
use crate::prelude::*;
use std::collections::HashSet;

/// filepath.Glob: shell pattern matching (`*`, `?`, `[...]`), results sorted lexically per directory.
fn filepathGlob(pattern: &str) -> Result<Vec<String>> {
    if pattern.is_empty() {
        return Ok(Vec::new());
    }
    let opts = glob::MatchOptions {
        case_sensitive: true,
        require_literal_separator: true,
        require_literal_leading_dot: false,
    };
    let paths = glob::glob_with(pattern, opts).map_err(|e| anyhow!("syntax error in pattern: {}", e))?;
    let mut out = Vec::new();
    for p in paths {
        // unreadable entries are ignored, exactly as filepath.Glob does
        if let Ok(p) = p {
            out.push(p.to_string_lossy().to_string());
        }
    }
    Ok(out)
}

/// filepath.Walk without error reporting: the callback in filepathx ignores all errors and
/// just collects every visited path (root first, then children in lexical order). Symlinks
/// are not followed (Walk uses Lstat).
fn walk(root: &str, visit: &mut dyn FnMut(&str)) {
    let md = match std::fs::symlink_metadata(root) {
        Ok(m) => m,
        Err(_) => return,
    };
    visit(root);
    if !md.is_dir() {
        return;
    }
    let rd = match std::fs::read_dir(root) {
        Ok(r) => r,
        Err(_) => return,
    };
    let mut names: Vec<String> = rd.filter_map(|e| e.ok()).map(|e| e.file_name().to_string_lossy().to_string()).collect();
    names.sort();
    for n in names {
        let child = if root.ends_with('/') || root.ends_with(std::path::MAIN_SEPARATOR) {
            format!("{}{}", root, n)
        } else {
            format!("{}{}{}", root, std::path::MAIN_SEPARATOR, n)
        };
        walk(&child, visit);
    }
}

/// Globs represents one or more filepath globs; it is split from a pattern at each `**`.
pub type Globs = Vec<String>;

/// Expand expands all the patterns in Globs and returns the matching paths.
pub fn Expand(globs: &Globs) -> Result<Vec<String>> {
    let mut matches: Vec<String> = vec![String::new()]; // accumulate here
    for g in globs {
        let mut hits: Vec<String> = Vec::new();
        let mut hitMap: HashSet<String> = HashSet::new();
        for m in &matches {
            let paths = filepathGlob(&format!("{}{}", m, g))?;
            for p in paths {
                walk(&p, &mut |path: &str| {
                    // save deduped match from current iteration
                    if hitMap.insert(path.to_string()) {
                        hits.push(path.to_string());
                    }
                });
            }
        }
        matches = hits;
    }

    // fix up return value for nil input
    if globs.len() == 0 && matches.len() > 0 && matches[0] == "" {
        matches.truncate(0);
    }
    Ok(matches)
}

/// Glob adds support for `**` (match any number of directories) to filepath.Glob.
pub fn Glob(pattern: &str) -> Result<Vec<String>> {
    if !pattern.contains("**") {
        // passthru to core package if no double-star
        return filepathGlob(pattern);
    }
    let globs: Globs = pattern.split("**").map(|s| s.to_string()).collect();
    Expand(&globs)
}
