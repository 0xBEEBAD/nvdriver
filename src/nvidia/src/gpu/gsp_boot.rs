//! GSP-RM WPR2 metadata (`GspFwWprMeta`) and LIBOS memory region boot arguments
//! (`LibosMemoryRegionInitArgument`) for Turing (TU10x), Ampere (GA10x), Ada (AD10x),
//! Hopper (GH100), and Blackwell (GB10x/GB20x).
//!
//! Layout and top-down WPR2 address math are verified directly against
//! `nv-kernel.o_binary` (580.178.04):
//! - `_nv041392rm` (`kgspInitWprMeta_TU102`: Turing / Ampere / Ada)
//! - `_nv041391rm` (`kgspInitWprMeta_GH100`: Hopper / Blackwell)

pub const GSP_FW_WPR_META_MAGIC: u64 = 0xdc3a_ae21_371a_60b3;
pub const GSP_FW_WPR_META_REVISION: u64 = 1;
pub const GSP_FW_WPR_META_VERIFIED: u64 = 0xa0a0_a0a0_a0a0_a0a0;

pub const GSP_FW_WPR_META_FLAG_BOOST_CLOCKS: u8 = 1 << 0;
pub const GSP_FW_WPR_META_FLAG_SRIOV_ENABLED: u8 = 1 << 2;

/// Default VGA workspace reservation (1 MiB) when display is absent or unmapped (`_nv041392rm`).
pub const DEFAULT_VGA_WORKSPACE_SIZE: u64 = 0x10_0000;
/// Hopper/Blackwell VGA workspace reservation (128 KiB, `_nv041391rm` `puVar1[0x18] = 0x20000`).
pub const GH100_VGA_WORKSPACE_SIZE: u64 = 0x2_0000;
/// Fixed 1 MiB WPR2 metadata / alignment guard below `gsp_fw_heap_offset` (`_nv041392rm`).
pub const WPR2_META_GUARD_SIZE: u64 = 0x10_0000;

/// 256-byte `GspFwWprMeta` handoff structure shared between CPU-RM, Booter/FSP, and GSP-RM.
///
/// Field offsets match `puVar1[0..32]` in `_nv041392rm` and `_nv041391rm`.
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct GspFwWprMeta {
    pub magic: u64,                         // +0x00
    pub revision: u64,                      // +0x08
    pub sysmem_addr_of_radix3_elf: u64,     // +0x10
    pub size_of_radix3_elf: u64,            // +0x18
    pub sysmem_addr_of_bootloader: u64,     // +0x20
    pub size_of_bootloader: u64,            // +0x28
    pub bootloader_code_offset: u64,        // +0x30
    pub bootloader_data_offset: u64,        // +0x38
    pub bootloader_manifest_offset: u64,    // +0x40
    pub sysmem_addr_of_signature: u64,      // +0x48
    pub size_of_signature: u64,             // +0x50
    pub gsp_fw_rsvd_start: u64,             // +0x58
    pub non_wpr_heap_offset: u64,           // +0x60
    pub non_wpr_heap_size: u64,             // +0x68
    pub gsp_fw_wpr_start: u64,              // +0x70
    pub gsp_fw_heap_offset: u64,            // +0x78
    pub gsp_fw_heap_size: u64,              // +0x80
    pub gsp_fw_offset: u64,                 // +0x88
    pub boot_bin_offset: u64,               // +0x90
    pub frts_offset: u64,                   // +0x98
    pub frts_size: u64,                     // +0xa0
    pub gsp_fw_wpr_end: u64,                // +0xa8
    pub fb_size: u64,                       // +0xb0
    pub vga_workspace_offset: u64,          // +0xb8
    pub vga_workspace_size: u64,            // +0xc0
    pub boot_count: u64,                    // +0xc8
    pub partition_rpc_padding: [u32; 4],    // +0xd0
    pub sysmem_addr_of_crash_report: u64,   // +0xe0
    pub size_of_crash_report: u32,          // +0xe8
    pub ls_ucode_version: u32,              // +0xec
    pub gsp_fw_heap_vf_partition_count: u8, // +0xf0
    pub flags: u8,                          // +0xf1
    pub padding: [u8; 2],                   // +0xf2
    pub pmu_reserved_size: u32,             // +0xf4
    pub verified: u64,                      // +0xf8
}

const _: () = assert!(core::mem::size_of::<GspFwWprMeta>() == 256);

