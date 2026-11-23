use crate::cmd::metacache_entries::resolver::Resolver;
use crate::cmd::metacache_entries::terminal_err::TerminalErr;

// What a merge may call back: the terminal error of an input once it is exhausted and the resolver of a group of
// entries with the same name.
#[derive(Default)]
pub struct MergeHooks<'a, 'r> {
    pub terminal_err: Option<TerminalErr<'a>>,
    pub resolve: Option<Resolver<'a, 'r>>,
}
