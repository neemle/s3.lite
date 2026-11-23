
#[derive(Default, Clone)]
pub struct IamWatchEvent {
    pub is_created: bool, // !isCreated implies a delete event.
    pub key_path: String,
}