impl GspFwWprMeta {
    pub const fn zeroed() -> Self {
        Self {
            magic: 0,
            revision: 0,
            sysmem_addr_of_radix3_elf: 0,
            size_of_radix3_elf: 0,
            sysmem_addr_of_bootloader: 0,
            size_of_bootloader: 0,
            bootloader_code_offset: 0,
            bootloader_data_offset: 0,
            bootloader_manifest_offset: 0,
            sysmem_addr_of_signature: 0,
            size_of_signature: 0,
            gsp_fw_rsvd_start: 0,
            non_wpr_heap_offset: 0,
            non_wpr_heap_size: 0,
            gsp_fw_wpr_start: 0,
            gsp_fw_heap_offset: 0,
            gsp_fw_heap_size: 0,
            gsp_fw_offset: 0,
            boot_bin_offset: 0,
            frts_offset: 0,
            frts_size: 0,
            gsp_fw_wpr_end: 0,
            fb_size: 0,
            vga_workspace_offset: 0,
            vga_workspace_size: 0,
            boot_count: 0,
            partition_rpc_padding: [0; 4],
            sysmem_addr_of_crash_report: 0,
            size_of_crash_report: 0,
            ls_ucode_version: 0,
            gsp_fw_heap_vf_partition_count: 0,
            flags: 0,
            padding: [0; 2],
            pmu_reserved_size: 0,
            verified: 0,
        }
    }

    pub const fn is_verified(&self) -> bool {
        self.magic == GSP_FW_WPR_META_MAGIC
            && self.revision == GSP_FW_WPR_META_REVISION
            && self.verified == GSP_FW_WPR_META_VERIFIED
    }

    /// Serializes this 256-byte `GspFwWprMeta` in little-endian wire layout into `out`.
    pub fn write_le_bytes(&self, out: &mut [u8]) -> Option<usize> {
        if out.len() < 256 {
            return None;
        }
        let put64 = |buf: &mut [u8], off: usize, v: u64| {
            buf[off..off + 8].copy_from_slice(&v.to_le_bytes());
        };
        let put32 = |buf: &mut [u8], off: usize, v: u32| {
            buf[off..off + 4].copy_from_slice(&v.to_le_bytes());
        };
        put64(out, 0x00, self.magic);
        put64(out, 0x08, self.revision);
        put64(out, 0x10, self.sysmem_addr_of_radix3_elf);
        put64(out, 0x18, self.size_of_radix3_elf);
        put64(out, 0x20, self.sysmem_addr_of_bootloader);
        put64(out, 0x28, self.size_of_bootloader);
        put64(out, 0x30, self.bootloader_code_offset);
        put64(out, 0x38, self.bootloader_data_offset);
        put64(out, 0x40, self.bootloader_manifest_offset);
        put64(out, 0x48, self.sysmem_addr_of_signature);
        put64(out, 0x50, self.size_of_signature);
        put64(out, 0x58, self.gsp_fw_rsvd_start);
        put64(out, 0x60, self.non_wpr_heap_offset);
        put64(out, 0x68, self.non_wpr_heap_size);
        put64(out, 0x70, self.gsp_fw_wpr_start);
        put64(out, 0x78, self.gsp_fw_heap_offset);
        put64(out, 0x80, self.gsp_fw_heap_size);
        put64(out, 0x88, self.gsp_fw_offset);
        put64(out, 0x90, self.boot_bin_offset);
        put64(out, 0x98, self.frts_offset);
        put64(out, 0xa0, self.frts_size);
        put64(out, 0xa8, self.gsp_fw_wpr_end);
        put64(out, 0xb0, self.fb_size);
        put64(out, 0xb8, self.vga_workspace_offset);
        put64(out, 0xc0, self.vga_workspace_size);
        put64(out, 0xc8, self.boot_count);
        put32(out, 0xd0, self.partition_rpc_padding[0]);
        put32(out, 0xd4, self.partition_rpc_padding[1]);
        put32(out, 0xd8, self.partition_rpc_padding[2]);
        put32(out, 0xdc, self.partition_rpc_padding[3]);
        put64(out, 0xe0, self.sysmem_addr_of_crash_report);
        put32(out, 0xe8, self.size_of_crash_report);
        put32(out, 0xec, self.ls_ucode_version);
        out[0xf0] = self.gsp_fw_heap_vf_partition_count;
        out[0xf1] = self.flags;
        out[0xf2] = self.padding[0];
        out[0xf3] = self.padding[1];
        put32(out, 0xf4, self.pmu_reserved_size);
        put64(out, 0xf8, self.verified);
        Some(256)
    }
}

