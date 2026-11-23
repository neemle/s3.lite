use regex::Regex;

pub(super) struct Rule {
    pub(super) id: String,
    pub(super) path: Regex,
    pub(super) token: Regex,
    pub(super) reason: String,
}
