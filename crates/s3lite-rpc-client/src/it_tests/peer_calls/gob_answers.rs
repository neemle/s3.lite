
// The gob bodies the fake peer answers its REST calls with.
pub(super) struct GobAnswers {
    pub(super) speed: Vec<u8>,
    pub(super) failed_speed: Vec<u8>,
    pub(super) netperf: Vec<u8>,
    pub(super) mrf: Vec<u8>,
    pub(super) profiles: Vec<u8>,
}