/// Inputs for computing Turing/Ampere/Ada WPR2 metadata (`_nv041392rm`).
#[derive(Clone, Copy, Debug)]
pub struct Tu102WprInputs {
    pub fb_size: u64,
    /// Optional VBIOS-reported VGA workspace base (if `None`, defaults to `fb_size - 1 MiB`).
    pub vga_workspace_offset: Option<u64>,
    /// Optional FB region cap below VGA workspace (from `MemoryManager + 0x328`).
    pub fb_cap_offset: Option<u64>,
    /// Reserved size above `gsp_fw_wpr_end` (`_nv041361rm`).
    pub top_reserved_size: u64,
    pub frts_size: u64,
    pub sysmem_addr_of_radix3_elf: u64,
    pub size_of_radix3_elf: u64,
    pub sysmem_addr_of_bootloader: u64,
    pub size_of_bootloader: u64,
    pub bootloader_code_offset: u64,
    pub bootloader_data_offset: u64,
    pub bootloader_manifest_offset: u64,
    pub sysmem_addr_of_signature: u64,
    pub size_of_signature: u64,
    pub non_wpr_heap_size: u64,
    pub gsp_fw_heap_size: u64,
    pub sysmem_addr_of_crash_report: u64,
    pub size_of_crash_report: u32,
    pub vgpu_host: bool,
    pub boost_clocks: bool,
}

/// Exact Turing/Ampere/Ada top-down WPR2 layout calculation matching `_nv041392rm`.
pub fn init_wpr_meta_tu102(inp: &Tu102WprInputs) -> Option<GspFwWprMeta> {
    let mut m = GspFwWprMeta::zeroed();
    m.fb_size = inp.fb_size;

    let (vga_off, vga_sz) = match inp.vga_workspace_offset {
        Some(off) if off >= inp.fb_size.saturating_sub(DEFAULT_VGA_WORKSPACE_SIZE) => {
            (off, inp.fb_size.saturating_sub(off))
        }
        Some(_) => (
            inp.fb_size.checked_sub(GH100_VGA_WORKSPACE_SIZE)?,
            GH100_VGA_WORKSPACE_SIZE,
        ),
        None => (
            inp.fb_size.checked_sub(DEFAULT_VGA_WORKSPACE_SIZE)?,
            DEFAULT_VGA_WORKSPACE_SIZE,
        ),
    };
    m.vga_workspace_offset = vga_off;
    m.vga_workspace_size = vga_sz;

    let mut top = vga_off;
    if let Some(cap) = inp.fb_cap_offset {
        if cap < top {
            top = cap;
        }
    }

    // `_nv041392rm` exact downward alignment sequence:
    //   gspFwWprEnd    = (top - top_reserved_size) & !0x1_ffff       (128 KiB)
    //   frtsOffset     = gspFwWprEnd - frtsSize
    //   bootBinOffset  = (frtsOffset - sizeOfBootloader) & !0xfff    (4 KiB)
    //   gspFwOffset    = (bootBinOffset - sizeOfRadix3Elf) & !0xffff (64 KiB)
    //   nonWprHeapSize = (nonWprHeapSize + 0xf_ffff) & !0xf_ffff     (1 MiB up)
    //   gspFwHeapOffset= (gspFwOffset - gspFwHeapSize) & !0xf_ffff   (1 MiB)
    //   gspFwHeapSize  = (gspFwOffset - gspFwHeapOffset) & !0xf_ffff (1 MiB)
    //   gspFwWprStart  = gspFwHeapOffset - 0x10_0000
    //   nonWprHeapOff  = gspFwWprStart - nonWprHeapSize
    //   gspFwRsvdStart = nonWprHeapOff
    m.gsp_fw_wpr_end = top.checked_sub(inp.top_reserved_size)? & !0x1_ffff;
    m.frts_size = inp.frts_size;
    m.frts_offset = m.gsp_fw_wpr_end.checked_sub(inp.frts_size)?;

    m.size_of_bootloader = inp.size_of_bootloader;
    m.boot_bin_offset = m.frts_offset.checked_sub(inp.size_of_bootloader)? & !0xfff;

    m.size_of_radix3_elf = inp.size_of_radix3_elf;
    m.gsp_fw_offset = m.boot_bin_offset.checked_sub(inp.size_of_radix3_elf)? & !0xffff;

    let non_wpr_sz = inp.non_wpr_heap_size.checked_add(0xf_ffff)? & !0xf_ffff;
    m.non_wpr_heap_size = non_wpr_sz;

    m.gsp_fw_heap_offset = m.gsp_fw_offset.checked_sub(inp.gsp_fw_heap_size)? & !0xf_ffff;
    m.gsp_fw_heap_size = m.gsp_fw_offset.checked_sub(m.gsp_fw_heap_offset)? & !0xf_ffff;

    m.gsp_fw_wpr_start = m.gsp_fw_heap_offset.checked_sub(WPR2_META_GUARD_SIZE)?;
    m.non_wpr_heap_offset = m.gsp_fw_wpr_start.checked_sub(non_wpr_sz)?;
    m.gsp_fw_rsvd_start = m.non_wpr_heap_offset;

    m.sysmem_addr_of_radix3_elf = inp.sysmem_addr_of_radix3_elf;
    m.sysmem_addr_of_bootloader = inp.sysmem_addr_of_bootloader;
    m.bootloader_code_offset = inp.bootloader_code_offset;
    m.bootloader_data_offset = inp.bootloader_data_offset;
    m.bootloader_manifest_offset = inp.bootloader_manifest_offset;
    m.sysmem_addr_of_signature = inp.sysmem_addr_of_signature;
    m.size_of_signature = inp.size_of_signature;
    m.sysmem_addr_of_crash_report = inp.sysmem_addr_of_crash_report;
    m.size_of_crash_report = inp.size_of_crash_report;
    m.gsp_fw_heap_vf_partition_count = if inp.vgpu_host { 0x20 } else { 0 };
    if inp.boost_clocks {
        m.flags |= GSP_FW_WPR_META_FLAG_BOOST_CLOCKS;
    }

    m.revision = GSP_FW_WPR_META_REVISION;
    m.magic = GSP_FW_WPR_META_MAGIC;
    Some(m)
}

