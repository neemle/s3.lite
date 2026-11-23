
// ---- decoder ----

#[derive(Clone, Debug)]
pub(super) enum Def {
    Struct(Vec<(String, i64)>),
    Slice(i64),
    Map(i64, i64),
}
