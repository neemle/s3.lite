
/// An error of the parse; `tok` is the token whose position is printed (None: no position).
#[derive(Clone, Debug)]
pub(super) enum PErr {
    Unexpected { tok: usize, expected: String },
    Msg { msg: String, tok: Option<usize> },
}