/// Inputs for Hopper/Blackwell FSP-booted WPR2 metadata (`_nv041391rm`).
#[derive(Clone, Copy, Debug)]
pub struct Gh100WprInputs {
    pub pmu_reserved_size: u32,
    pub sysmem_addr_of_radix3_elf: u64,
    pub size_of_radix3_elf: u64,
    pub sysmem_addr_of_bootloader: u64,
    pub size_of_bootloader: u64,
    pub bootloader_code_offset: u64,
    pub bootloader_data_offset: u64,
    pub bootloader_manifest_offset: u64,
    pub sysmem_addr_of_signature: u64,
    pub size_of_signature: u64,
    pub non_wpr_heap_size: u64,
    pub gsp_fw_heap_size: u64,
    pub frts_size: u64,
    pub vf_partition_count: u8,
    pub sysmem_addr_of_crash_report: u64,
    pub size_of_crash_report: u32,
    pub sriov_enabled: bool,
}

/// Exact Hopper/Blackwell WPR2 metadata initializer matching `_nv041391rm`.
pub fn init_wpr_meta_gh100(inp: &Gh100WprInputs) -> GspFwWprMeta {
    let mut m = GspFwWprMeta::zeroed();
    m.vga_workspace_size = GH100_VGA_WORKSPACE_SIZE;
    m.pmu_reserved_size = inp.pmu_reserved_size;
    m.size_of_bootloader = inp.size_of_bootloader;
    m.sysmem_addr_of_bootloader = inp.sysmem_addr_of_bootloader;
    m.size_of_radix3_elf = inp.size_of_radix3_elf;
    m.sysmem_addr_of_radix3_elf = inp.sysmem_addr_of_radix3_elf;
    m.bootloader_code_offset = inp.bootloader_code_offset;
    m.bootloader_data_offset = inp.bootloader_data_offset;
    m.bootloader_manifest_offset = inp.bootloader_manifest_offset;
    m.sysmem_addr_of_signature = inp.sysmem_addr_of_signature;
    m.size_of_signature = inp.size_of_signature;
    m.non_wpr_heap_size = inp.non_wpr_heap_size;
    m.gsp_fw_heap_size = inp.gsp_fw_heap_size;
    m.frts_size = inp.frts_size;
    m.gsp_fw_heap_vf_partition_count = inp.vf_partition_count;
    m.sysmem_addr_of_crash_report = inp.sysmem_addr_of_crash_report;
    m.size_of_crash_report = inp.size_of_crash_report;
    m.revision = GSP_FW_WPR_META_REVISION;
    m.magic = GSP_FW_WPR_META_MAGIC;
    if inp.sriov_enabled {
        m.flags |= GSP_FW_WPR_META_FLAG_SRIOV_ENABLED;
    }
    m
}

/// Exact Blackwell SoC (`GB10B` / `GB20B`) WPR2 metadata initializer matching `_nv041390rm`.
///
/// Calls `init_wpr_meta_gh100` (`_nv041391rm`) and then zeroes `vga_workspace_size` (`+0xc0`),
/// `pmu_reserved_size` (`+0xf4`), and `non_wpr_heap_size` (`+0x68`).
pub fn init_wpr_meta_gb10b(inp: &Gh100WprInputs) -> GspFwWprMeta {
    let mut m = init_wpr_meta_gh100(inp);
    m.vga_workspace_size = 0;
    m.pmu_reserved_size = 0;
    m.non_wpr_heap_size = 0;
    m
}

