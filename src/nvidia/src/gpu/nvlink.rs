//! Multi-architecture NVLink 1.0–5.0 capabilities and link-state descriptors for NVIDIA 580.178.04
//! (Pascal GP100 through Blackwell GB100/GB202), plus exact `NV2080_CTRL_CMD_NVLINK_GET_NVLINK_CAPS`
//! (`0x20803001`, 48 bytes) encoding verified against stock Tesla V100-SXM2 (`0000:1a:00.0`).
use super::chip_arch::ArchFamily;
use nv_rs_abi::NvStatus;

/// `NV2080_CTRL_CMD_NVLINK_GET_NVLINK_CAPS` parameter block size (48 bytes).
pub const CAPS_PARAMS_BYTES: usize = 48;

/// NVLink protocol version (`NV2080_CTRL_NVLINK_CAPS_NVLINK_VERSION_*`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum NvlinkVersion {
    None = 0,
    V1_0 = 1,
    V2_0 = 2,
    V2_2 = 3,
    V3_0 = 4,
    V3_1 = 5,
    V4_0 = 6,
    V5_0 = 7,
}

/// Hardware NVLink profile for one GPU architecture family.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct NvlinkProfile {
    pub version: NvlinkVersion,
    pub max_links: u8,
    pub caps_tbl: u32,
}

impl NvlinkProfile {
    /// Exact `_nv047202rm` (`NV2080_CTRL_CMD_NVLINK_GET_NVLINK_CAPS`, `0x20803001`) `capsTbl`
    /// bitmask for a given NVLink protocol version when `bEnabled` (`KernelNvlink+0x288`) is set.
    pub const fn caps_tbl_for_version(version: NvlinkVersion, enabled: bool) -> u32 {
        let mut lo: u32 = match version {
            NvlinkVersion::None => return 0,
            NvlinkVersion::V1_0 => 0x0f,
            _ => 0x1f,
        };
        let mut hi: u32 = match version {
            NvlinkVersion::None => 0,
            NvlinkVersion::V1_0 | NvlinkVersion::V2_0 | NvlinkVersion::V2_2 => 0x01,
            NvlinkVersion::V3_0 | NvlinkVersion::V3_1 | NvlinkVersion::V4_0 => 0x05,
            NvlinkVersion::V5_0 => 0x03,
        };
        if enabled {
            hi |= 0x10;
        }
        lo |= hi << 8;
        lo
    }

    /// Returns the NVLink hardware profile for `family`, verified against `_nv047202rm`.
    pub const fn for_family(family: ArchFamily) -> Self {
        match family {
            ArchFamily::Maxwell1 | ArchFamily::Maxwell2 | ArchFamily::Ada => Self {
                version: NvlinkVersion::None,
                max_links: 0,
                caps_tbl: 0,
            },
            ArchFamily::Pascal => Self {
                version: NvlinkVersion::V1_0,
                max_links: 4,
                caps_tbl: Self::caps_tbl_for_version(NvlinkVersion::V1_0, true), // 0x110f
            },
            // Verified on physical Tesla V100-SXM2 (`0000:1a:00.0`) & `_nv047202rm`:
            // capsTbl=0x111f, version=2.0 (0x02020202), 6 links (mask 0x3f).
            ArchFamily::Volta => Self {
                version: NvlinkVersion::V2_0,
                max_links: 6,
                caps_tbl: Self::caps_tbl_for_version(NvlinkVersion::V2_0, true), // 0x111f
            },
            ArchFamily::Turing => Self {
                version: NvlinkVersion::V2_2,
                max_links: 2,
                caps_tbl: Self::caps_tbl_for_version(NvlinkVersion::V2_2, true), // 0x111f
            },
            ArchFamily::Ampere => Self {
                version: NvlinkVersion::V3_0,
                max_links: 12,
                caps_tbl: Self::caps_tbl_for_version(NvlinkVersion::V3_0, true), // 0x151f
            },
            ArchFamily::Hopper => Self {
                version: NvlinkVersion::V4_0,
                max_links: 18,
                caps_tbl: Self::caps_tbl_for_version(NvlinkVersion::V4_0, true), // 0x151f
            },
            ArchFamily::Blackwell1 | ArchFamily::Blackwell2 => Self {
                version: NvlinkVersion::V5_0,
                max_links: 18,
                caps_tbl: Self::caps_tbl_for_version(NvlinkVersion::V5_0, true), // 0x131f
            },
        }
    }
}

/// Encodes `NV2080_CTRL_CMD_NVLINK_GET_NVLINK_CAPS` (`0x20803001`, 48 bytes).
///
/// Matches observed stock Tesla V100-SXM2 layout:
/// - `+0x00`: `capsTbl` (u32)
/// - `+0x04`: `[lowestNvlinkVer, highestNvlinkVer, lowestNciVer, highestNciVer]` (4 x u8)
/// - `+0x08`: `discoveredLinkMask` (legacy u32)
/// - `+0x0c`: `enabledLinkMask` (legacy u32)
/// - `+0x10`: `discoveredLinkMask` bitmask (`len: u32, pad: u32, mask: u64`)
/// - `+0x20`: `enabledLinkMask` bitmask (`len: u32, pad: u32, mask: u64`)
pub fn encode_caps(
    profile: NvlinkProfile,
    discovered_mask: u64,
    enabled_mask: u64,
    out: &mut [u8],
) -> NvStatus {
    if out.len() < CAPS_PARAMS_BYTES {
        return NvStatus(0x3a);
    }
    for b in out.iter_mut() {
        *b = core::hint::black_box(0);
    }
    let ver = profile.version as u8;
    let ver_word = u32::from_le_bytes([ver, ver, ver, ver]);
    let put32 = |buf: &mut [u8], off: usize, v: u32| {
        buf[off..off + 4].copy_from_slice(&v.to_le_bytes());
    };
    let put64 = |buf: &mut [u8], off: usize, v: u64| {
        buf[off..off + 8].copy_from_slice(&v.to_le_bytes());
    };
    put32(out, 0x00, profile.caps_tbl);
    put32(out, 0x04, ver_word);
    put32(out, 0x08, discovered_mask as u32);
    put32(out, 0x0c, enabled_mask as u32);
    if discovered_mask != 0 {
        put32(out, 0x10, 1);
        put64(out, 0x18, discovered_mask);
    }
    if enabled_mask != 0 {
        put32(out, 0x20, 1);
        put64(out, 0x28, enabled_mask);
    }
    NvStatus::OK
}

