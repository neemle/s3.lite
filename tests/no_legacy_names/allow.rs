use regex::Regex;
use crate::rule::Rule;

pub(super) struct Allow {
    pub(super) rules: Vec<Rule>,
    pub(super) exempt: Vec<Regex>,
}