/// Exact GSP-RM WPR heap size calculation matching `_nv041332rm` (`kgspCalculateWprHeapSize`).
///
/// When `override_mb != 0`, clamps `override_mb` into `[min_mb, min(max_mb, cap_mb)]` and returns
/// bytes (`<< 20`). Otherwise computes:
/// `fb_scale = (((fb_size + 0x3fff_ffff) >> 30) * 0x18000 + 0xf_ffff) & !0xf_ffff`,
/// adds `0x600_0000 + extra_bytes + vgpu_extra_bytes`, and clamps to `[min_mb << 20, cap_mb << 20]`.
pub const fn calculate_wpr_heap_size(
    fb_size: u64,
    override_mb: u32,
    min_mb: u32,
    max_mb: u32,
    cap_mb: u32,
    extra_bytes: u32,
    vgpu_extra_bytes: u32,
) -> u64 {
    if override_mb != 0 {
        let upper = if (max_mb as u64) < (cap_mb as u64) {
            max_mb
        } else {
            cap_mb
        };
        let clamped = if override_mb > upper {
            upper
        } else if override_mb < min_mb {
            min_mb
        } else {
            override_mb
        };
        return (clamped as u64) << 20;
    }
    let gb_ceil = (fb_size.wrapping_add(0x3fff_ffff) >> 30) as u32;
    let fb_scale = (gb_ceil.wrapping_mul(0x1_8000).wrapping_add(0xf_ffff)) & 0xfff0_0000;
    let raw = (fb_scale
        .wrapping_add(0x0600_0000)
        .wrapping_add(extra_bytes)
        .wrapping_add(vgpu_extra_bytes)) as u64;
    let min_bytes = (min_mb as u64) << 20;
    let mut size = if raw <= min_bytes { min_bytes } else { raw };
    let cap_bytes = (cap_mb as u64) * 0x10_0000;
    if cap_bytes <= size {
        size = cap_bytes;
    }
    size
}

/// Exact GSP-RM WPR2 carveout size calculation matching `_nv041361rm` (`kgspGetCarveoutSize`).
///
/// Returns `(carveout_bytes, carveout_flag_set)` where `carveout_flag_set` corresponds to bit 1
/// (`0x02`) of `GspFwWprMeta.flags` (`+0xf1`).
pub const fn calculate_wpr_carveout_size(
    cfg_word: u32,
    multiplier: u32,
    wpr_component_sum: u64,
) -> (u64, bool) {
    let override_mb = (cfg_word & 0x7fff_ffff) as u64;
    let forced = (cfg_word as i32) < 0;
    if override_mb != 0 {
        if !forced && multiplier == 0 {
            return (0, false);
        }
        return (override_mb << 20, true);
    }
    if multiplier == 0 && !forced {
        return (0, false);
    }
    let total = if multiplier != 0 {
        wpr_component_sum.wrapping_mul(multiplier as u64)
    } else {
        wpr_component_sum
    };
    (total, true)
}

/// 3-level Radix3 page-table geometry matching `_nv041234rm` (`kgspCreateRadix3` `[A]`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct GspRadix3Layout {
    pub num_pages: u64,
    pub lvl0_pages: u64,
    pub lvl1_pages: u64,
    pub lvl2_pages: u64,
    pub pt_bytes: u64,
}

impl GspRadix3Layout {
    /// Computes the exact 3-level Radix3 page-table counts and byte size from `_nv041234rm`.
    /// Returns `None` if `size_bytes == 0` or `lvl0_pages != 1` (`NV_ERR_INVALID_LIMIT = 0x5b`).
    pub const fn compute(size_bytes: u64) -> Option<Self> {
        if size_bytes == 0 {
            return None;
        }
        let num_pages = match size_bytes.checked_add(0xfff) {
            Some(n) => n >> 12,
            None => return None,
        };
        let last = num_pages - 1;
        let lvl0_pages = (last >> 27) + 1;
        if lvl0_pages != 1 {
            return None;
        }
        let lvl1_pages = (last >> 18) + 1;
        let lvl2_pages = (last >> 9) + 1;
        let pt_bytes = (lvl0_pages + lvl1_pages + lvl2_pages) * 0x1000;
        Some(Self {
            num_pages,
            lvl0_pages,
            lvl1_pages,
            lvl2_pages,
            pt_bytes,
        })
    }
}

