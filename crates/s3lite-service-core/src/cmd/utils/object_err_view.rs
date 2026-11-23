use crate::prelude::*;

// The object layer error of a borrowed error: `err` itself when it is kept as it is, else the converted error.
pub enum ObjectErrView<'a> {
    Kept(&'a Error),
    Converted(Error),
}

impl std::ops::Deref for ObjectErrView<'_> {
    type Target = Error;

    fn deref(&self) -> &Error {
        match self {
            ObjectErrView::Kept(err) => err,
            ObjectErrView::Converted(err) => err,
        }
    }
}
