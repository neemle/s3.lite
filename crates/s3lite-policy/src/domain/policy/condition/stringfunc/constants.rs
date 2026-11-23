use crate::domain::policy::condition::stringfunc::flags::Flags;

pub(super) const EQ: Flags = Flags { ignore_case: false, base64: false, negate: false };

pub(super) const NE: Flags = Flags { ignore_case: false, base64: false, negate: true };

pub(super) const EQ_IGNORE_CASE: Flags = Flags { ignore_case: true, base64: false, negate: false };

pub(super) const NE_IGNORE_CASE: Flags = Flags { ignore_case: true, base64: false, negate: true };

pub(super) const BINARY: Flags = Flags { ignore_case: false, base64: true, negate: false };