#[repr(u8)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LibosMemoryRegionKind {
    None = 0,
    Contiguous = 1,
    Radix3 = 2,
}

#[repr(u8)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LibosMemoryRegionLoc {
    None = 0,
    Sysmem = 1,
    Fb = 2,
}

/// 32-byte `LibosMemoryRegionInitArgument` passed to GSP LIBOS at boot.
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LibosMemoryRegionInitArgument {
    pub id8: u64,
    pub pa: u64,
    pub size: u64,
    pub kind: u8,
    pub loc: u8,
    pub reserved: [u8; 6],
}

const _: () = assert!(core::mem::size_of::<LibosMemoryRegionInitArgument>() == 32);

/// Encodes a NUL-terminated ASCII tag (up to 8 bytes) into `LibosMemoryRegionInitArgument::id8`
/// matching `_nv016049rm` / `_nv016050rm` (shifts in non-NUL bytes big-endian and stops at NUL).
pub const fn encode_libos_id8(tag: &[u8]) -> u64 {
    let mut id8 = 0u64;
    let mut i = 0usize;
    let limit = if tag.len() < 8 { tag.len() } else { 8 };
    while i < limit {
        let b = tag[i];
        if b == 0 {
            break;
        }
        id8 = (id8 << 8) | (b as u64);
        i += 1;
    }
    id8
}

