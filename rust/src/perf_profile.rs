// perf_profile.rs - M0-style interface profile resolver for OplusPerf.
//
// v1 -> v4 is strictly append-only: codes 1..169 are identical, and v2/v3/v4
// append 170..174. The profile decides the reserved getInterfaceVersion /
// getInterfaceHash answers and whether the appended codes are accepted.
// No system property is used: the signal is the VINTF manifest version and
// the presence of the versioned NDK backend library on the filesystem.

use std::path::Path;
use std::sync::OnceLock;

pub const V1_HASH: &str = "a1051705ca91eedbba19076e9adacaae43014172";
pub const V2_HASH: &str = "acb8b4f9dbecfc3818e1b9e0e203b191d2ba7648";
pub const V3_HASH: &str = "1793a46921374981ed904d7581de10c119cca919";
pub const V4_HASH: &str = "6a6f34d4515f604c20473b63e9ccc7a379be93c3";

pub const MANIFEST_ODM: &str = "/odm/etc/vintf/manifest/manifest_performance_aidl.xml";
pub const MANIFEST_VENDOR: &str = "/vendor/etc/vintf/manifest/manifest_performance_aidl.xml";
pub const V4_LIB_ODM: &str = "/odm/lib64/vendor.oplus.hardware.performance-V4-ndk.so";
pub const V4_LIB_VENDOR: &str = "/vendor/lib64/vendor.oplus.hardware.performance-V4-ndk.so";
pub const V4_LIB_SYSTEM: &str = "/system/lib64/vendor.oplus.hardware.performance-V4-ndk.so";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Profile {
    V1,
    V2,
    V3,
    V4,
    /// No usable filesystem signal: stay on the frozen v1 base rather than
    /// claiming appended methods we cannot prove are present.
    Unknown,
}

impl Profile {
    pub fn version(self) -> i32 {
        match self {
            Self::V1 | Self::Unknown => 1,
            Self::V2 => 2,
            Self::V3 => 3,
            Self::V4 => 4,
        }
    }

    pub fn hash(self) -> &'static str {
        match self {
            Self::V1 | Self::Unknown => V1_HASH,
            Self::V2 => V2_HASH,
            Self::V3 => V3_HASH,
            Self::V4 => V4_HASH,
        }
    }

    /// Codes 170-174 are only legal on the v4 backend.
    pub fn appended_enabled(self) -> bool {
        self == Self::V4
    }
}

/// Pure resolver for the unit tests.
///
/// `manifest_version` is the `<version>` parsed from whichever VINTF manifest
/// exists; `v4_lib` is whether any V4 NDK backend is present on disk.
pub fn profile_from(manifest_version: Option<i32>, v4_lib: bool) -> Profile {
    if v4_lib || manifest_version == Some(4) {
        Profile::V4
    } else {
        match manifest_version {
            Some(3) => Profile::V3,
            Some(2) => Profile::V2,
            Some(1) => Profile::V1,
            _ => Profile::Unknown,
        }
    }
}

fn version_from(text: &str) -> Option<i32> {
    let start = text.find("<version>")? + "<version>".len();
    let end = start + text[start..].find("</version>")?;
    text[start..end].trim().parse::<i32>().ok()
}

/// Read the filesystem signals. A manifest path that exists but is unreadable
/// still counts as present, matching the charger M0 resolver.
pub fn detect() -> Profile {
    let manifest_version = [MANIFEST_ODM, MANIFEST_VENDOR]
        .iter()
        .find(|p| Path::new(p).exists())
        .and_then(|p| std::fs::read_to_string(p).ok())
        .and_then(|text| version_from(&text));

    let v4_lib = [V4_LIB_ODM, V4_LIB_VENDOR, V4_LIB_SYSTEM]
        .iter()
        .any(|p| Path::new(p).exists());

    profile_from(manifest_version, v4_lib)
}

static CURRENT: OnceLock<Profile> = OnceLock::new();

pub fn current() -> &'static Profile {
    CURRENT.get_or_init(detect)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn v1_layout_stays_v1() {
        let p = profile_from(Some(1), false);
        assert_eq!(p.version(), 1);
        assert_eq!(p.hash(), V1_HASH);
        assert!(!p.appended_enabled());
    }

    #[test]
    fn v4_manifest_or_lib_selects_v4() {
        let a = profile_from(Some(4), false);
        let b = profile_from(None, true);
        assert_eq!(a, Profile::V4);
        assert_eq!(b, Profile::V4);
        assert_eq!(a.version(), 4);
        assert_eq!(a.hash(), V4_HASH);
        assert!(a.appended_enabled());
    }

    #[test]
    fn intermediate_versions_keep_their_hashes() {
        assert_eq!(profile_from(Some(2), false).hash(), V2_HASH);
        assert_eq!(profile_from(Some(3), false).hash(), V3_HASH);
        assert!(!profile_from(Some(3), false).appended_enabled());
    }

    #[test]
    fn no_signals_default_to_frozen_v1() {
        let p = profile_from(None, false);
        assert_eq!(p, Profile::Unknown);
        assert_eq!(p.version(), 1);
        assert_eq!(p.hash(), V1_HASH);
    }
}
