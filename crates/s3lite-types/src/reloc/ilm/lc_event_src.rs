
//go:generate stringer -type lcEventSrc -trimprefix lcEventSrc_ $GOFILE
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Default)]
pub struct LcEventSrc(pub u8);

impl LcEventSrc {
/// The name of the source (the stringer table of the Go type); an unknown number is spelled `lcEventSrc(n)`.
    pub fn string(&self) -> String {
        let name = match self.0 {
            0 => "None",
            1 => "Heal",
            2 => "Scanner",
            3 => "Decom",
            4 => "Rebal",
            5 => "s3HeadObject",
            6 => "s3GetObject",
            7 => "s3ListObjects",
            8 => "s3PutObject",
            9 => "s3CopyObject",
            10 => "s3CompleteMultipartUpload",
            other => return format!("lcEventSrc({other})"),
        };
        name.to_string()
    }
}
