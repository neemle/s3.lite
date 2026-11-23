
// MergePlan is the selection of one merge round: the best entry, the entries of the same object that are merged into
// it and the directories that collide with the object.
#[derive(Default)]
pub(super) struct MergePlan {
    pub(super) best_idx: usize,
    pub(super) to_merge: Vec<usize>,
    pub(super) directory_collisions: Vec<usize>,
}
