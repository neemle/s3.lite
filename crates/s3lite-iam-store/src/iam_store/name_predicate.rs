
pub type NamePredicate<'a> = Option<&'a (dyn Fn(&str) -> bool + Send + Sync)>;
