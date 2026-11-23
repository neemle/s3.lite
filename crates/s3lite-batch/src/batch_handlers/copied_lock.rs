
// Which of the Object Lock values of the source a pull copies with a version.
#[derive(Clone, Copy, Default)]
pub struct CopiedLock {
    pub retention: bool,
    pub legal_hold: bool,
}
