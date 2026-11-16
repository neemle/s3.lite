//! vendor shim `iterator` (owner: G4) -- stand-in for google.golang.org/api/iterator.
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
use crate::prelude::*;

/// PageInfo contains information about an iterator's paging state.
#[derive(Clone, Debug, Default)]
pub struct PageInfo {
    // Token is the token used to retrieve the next page of items from the API.
    pub Token: String,
    // MaxSize is the maximum number of items returned by a call to the API.
    pub MaxSize: i32,
}

/// Pageable is implemented by iterators that support paging.
#[async_trait::async_trait]
pub trait Pageable: Send {
    type Item: Send;
    /// PageInfo returns paging information associated with the iterator.
    fn PageInfo(&mut self) -> &mut PageInfo;
    /// Next returns the next item or `Err(Done)` when there are no more.
    async fn Next(&mut self) -> Result<Self::Item>;
}

/// Pager supports retrieving iterator items a page at a time.
pub struct Pager<I: Pageable> {
    it: I,
    pageSize: i32,
    pageToken: String,
}

/// NewPager returns a pager that uses iter. Calling Pager.NextPage will
/// return at most pageSize items, starting at the given pageToken.
pub fn NewPager<I: Pageable>(it: I, pageSize: i32, pageToken: &str) -> Pager<I> {
    Pager { it, pageSize, pageToken: pageToken.to_string() }
}

impl<I: Pageable> Pager<I> {
    /// NextPage appends up to pageSize items to `slicep` and returns the next page token
    /// (empty when there are no more pages).
    pub async fn NextPage(&mut self, slicep: &mut Vec<I::Item>) -> Result<String> {
        {
            let pi = self.it.PageInfo();
            pi.Token = self.pageToken.clone();
            pi.MaxSize = self.pageSize;
        }
        let mut n = 0;
        while self.pageSize <= 0 || n < self.pageSize {
            match self.it.Next().await {
                Ok(item) => {
                    slicep.push(item);
                    n += 1;
                }
                Err(e) => {
                    if s3lite_errkit::has(&e, &IteratorError::Done) {
                        break;
                    }
                    return Err(e);
                }
            }
        }
        let tok = self.it.PageInfo().Token.clone();
        self.pageToken = tok.clone();
        Ok(tok)
    }
}

// Iteration ends.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, thiserror::Error)]
pub enum IteratorError {
    /// Done is returned by an iterator's Next method when the iteration is
    /// complete; when there are no more items to return.
    #[error("no more items in iterator")]
    Done,
}
