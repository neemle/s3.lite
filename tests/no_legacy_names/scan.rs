use regex::Regex;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

pub(super) struct Scan {
    pub(super) files: BTreeMap<String, usize>,
    pub(super) paths: Vec<String>,
    pub(super) lines: BTreeMap<String, Vec<(usize, String)>>,
    pub(super) hits: BTreeMap<String, usize>,
    pub(super) scanned: usize,
}