/// Encodes `NV2080_CTRL_CMD_NVLINK_GET_NVLINK_STATUS` (`0x20803002`, 13344 bytes)
/// header fields (`enabledLinkMask` u32 at `+0x00` and `NV2080_CTRL_NVLINK_LINK_MASK`
/// `{ len: u32, pad: u32, mask: u64 }` at `+0x08`).
pub fn encode_status(enabled_mask: u64, out: &mut [u8]) -> NvStatus {
    if out.len() < 24 {
        return NvStatus(0x3a);
    }
    for b in out.iter_mut() {
        *b = core::hint::black_box(0);
    }
    out[0x00..0x04].copy_from_slice(&(enabled_mask as u32).to_le_bytes());
    if enabled_mask != 0 {
        out[0x08..0x0c].copy_from_slice(&1u32.to_le_bytes());
        out[0x10..0x18].copy_from_slice(&enabled_mask.to_le_bytes());
    }
    NvStatus::OK
}

/// Per-link stride (`0x108` bytes = `0x42` dwords) in `NV2080_CTRL_CMD_NVLINK_GET_ERR_INFO`
/// (`0x20803003`, `_nv057754rm`).
pub const ERR_INFO_LINK_STRIDE: usize = 0x108;

/// Unpacks the 4-bit per-link error flag word returned by `_nv047337rm` into the 4 consecutive
/// boolean bytes at `params + 0x20 + link * 0x108` matching `_nv057754rm` (`0x20803003`).
pub const fn unpack_err_info_flags(err_flags: u32) -> [u8; 4] {
    [
        (err_flags & 1) as u8,
        ((err_flags >> 1) & 1) as u8,
        ((err_flags >> 2) & 1) as u8,
        ((err_flags >> 3) & 1) as u8,
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn gv100_nvlink_caps_matches_stock_sxm2_words() {
        let mut buf = [0xa5u8; CAPS_PARAMS_BYTES];
        let st = encode_caps(
            NvlinkProfile::for_family(ArchFamily::Volta),
            0x3f,
            0x3f,
            &mut buf,
        );
        assert_eq!(st, NvStatus::OK);
        let words: [u32; 12] =
            core::array::from_fn(|i| u32::from_le_bytes(buf[4 * i..4 * i + 4].try_into().unwrap()));
        assert_eq!(
            words,
            [
                0x111f,
                0x0202_0202,
                0x3f,
                0x3f,
                0x1,
                0x0,
                0x3f,
                0x0,
                0x1,
                0x0,
                0x3f,
                0x0,
            ]
        );
    }

    #[test]
    fn multi_arch_nvlink_profiles_cover_pascal_through_blackwell() {
        assert_eq!(NvlinkProfile::for_family(ArchFamily::Maxwell2).max_links, 0);
        assert_eq!(NvlinkProfile::for_family(ArchFamily::Pascal).max_links, 4);
        assert_eq!(
            NvlinkProfile::for_family(ArchFamily::Pascal).caps_tbl,
            0x110f
        );
        assert_eq!(NvlinkProfile::for_family(ArchFamily::Volta).max_links, 6);
        assert_eq!(
            NvlinkProfile::for_family(ArchFamily::Volta).caps_tbl,
            0x111f
        );
        assert_eq!(NvlinkProfile::for_family(ArchFamily::Ampere).max_links, 12);
        assert_eq!(
            NvlinkProfile::for_family(ArchFamily::Ampere).caps_tbl,
            0x151f
        );
        assert_eq!(NvlinkProfile::for_family(ArchFamily::Hopper).max_links, 18);
        assert_eq!(
            NvlinkProfile::for_family(ArchFamily::Hopper).caps_tbl,
            0x151f
        );
        assert_eq!(
            NvlinkProfile::for_family(ArchFamily::Blackwell1).version,
            NvlinkVersion::V5_0
        );
        assert_eq!(
            NvlinkProfile::for_family(ArchFamily::Blackwell1).caps_tbl,
            0x131f
        );
        assert_eq!(unpack_err_info_flags(0b0000), [0, 0, 0, 0]);
        assert_eq!(unpack_err_info_flags(0b1011), [1, 1, 0, 1]);
        assert_eq!(unpack_err_info_flags(0xffff_fff5), [1, 0, 1, 0]);
        let mut status_buf = [0xffu8; 24];
        assert_eq!(encode_status(0, &mut status_buf), NvStatus::OK);
        assert_eq!(status_buf, [0u8; 24]);
    }
}
