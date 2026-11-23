
// TargetStore is a shallow version of a target.Store
pub trait TargetStore: Send + Sync {
    fn length(&self) -> usize;
}