impl LibosMemoryRegionInitArgument {
    pub const fn new(
        tag: [u8; 8],
        pa: u64,
        size: u64,
        kind: LibosMemoryRegionKind,
        loc: LibosMemoryRegionLoc,
    ) -> Self {
        Self {
            id8: encode_libos_id8(&tag),
            pa,
            size,
            kind: kind as u8,
            loc: loc as u8,
            reserved: [0; 6],
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tu102_wpr_layout_matches_nv041392rm_alignments() {
        let fb = 16u64 * 1024 * 1024 * 1024; // 16 GiB
        let inp = Tu102WprInputs {
            fb_size: fb,
            vga_workspace_offset: None,
            fb_cap_offset: None,
            top_reserved_size: 0,
            frts_size: 0x10_0000,
            sysmem_addr_of_radix3_elf: 0x1_0000_0000,
            size_of_radix3_elf: 0x260_1234,
            sysmem_addr_of_bootloader: 0x2_0000_0000,
            size_of_bootloader: 0x1_8800,
            bootloader_code_offset: 0x100,
            bootloader_data_offset: 0x8000,
            bootloader_manifest_offset: 0x1_8000,
            sysmem_addr_of_signature: 0x3_0000_0000,
            size_of_signature: 0x1000,
            non_wpr_heap_size: 0x10_0001, // rounds up to 0x20_0000
            gsp_fw_heap_size: 0x800_0000, // 128 MiB
            sysmem_addr_of_crash_report: 0x4_0000_0000,
            size_of_crash_report: 0x4000,
            vgpu_host: false,
            boost_clocks: true,
        };
        let m = init_wpr_meta_tu102(&inp).expect("layout");
        assert_eq!(m.magic, GSP_FW_WPR_META_MAGIC);
        assert_eq!(m.revision, 1);
        assert_eq!(m.vga_workspace_offset, fb - 0x10_0000);
        assert_eq!(m.vga_workspace_size, 0x10_0000);
        assert_eq!(m.gsp_fw_wpr_end & 0x1_ffff, 0);
        assert_eq!(m.boot_bin_offset & 0xfff, 0);
        assert_eq!(m.gsp_fw_offset & 0xffff, 0);
        assert_eq!(m.gsp_fw_heap_offset & 0xf_ffff, 0);
        assert_eq!(m.non_wpr_heap_size, 0x20_0000);
        assert_eq!(m.gsp_fw_wpr_start, m.gsp_fw_heap_offset - 0x10_0000);
        assert_eq!(m.gsp_fw_rsvd_start, m.gsp_fw_wpr_start - 0x20_0000);
        assert_eq!(m.flags, GSP_FW_WPR_META_FLAG_BOOST_CLOCKS);
        assert!(!m.is_verified());
    }

    #[test]
    fn gh100_wpr_meta_matches_nv041391rm() {
        let m = init_wpr_meta_gh100(&Gh100WprInputs {
            pmu_reserved_size: 0x40_0000,
            sysmem_addr_of_radix3_elf: 0x1_2345_0000,
            size_of_radix3_elf: 0x300_0000,
            sysmem_addr_of_bootloader: 0x1_5000_0000,
            size_of_bootloader: 0x2_0000,
            bootloader_code_offset: 0,
            bootloader_data_offset: 0x1_0000,
            bootloader_manifest_offset: 0x1_f000,
            sysmem_addr_of_signature: 0x1_6000_0000,
            size_of_signature: 0x1000,
            non_wpr_heap_size: 0x10_0000,
            gsp_fw_heap_size: 0x800_0000,
            frts_size: 0x10_0000,
            vf_partition_count: 8,
            sysmem_addr_of_crash_report: 0x1_7000_0000,
            size_of_crash_report: 0x8000,
            sriov_enabled: true,
        });
        assert_eq!(m.magic, GSP_FW_WPR_META_MAGIC);
        assert_eq!(m.revision, 1);
        assert_eq!(m.vga_workspace_size, 0x2_0000);
        assert_eq!(m.pmu_reserved_size, 0x40_0000);
        assert_eq!(m.gsp_fw_heap_vf_partition_count, 8);
        assert_eq!(m.flags, GSP_FW_WPR_META_FLAG_SRIOV_ENABLED);
    }

    #[test]
    fn gb10b_wpr_meta_and_radix3_layout_match_580() {
        let inp = Gh100WprInputs {
            pmu_reserved_size: 0x40_0000,
            sysmem_addr_of_radix3_elf: 0x1_2345_0000,
            size_of_radix3_elf: 0x300_0000,
            sysmem_addr_of_bootloader: 0x1_5000_0000,
            size_of_bootloader: 0x2_0000,
            bootloader_code_offset: 0,
            bootloader_data_offset: 0x1_0000,
            bootloader_manifest_offset: 0x1_f000,
            sysmem_addr_of_signature: 0x1_6000_0000,
            size_of_signature: 0x1000,
            non_wpr_heap_size: 0x10_0000,
            gsp_fw_heap_size: 0x800_0000,
            frts_size: 0x10_0000,
            vf_partition_count: 8,
            sysmem_addr_of_crash_report: 0x1_7000_0000,
            size_of_crash_report: 0x8000,
            sriov_enabled: true,
        };
        let m = init_wpr_meta_gb10b(&inp);
        assert_eq!(m.magic, GSP_FW_WPR_META_MAGIC);
        assert_eq!(m.vga_workspace_size, 0);
        assert_eq!(m.pmu_reserved_size, 0);
        assert_eq!(m.non_wpr_heap_size, 0);
        assert_eq!(m.gsp_fw_heap_size, 0x800_0000);

        // 48 MiB ELF -> 12288 pages -> lvl0=1, lvl1=1, lvl2=24 -> 26 * 4 KiB
        let r3 = GspRadix3Layout::compute(0x300_0000).unwrap();
        assert_eq!(r3.num_pages, 12288);
        assert_eq!(r3.lvl0_pages, 1);
        assert_eq!(r3.lvl1_pages, 1);
        assert_eq!(r3.lvl2_pages, 24);
        assert_eq!(r3.pt_bytes, 26 * 0x1000);
        assert!(GspRadix3Layout::compute(0).is_none());
    }

    #[test]
    fn libos_init_arg_encodes_tag_and_fields() {
        let arg = LibosMemoryRegionInitArgument::new(
            *b"LOGINIT\0",
            0x8000_0000,
            0x1_0000,
            LibosMemoryRegionKind::Radix3,
            LibosMemoryRegionLoc::Sysmem,
        );
        // `_nv016049rm` / `_nv016050rm` stops at NUL: 7 bytes shifted, NOT 8.
        assert_eq!(arg.id8, 0x004c_4f47_494e_4954);
        assert_eq!(encode_libos_id8(b"LOGRM\0\0\0"), 0x0000_004c_4f47_524d);
        assert_eq!(arg.kind, 2);
        assert_eq!(arg.loc, 1);
    }

    #[test]
    fn gsp_firmware_chip_family_matches_580_header() {
        assert_eq!(GspFirmwareChipFamily::Tu10x as u32, 1);
        assert_eq!(
            GspFirmwareChipFamily::Ga100.gsp_firmware_name(),
            "gsp_tu10x"
        );
        assert_eq!(
            GspFirmwareChipFamily::Ga10x.gsp_firmware_name(),
            "gsp_ga10x"
        );
        assert_eq!(GspFirmwareChipFamily::Gh100.as_str(), "gh100");
        assert_eq!(GspFirmwareChipFamily::Gb20y as u32, 12);
        assert_eq!(
            GspFirmwareChipFamily::Gb20y.gsp_firmware_name(),
            "gsp_ga10x"
        );
        assert_eq!(GspFirmwareChipFamily::Null.gsp_firmware_name(), "");
    }

    #[test]
    fn gsp_wpr_heap_and_carveout_match_nv041332_and_nv041361() {
        // 16 GiB FB -> 16 * 0x18000 = 0x180000 -> aligned 0x200000 + 0x6000000 = 0x6200000
        assert_eq!(
            calculate_wpr_heap_size(16 << 30, 0, 64, 512, u32::MAX, 0, 0),
            0x0620_0000
        );
        // 80 GiB FB (H100) -> 80 * 0x18000 = 0x780000 -> aligned 0x800000 + 0x6000000 = 0x6800000
        assert_eq!(
            calculate_wpr_heap_size(80 << 30, 0, 64, 512, u32::MAX, 0, 0),
            0x0680_0000
        );
        // Override clamped to [min_mb, max_mb]
        assert_eq!(
            calculate_wpr_heap_size(80 << 30, 32, 64, 512, u32::MAX, 0, 0),
            64 << 20
        );
        assert_eq!(
            calculate_wpr_heap_size(80 << 30, 1024, 64, 512, u32::MAX, 0, 0),
            512 << 20
        );
        // Carveout disabled vs forced vs explicit override
        assert_eq!(calculate_wpr_carveout_size(0, 0, 0x0b00_0000), (0, false));
        assert_eq!(
            calculate_wpr_carveout_size(0x8000_0000, 0, 0x0b00_0000),
            (0x0b00_0000, true)
        );
        assert_eq!(
            calculate_wpr_carveout_size(0, 2, 0x0b00_0000),
            (0x1600_0000, true)
        );
        assert_eq!(
            calculate_wpr_carveout_size(0x8000_0040, 0, 0),
            (0x0400_0000, true)
        );
    }
}

/// Exact 580.178.04 `nv_firmware_chip_family_t` enum from `common/inc/nv-firmware.h`.
#[repr(u32)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GspFirmwareChipFamily {
    Null = 0,
    Tu10x = 1,
    Tu11x = 2,
    Ga100 = 3,
    Ga10x = 4,
    Ad10x = 5,
    Gh100 = 6,
    Gb10x = 8,
    Gb20x = 9,
    Gb10y = 11,
    Gb20y = 12,
}

impl GspFirmwareChipFamily {
    /// Resolves the 580.178.04 `nv_firmware_chip_family_t` from a decoded [`super::chip_arch::BootId`].
    pub const fn from_boot_id(boot: &super::chip_arch::BootId) -> Self {
        use super::chip_arch::ArchFamily;
        let Some(family) = boot.arch_family() else {
            return Self::Null;
        };
        match (family, boot.implementation) {
            (ArchFamily::Turing, 7 | 8) => Self::Tu11x,
            (ArchFamily::Turing, _) => Self::Tu10x,
            (ArchFamily::Ampere, 0) => Self::Ga100,
            (ArchFamily::Ampere, _) => Self::Ga10x,
            (ArchFamily::Ada, _) => Self::Ad10x,
            (ArchFamily::Hopper, _) => Self::Gh100,
            (ArchFamily::Blackwell1, 0xb) => Self::Gb10y,
            (ArchFamily::Blackwell1, _) => Self::Gb10x,
            (ArchFamily::Blackwell2, 0xb) => Self::Gb20y,
            (ArchFamily::Blackwell2, _) => Self::Gb20x,
            _ => Self::Null,
        }
    }

    /// Matches `nv_firmware_chip_family_to_string()` in 580.178.04 `nv-firmware.h`.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Null => "",
            Self::Tu10x => "tu10x",
            Self::Tu11x => "tu11x",
            Self::Ga100 => "ga100",
            Self::Ga10x => "ga10x",
            Self::Ad10x => "ad10x",
            Self::Gh100 => "gh100",
            Self::Gb10x => "gb10x",
            Self::Gb20x => "gb20x",
            Self::Gb10y => "gb10y",
            Self::Gb20y => "gb20y",
        }
    }

    /// Matches `nv_firmware_for_chip_family(NV_FIRMWARE_TYPE_GSP, ...)` in 580.178.04 `nv-firmware.h`.
    pub const fn gsp_firmware_name(self) -> &'static str {
        match self {
            Self::Null => "",
            Self::Tu10x | Self::Tu11x | Self::Ga100 => "gsp_tu10x",
            Self::Ga10x
            | Self::Ad10x
            | Self::Gh100
            | Self::Gb10x
            | Self::Gb20x
            | Self::Gb10y
            | Self::Gb20y => "gsp_ga10x",
        }
    }
}
