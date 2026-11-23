use crate::BatchJobInfoRef;

//go:generate msgp -file $GOFILE -unexported

unsafe impl Send for BatchJobInfoRef {}

unsafe impl Sync for BatchJobInfoRef {}
