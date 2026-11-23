use crate::prelude::Error;
use anyhow::anyhow;

// small helper: String -> Error
pub trait IntoErr {
    fn into_err(self) -> Error;
}

impl IntoErr for String {
    fn into_err(self) -> Error {
        anyhow!("{self}")
    }
}
