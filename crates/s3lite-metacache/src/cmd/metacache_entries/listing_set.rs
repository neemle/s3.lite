use std::sync::Arc;

// ListingSet is the handle of the set that produced an unresolved walk entry. The cache only tests it for presence;
// the engine that created it (`erasureObjects`) downcasts it back with `Arc::downcast`.
pub type ListingSet = Arc<dyn std::any::Any + Send + Sync>;
