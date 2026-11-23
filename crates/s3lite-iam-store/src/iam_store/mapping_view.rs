use crate::iam_store::name_predicate::NamePredicate;
use crate::iam_store::name_decoder::NameDecoder;

/// How the mappings of users and groups are filtered and shown: which users and groups are listed, and how their
/// names are decoded for the caller.
#[derive(Clone, Copy)]
pub struct MappingView<'a> {
    pub(super) user_predicate: NamePredicate<'a>,
    pub(super) group_predicate: NamePredicate<'a>,
    pub(super) decode_func: NameDecoder<'a>,
}
