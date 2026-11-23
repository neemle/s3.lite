
pub type NameDecoder<'a> = Option<&'a (dyn Fn(&str) -> String + Send + Sync)>;
