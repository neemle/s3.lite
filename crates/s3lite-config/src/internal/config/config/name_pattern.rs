
/// The shape of a site or region name: a first character and at least one more, each of its own class.
pub(super) struct NamePattern {
    pub(super) first: fn(char) -> bool,
    pub(super) rest: fn(char) -> bool,
}

impl NamePattern {
pub(super) fn matches(&self, name: &str) -> bool {
        let mut characters = name.chars();
        characters.next().is_some_and(self.first) && !characters.as_str().is_empty() && characters.all(self.rest)
    }
}
