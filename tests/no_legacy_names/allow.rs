use regex::Regex;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use crate::rule::Rule;

pub(super) struct Allow {
    pub(super) rules: Vec<Rule>,
    pub(super) exempt: Vec<Regex>,
}
