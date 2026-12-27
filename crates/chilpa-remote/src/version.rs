//! The version rule: the same major works, at the lower minor; another major does not.

use serde::{Deserialize, Serialize};

/// `[major, minor]` on the wire.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(from = "(u16, u16)", into = "(u16, u16)")]
pub struct Version {
    pub major: u16,
    pub minor: u16,
}

impl From<(u16, u16)> for Version {
    fn from((major, minor): (u16, u16)) -> Self {
        Version { major, minor }
    }
}

impl From<Version> for (u16, u16) {
    fn from(v: Version) -> Self {
        (v.major, v.minor)
    }
}

/// The version this crate speaks.
pub const CURRENT: Version = Version { major: 1, minor: 0 };

/// The two sides have no major in common.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Mismatch {
    pub ours: Version,
    pub theirs: Version,
}

impl Version {
    /// The version two peers speak together: the lower minor of a shared major.
    pub fn negotiate(self, other: Version) -> Result<Version, Mismatch> {
        if self.major == other.major {
            Ok(Version {
                major: self.major,
                minor: self.minor.min(other.minor),
            })
        } else {
            Err(Mismatch {
                ours: self,
                theirs: other,
            })
        }
    }
}
