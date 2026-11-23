use regex::Regex;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

pub(super) const MAX_FILE_BYTES: usize = 4 * 1024 * 1024;

pub(super) const SKIP_DIRS: &[&str] = &["go-src", ".git", ".check", "node_modules", ".angular"];
