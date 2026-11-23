use crate::internal::grid;

/// What a peer call answers: the payload and the error, if any.
pub(crate) type PeerReply<T> = (T, Option<grid::RemoteErr>);
