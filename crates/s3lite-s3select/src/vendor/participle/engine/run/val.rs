
/// A value flowing out of a node; only its presence / token text matters to the recognizer.
#[derive(Clone, Debug)]
pub(super) struct Val(pub(super) Option<String>);

impl Val {
/// What a node that is not a token produces.
    pub(crate) const OTHER: Val = Val(None);

pub(super) fn tok(text: String) -> Val { Val(Some(text)) }

pub(super) fn token(&self) -> Option<String> { self.0.clone() }
}
