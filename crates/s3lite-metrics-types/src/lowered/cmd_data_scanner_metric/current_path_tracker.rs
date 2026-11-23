
pub struct CurrentPathTracker {
    pub name: arc_swap::ArcSwap<String>, // contains atomically accessed *string
}
