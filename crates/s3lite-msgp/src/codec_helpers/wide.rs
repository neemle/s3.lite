
/// A number in its widest form: an integer or a float.
#[derive(Clone, Copy)]
pub enum Wide {
    Int(i128),
    Float(f64),
}
