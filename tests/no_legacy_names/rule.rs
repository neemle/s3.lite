use regex::Regex;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

pub(super) struct Rule {
    pub(super) id: String,
    pub(super) path: Regex,
    pub(super) token: Regex,
    pub(super) reason: String,
}
