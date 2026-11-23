use serde::{Deserialize, Serialize};

/// xlFlags contains flags on the object.
/// This can be extended up to 64 bits without breaking compatibility.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename = "xlFlags")]
pub struct XlFlags(pub u8);

impl std::ops::BitAnd for XlFlags {
    type Output = XlFlags;
    fn bitand(self, rhs: XlFlags) -> XlFlags {
        XlFlags(self.0 & rhs.0)
    }
}

impl std::ops::BitOr for XlFlags {
    type Output = XlFlags;
    fn bitor(self, rhs: XlFlags) -> XlFlags {
        XlFlags(self.0 | rhs.0)
    }
}

impl std::ops::BitOrAssign for XlFlags {
    fn bitor_assign(&mut self, rhs: XlFlags) {
        self.0 |= rhs.0;
    }
}
