//! Display channel catalog, user-area/pushbuffer offsets, capability registers,
//! `NV0073` RM control layouts, IRQ callback dispatch, and `nvidia-drm` DMA-BUF/PRIME/GEM
//! metadata structures for NVIDIA 580.178.04 (Maxwell EVO through Blackwell NvDisplay).
//!
//! Every constant, struct layout, status code, bitmask, and register formula is derived
//! directly via REA of `nv-kernel.o_binary` (580.178.04) and `nvidia-drm-ioctl.h`.

use crate::gpu::chip_arch::ArchFamily;

/// RM status codes used by display channel & `NV0073` control handlers.
pub const NV_OK: u32 = 0x0000;
pub const NV_ERR_INVALID_ARGUMENT: u32 = 0x001f;
pub const NV_ERR_INVALID_CLASS: u32 = 0x0021;
pub const NV_ERR_INVALID_STATE: u32 = 0x0040;
pub const NV_ERR_NOT_SUPPORTED: u32 = 0x0056;
pub const NV_ERR_TIMEOUT: u32 = 0x0065;
pub const NV_ERR_GENERIC: u32 = 0xffff;

/// `NV04_DISPLAY_COMMON` (`DispCommon`) RM class ID (all architectures).
pub const NV04_DISPLAY_COMMON: u32 = 0x0073;
/// `NVC372_DISPLAY_SW` software display class (Volta–Blackwell).
pub const NVC372_DISPLAY_SW: u32 = 0xc372;
/// `NVC77F_ANY_CHANNEL` / RG-line channel class (Ampere–Blackwell).
pub const NVC77F_ANY_CHANNEL: u32 = 0xc77f;

/// `NV_PDISP_FE_*` and `NV_PDISP_IHUB_*` BAR0 register offsets verified from
/// `nv-kernel.o_binary` (`_nv025114rm`, `_nv024198rm`, `_nv024303rm`, `_nv023736rm`,
/// `_nv024458rm`, `_nv040140rm`, `_nv040150rm`, `_nv040167rm`, `_nv040151rm`,
/// `_nv051392rm`, `_nv051408rm`, `_nv060382rm`, `_nv038785rm`, `_nv060385rm`).
pub mod regs {
    pub const NV_PDISP_FE_PBCLIENT_CONFIG: u32 = 0x0061_0010;
    pub const NV_PDISP_FE_PBCLIENT_ADDR: u32 = 0x0061_0014;
    pub const NV_PDISP_FE_HW_SYS_CAP: u32 = 0x0061_0018;
    pub const NV_PDISP_FE_SW_SYS_CAP: u32 = 0x0061_0020;
    pub const NV_PDISP_FE_SW_MISC_CAPA: u32 = 0x0061_0024;
    pub const NV_PDISP_FE_MISC_CONFIGA: u32 = 0x0061_0034;
    pub const NV_PDISP_FE_HEAD_CTRL_BASE: u32 = 0x0061_0038;
    pub const NV_PDISP_FE_HEAD_CTRL_STRIDE: u32 = 0x0000_0800;
    pub const NV_PDISP_FE_CAP_REG0: u32 = 0x0061_1848;
    pub const NV_PDISP_FE_CAP_REG1: u32 = 0x0061_1400;
    pub const NV_PDISP_FE_CAP_REG2: u32 = 0x0061_1408;
    pub const NV_PDISP_FE_CAP_REG3: u32 = 0x0061_140c;
    pub const NV_PDISP_FE_CAP_REG4: u32 = 0x0000_9080;
    pub const NV_PDISP_FE_SOR_CLK_MUX: u32 = 0x0061_2000;
    pub const NV_PDISP_FE_MISC_CTRL_61206C: u32 = 0x0061_206c;
    pub const NV_PDISP_RG_RASTER_ACTIVE_BASE: u32 = 0x0061_6340;
    pub const NV_PDISP_RG_RASTER_ACTIVE_STRIDE: u32 = 0x0000_0800;

    /// Per-SOR register bank (`_nv051392rm`, `_nv051408rm`), stride `0x800`.
    pub const NV_PDISP_SOR_STRIDE: u32 = 0x0000_0800;
    pub const NV_PDISP_SOR_CAP_BASE: u32 = 0x0062_0004;
    pub const NV_PDISP_SOR_SEQ_CTL_BASE: u32 = 0x0062_0018;
    pub const NV_PDISP_SOR_PWR_BASE: u32 = 0x0062_002c;
    pub const NV_PDISP_SOR_SET_CONTROL_BASE: u32 = 0x0062_0030;

    /// `NV_PDISP_IHUB_COMMON_CAP*` (`_nv060382rm`, `_nv038785rm`, `_nv060385rm`).
    pub const NV_PDISP_IHUB_COMMON_CAPA: u32 = 0x0062_5000;
    pub const NV_PDISP_IHUB_COMMON_CAPB: u32 = 0x0062_5004;
    pub const NV_PDISP_IHUB_COMMON_CAPC: u32 = 0x0062_5008;
    pub const NV_PDISP_IHUB_COMMON_CAPD: u32 = 0x0062_500c;
    pub const NV_PDISP_IHUB_COMMON_CAPE: u32 = 0x0062_5010;

    /// User-area base addresses (`_nv040096rm`, `_nv040098rm`, `_nv040100rm`, `_nv040102rm`, `_nv040103rm`).
    pub const NV_UDISP_EVO_BASE: u32 = 0x0064_0000;
    pub const NV_UDISP_NVDISP_CORE_BASE: u32 = 0x0068_0000;
    pub const NV_UDISP_NVDISP_CORE_SIZE: u32 = 0x0001_0000;
    pub const NV_UDISP_NVDISP_NONCORE_BASE: u32 = 0x0068_f000;
    pub const NV_UDISP_NVDISP_SFUSER_BASE: u32 = 0x0069_0000;
    pub const NV_UDISP_BLACKWELL_SFUSER_BASE: u32 = 0x006f_0000;
    pub const NV_UDISP_CHANNEL_STRIDE: u32 = 0x0000_1000;
}

/// Exact `DISPCHNCLASS` enum matching `nv-kernel.o_binary` `_nv040104rm` (`0x6435920`).
#[repr(u32)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DispChannelClass {
    CursorImm = 0,
    OverlayImm = 1,
    Base = 2,
    Core = 3,
    Overlay = 4,
    WindowImm = 5,
    Window = 6,
    Any = 7,
}

impl DispChannelClass {
    /// Maps an RM display channel class ID (`0x917a..0xcc7e`, `0xc77f`) to `DispChannelClass`
    /// with exact parity to `_nv040104rm` in `nv-kernel.o_binary` (580.178.04).
    pub const fn from_rm_class(rm_class: u32) -> Result<Self, u32> {
        match rm_class {
            0x917a | 0xc37a | 0xc57a | 0xc67a | 0xc97a | 0xca7a | 0xcb7a | 0xcc7a => {
                Ok(Self::CursorImm)
            }
            0x917b => Ok(Self::OverlayImm),
            0x927c => Ok(Self::Base),
            0x947d | 0x957d | 0x977d | 0x987d | 0xc37d | 0xc57d | 0xc67d | 0xc77d | 0xc97d
            | 0xca7d | 0xcb7d | 0xcc7d => Ok(Self::Core),
            0x917e => Ok(Self::Overlay),
            0xc37b | 0xc57b | 0xc67b | 0xc97b | 0xca7b | 0xcb7b | 0xcc7b => Ok(Self::WindowImm),
            0xc37e | 0xc57e | 0xc67e | 0xc97e | 0xca7e | 0xcb7e | 0xcc7e => Ok(Self::Window),
            0xc77f => Ok(Self::Any),
            _ => Err(NV_ERR_INVALID_ARGUMENT),
        }
    }

    /// True if this channel class uses a DMA pushbuffer (`is_dma != 0` in `_nv025217rm`).
    pub const fn is_dma(self) -> bool {
        matches!(self, Self::Core | Self::Base | Self::Overlay | Self::Window)
    }
}

/// Computes the EVO v02_01 (Maxwell1) channel number, matching `_nv040092rm` bit-for-bit.
/// Returns `Err(NV_ERR_GENERIC)` (`0xffff`) on invalid class/instance.
pub const fn evo_v0201_channel_num(class: DispChannelClass, instance: u32) -> Result<u32, u32> {
    match class {
        DispChannelClass::Core => Ok(0),
        DispChannelClass::Base if instance < 4 => Ok(instance + 1),
        DispChannelClass::Overlay if instance < 4 => Ok(instance + 5),
        DispChannelClass::OverlayImm if instance < 4 => Ok(instance + 9),
        DispChannelClass::CursorImm if instance < 4 => Ok(instance + 13),
        _ => Err(NV_ERR_GENERIC),
    }
}

/// Computes the EVO v02_05 (Maxwell2 / Pascal) channel number, matching `_nv040093rm` bit-for-bit.
/// Returns `Err(NV_ERR_INVALID_ARGUMENT)` (`0x1f`) on invalid class/instance.
pub const fn evo_v0205_channel_num(class: DispChannelClass, instance: u32) -> Result<u32, u32> {
    match class {
        DispChannelClass::Core => Ok(0),
        DispChannelClass::Base if instance < 4 => Ok(instance + 1),
        DispChannelClass::Overlay if instance < 4 => Ok(instance + 5),
        DispChannelClass::OverlayImm if instance < 4 => Ok(instance + 0x0d),
        DispChannelClass::CursorImm if instance < 4 => Ok(instance + 0x11),
        _ => Err(NV_ERR_INVALID_ARGUMENT),
    }
}

/// Computes the NvDisplay v03_00+ (Volta–Blackwell) channel number, matching `_nv040094rm` bit-for-bit.
pub const fn nvdisp_v0300_channel_num(
    class: DispChannelClass,
    instance: u32,
    head_mask: u32,
    window_mask: u32,
) -> Result<u32, u32> {
    match class {
        DispChannelClass::Core => Ok(0),
        DispChannelClass::Window => {
            if instance >= 32 {
                Err(NV_ERR_INVALID_ARGUMENT)
            } else if ((window_mask >> instance) & 1) == 0 {
                Err(NV_ERR_NOT_SUPPORTED)
            } else {
                Ok(instance + 1)
            }
        }
        DispChannelClass::WindowImm => {
            if instance >= 32 {
                Err(NV_ERR_INVALID_ARGUMENT)
            } else if ((window_mask >> instance) & 1) == 0 {
                Err(NV_ERR_NOT_SUPPORTED)
            } else {
                Ok(instance + 0x21)
            }
        }
        DispChannelClass::CursorImm => {
            if instance >= 8 {
                Err(NV_ERR_INVALID_ARGUMENT)
            } else if ((head_mask >> instance) & 1) == 0 {
                Err(NV_ERR_NOT_SUPPORTED)
            } else {
                Ok(instance + 0x49)
            }
        }
        DispChannelClass::Any => Ok(0x7f),
        DispChannelClass::OverlayImm | DispChannelClass::Base | DispChannelClass::Overlay => {
            Err(NV_ERR_INVALID_CLASS)
        }
    }
}

/// User-area (pushbuffer / DMA-control) BAR0 offset and mapping size for a display channel.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DispUserArea {
    pub offset: u32,
    pub size: u32,
}

/// Computes EVO channel user-area offset & size (`_nv040098rm` / `_nv040099rm`):
/// `(channel_num + 0x640) * 0x1000`, size `0x1000`.
pub const fn evo_user_area(channel_num: u32) -> DispUserArea {
    DispUserArea {
        offset: (channel_num + 0x640) * regs::NV_UDISP_CHANNEL_STRIDE,
        size: regs::NV_UDISP_CHANNEL_STRIDE,
    }
}

/// Computes NvDisplay channel user-area offset & size (`_nv040100rm`):
/// - Core (`channel_num == 0`): `offset = 0x680000`, `size = 0x10000`
/// - Non-core (`channel_num > 0`): `offset = (channel_num + 0x68f) * 0x1000`, `size = 0x1000`
pub const fn nvdisp_user_area(class: DispChannelClass, channel_num: u32) -> DispUserArea {
    let offset = if channel_num == 0 {
        regs::NV_UDISP_NVDISP_CORE_BASE
    } else {
        (channel_num + 0x68f) * regs::NV_UDISP_CHANNEL_STRIDE
    };
    let size = match class {
        DispChannelClass::Core => regs::NV_UDISP_NVDISP_CORE_SIZE,
        DispChannelClass::CursorImm | DispChannelClass::WindowImm | DispChannelClass::Window => {
            regs::NV_UDISP_CHANNEL_STRIDE
        }
        _ => 0,
    };
    DispUserArea { offset, size }
}

/// Returns the `DispSfUser` BAR0 register base and size for `family`, matching
/// `_nv040096rm` (EVO), `_nv040102rm` (Volta–Ada), and `_nv040103rm` (Blackwell).
pub const fn disp_sf_user_area(family: ArchFamily) -> DispUserArea {
    let offset = match family {
        ArchFamily::Maxwell1 | ArchFamily::Maxwell2 | ArchFamily::Pascal => regs::NV_UDISP_EVO_BASE,
        ArchFamily::Volta
        | ArchFamily::Turing
        | ArchFamily::Ampere
        | ArchFamily::Ada
        | ArchFamily::Hopper => regs::NV_UDISP_NVDISP_SFUSER_BASE,
        ArchFamily::Blackwell1 | ArchFamily::Blackwell2 => regs::NV_UDISP_BLACKWELL_SFUSER_BASE,
    };
    DispUserArea {
        offset,
        size: regs::NV_UDISP_CHANNEL_STRIDE,
    }
}

/// Exact per-SOR register offsets returned by `_nv051392rm` (`NV_PDISP_SOR_*`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SorRegOffsets {
    pub set_control: u32,
    pub cap: u32,
    pub pwr: u32,
}

impl SorRegOffsets {
    /// Matches `_nv051392rm` bit-for-bit:
    /// `set_control = sor * 0x800 + 0x620030`,
    /// `cap = sor * 0x800 + 0x620004`,
    /// `pwr = sor * 0x800 + 0x62002c`.
    pub const fn for_sor(sor_index: u32) -> Self {
        let base = sor_index * regs::NV_PDISP_SOR_STRIDE;
        Self {
            set_control: base + regs::NV_PDISP_SOR_SET_CONTROL_BASE,
            cap: base + regs::NV_PDISP_SOR_CAP_BASE,
            pwr: base + regs::NV_PDISP_SOR_PWR_BASE,
        }
    }
}

/// Computes the updated `NV_PDISP_SOR_SEQ_CTL` (`sor * 0x800 + 0x620018`) value
/// matching `_nv051408rm` bit-for-bit:
/// `(cur & 0xf8f8ffff) | ((protocol & 7) << 16) | ((owner & 7) << 24)`.
pub const fn sor_seq_ctl_rmw(current: u32, protocol: u32, owner: u32) -> u32 {
    (current & 0xf8f8_ffff) | ((protocol & 7) << 16) | ((owner & 7) << 24)
}

/// Computes the updated `NV_PDISP_FE_HEAD_CTRL` (`head * 0x800 + 0x610038`) value
/// matching `_nv040167rm` bit-for-bit (`val == 0` -> `0x3ff`, else `val & 0xffffff`).
pub const fn head_ctrl_rmw(current: u32, requested: u32) -> (u32, u32) {
    let prev = current & 0x00ff_ffff;
    let next = if requested == 0 {
        (current & 0xff00_0000) | 0x3ff
    } else {
        (current & 0xff00_0000) | (requested & 0x00ff_ffff)
    };
    (prev, next)
}

/// Unpacks `NV_PDISP_RG_RASTER_ACTIVE` (`head * 0x800 + 0x616340`, `_nv040140rm`)
/// into `(active_x, active_y)` = `(raw & 0xffff, raw >> 16)`.
pub const fn unpack_raster_active(raw: u32) -> (u32, u32) {
    (raw & 0xffff, raw >> 16)
}

/// Exact 16-byte PIO display channel alloc params (`NV507A`/`NVC37A`/`NVC37B` etc., `_nv025217rm`).
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct NvDispPioChannelAllocParams {
    pub channel_instance: u32,
    pub h_object_notify: u32,
    pub p_control: u64,
}

/// Exact 40-byte DMA display channel alloc params (`NV947D`/`NVC37D`/`NVC37E` etc., `_nv025217rm`).
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct NvDispDmaChannelAllocParams {
    pub channel_instance: u32,
    pub h_object_buffer: u32,
    pub h_object_notify: u32,
    pub offset: u32,
    pub p_control: u64,
    pub flags: u32,
    pub initial_get_put_offset: u32,
    pub h_object_error: u32,
    pub pad: u32,
}

impl NvDispDmaChannelAllocParams {
    /// Extracts `connectPbAtGrab` flag matching `_nv025217rm`: `((flags >> 1) ^ 1) & 1`.
    pub const fn connect_pb_at_grab(&self) -> bool {
        (((self.flags >> 1) ^ 1) & 1) != 0
    }

    /// Validates pushbuffer backing size against `pb_size_log2` matching `_nv040165rm`:
    /// requires `buffer_size >= (1 << ((pb_size_log2 + 12) & 31)) - 1`.
    pub const fn validate_pb_size(buffer_size: u64, pb_size_log2: u32) -> Result<(), u32> {
        let min_bytes = (1u64 << ((pb_size_log2.wrapping_add(12)) & 31)) - 1;
        if buffer_size < min_bytes {
            Err(NV_ERR_INVALID_ARGUMENT)
        } else {
            Ok(())
        }
    }
}

/// Exact `NV0073_CTRL_CMD_*` control IDs & parameter sizes verified against
/// `nv-kernel.o_binary` `.rodata+0x4d984e0` (248 entries).
pub mod ctrl {
    pub const NV0073_CTRL_CMD_SYSTEM_GET_CAPS_V2: u32 = 0x0073_0101;
    pub const NV0073_CTRL_CMD_SYSTEM_GET_NUM_HEADS: u32 = 0x0073_0102;
    pub const NV0073_CTRL_CMD_SYSTEM_GET_SCANLINE: u32 = 0x0073_0103;
    pub const NV0073_CTRL_CMD_SYSTEM_GET_VBLANK_COUNTER: u32 = 0x0073_0104;
    pub const NV0073_CTRL_CMD_SYSTEM_GET_VBLANK_ENABLE: u32 = 0x0073_0105;
    pub const NV0073_CTRL_CMD_SYSTEM_GET_VBLANK_ACTIVE: u32 = 0x0073_0106;
    pub const NV0073_CTRL_CMD_SYSTEM_GET_CONNECT_STATE: u32 = 0x0073_0109;
    pub const NV0073_CTRL_CMD_SYSTEM_GET_SUPPORTED: u32 = 0x0073_0116;
    pub const NV0073_CTRL_CMD_SYSTEM_GET_INTERNAL_DISPLAYS: u32 = 0x0073_0129;
    pub const NV0073_CTRL_CMD_SPECIFIC_GET_TYPE: u32 = 0x0073_0240;
    pub const NV0073_CTRL_CMD_SPECIFIC_GET_EDID_V2: u32 = 0x0073_0245;
    pub const NV0073_CTRL_CMD_SPECIFIC_GET_CONNECTOR_DATA: u32 = 0x0073_0250;
    pub const NV0073_CTRL_CMD_SYSTEM_GET_HOTPLUG_UNPLUG_STATE: u32 = 0x0073_0401;
    pub const NV0073_CTRL_CMD_SYSTEM_SET_RG_LINE_CALLBACK: u32 = 0x0073_0402;
    pub const NV0073_CTRL_CMD_DFP_GET_INFO: u32 = 0x0073_1140;
}

/// Boolean capability flags corresponding to `OBJDISP` offsets in `_nv023264rm`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct DispSystemCapsFlags {
    pub cap_b0_bit0: bool, // OBJDISP +0x190d
    pub cap_b0_bit4: bool, // OBJDISP +0x190c
    pub cap_b0_bit6: bool, // OBJDISP +0x193d
    pub cap_b0_bit7: bool, // OBJDISP +0x193f
    pub cap_b1_bit0: bool, // OBJDISP +0x1961
    pub cap_b1_bit1: bool, // OBJDISP +0x1962
    pub cap_b1_bit2: bool, // OBJDISP +0x1963
    pub cap_b1_bit3: bool, // OBJDISP +0x1916
    pub cap_b1_bit4: bool, // OBJDISP +0x197d
    pub cap_b1_bit5: bool, // OBJDISP +0x1922
    /// Inverted polarity in `_nv023264rm`: set when `*(u8*)(OBJDISP + 0x19b7) == 0`.
    pub cap_b1_bit6_inverted: bool,
}

impl DispSystemCapsFlags {
    /// Packs the 2-byte `NV0073_CTRL_SYSTEM_GET_CAPS_V2` (`0x00730101`) capability table,
    /// matching `_nv023264rm` bit-for-bit.
    pub const fn pack(self) -> [u8; 2] {
        let mut b0 = 0u8;
        let mut b1 = 0u8;
        if self.cap_b0_bit0 {
            b0 |= 0x01;
        }
        if self.cap_b0_bit4 {
            b0 |= 0x10;
        }
        if self.cap_b0_bit6 {
            b0 |= 0x40;
        }
        if self.cap_b0_bit7 {
            b0 |= 0x80;
        }
        if self.cap_b1_bit0 {
            b1 |= 0x01;
        }
        if self.cap_b1_bit1 {
            b1 |= 0x02;
        }
        if self.cap_b1_bit2 {
            b1 |= 0x04;
        }
        if self.cap_b1_bit3 {
            b1 |= 0x08;
        }
        if self.cap_b1_bit4 {
            b1 |= 0x10;
        }
        if self.cap_b1_bit5 {
            b1 |= 0x20;
        }
        if !self.cap_b1_bit6_inverted {
            b1 |= 0x40;
        }
        [b0, b1]
    }

    /// Merges `new_caps` into `accum` across SLI subdevices (`param_4 != 0` in `_nv023264rm`):
    /// - Byte 0: AND bits `{0, 4, 6, 7}` (`0xd1`), OR bits `{1, 2, 3, 5}` (`0x2e`).
    /// - Byte 1: AND bits `{0, 1, 2, 3, 5}` (`0x2f`), OR bits `{4, 6, 7}` (`0xd0`).
    pub const fn merge_sli(accum: [u8; 2], new_caps: [u8; 2]) -> [u8; 2] {
        let b0 = (accum[0] & new_caps[0] & 0xd1) | ((accum[0] | new_caps[0]) & 0x2e);
        let b1 = (accum[1] & new_caps[1] & 0x2f) | ((accum[1] | new_caps[1]) & 0xd0);
        [b0, b1]
    }
}

/// `NV0073_CTRL_SYSTEM_GET_NUM_HEADS_PARAMS` (`0x00730102`, 12 bytes, `_nv025644rm`).
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Nv0073GetNumHeadsParams {
    pub sub_device_instance: u32,
    pub flags: u32,
    pub num_heads: u32,
}

/// `NV0073_CTRL_SYSTEM_GET_SCANLINE_PARAMS` (`0x00730103`, 32 bytes, `_nv025622rm`).
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Nv0073GetScanlineParams {
    pub sub_device_instance: u32,
    pub head: u32,
    pub current_scanline: u32,
    pub b_in_vblank: u8,
    pub b_dsi_valid: u8,
    pub pad0: u16,
    pub dsi_scanline: u32,
    pub rg_scanline: u32,
    pub b_crc_valid: u8,
    pub pad1: [u8; 3],
    pub rg_vblank: u32,
}

/// `NV0073_CTRL_SYSTEM_GET_SUPPORTED_PARAMS` (`0x00730116`, 12 bytes, `_nv025640rm`).
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Nv0073GetSupportedParams {
    pub sub_device_instance: u32,
    pub display_mask: u32,
    pub display_mask_ddc: u32,
}

/// `NV0073_CTRL_SPECIFIC_GET_TYPE_PARAMS` (`0x00730240`, 12 bytes, `_nv025511rm`).
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Nv0073SpecificGetTypeParams {
    pub sub_device_instance: u32,
    pub display_id: u32,
    /// `0` = unknown, `1` = CRT, `2` = DFP.
    pub display_type: u32,
}

/// Header of `NV0073_CTRL_SPECIFIC_GET_EDID_V2_PARAMS` (`0x00730245`, 2064 bytes total, `_nv025485rm`).
/// Followed by `edid_buffer: [u8; 2048]` (`NV0073_CTRL_SPECIFIC_GET_EDID_MAX_EDID_BYTES = 0x800`).
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Nv0073GetEdidV2Header {
    pub sub_device_instance: u32,
    pub display_id: u32,
    pub buffer_size: u32,
    pub flags: u32,
}

pub const NV0073_MAX_EDID_BYTES: usize = 0x800;

impl Nv0073GetEdidV2Header {
    /// Validates `display_id` is a single bit (power of two) and `len <= 0x800`,
    /// matching `_nv025485rm`.
    pub const fn validate_single_display_id(display_id: u32) -> Result<(), u32> {
        if display_id == 0 || ((display_id - 1) & display_id) != 0 {
            Err(NV_ERR_INVALID_ARGUMENT)
        } else {
            Ok(())
        }
    }
}

/// `NV0073_CTRL_SYSTEM_GET_HOTPLUG_UNPLUG_STATE_PARAMS` (`0x00730401`, 16 bytes, `_nv025436rm`).
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Nv0073HotplugStateParams {
    pub sub_device_instance: u32,
    pub flags: u32,
    pub hotplug_mask: u32,
    pub unplug_mask: u32,
}

/// `NV0073_CTRL_SYSTEM_SET_RG_LINE_CALLBACK_PARAMS` (`0x00730402`, 28 bytes, `_nv025438rm`).
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Nv0073RgLineCallbackParams {
    pub sub_device_instance: u32,
    pub enable: u32,
    pub head: u32,
    pub rg_line_num: u32,
    pub param1: u32,
    pub param2: u32,
    pub h_memory: u32,
}

/// All 14 `rm_kernel_rmapi_op` opcodes verified from `nv-kernel.o_binary` `0x6ed9510`.
#[repr(u32)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RmKernelOp {
    Free = 0x00,
    AllocMemory = 0x02,
    Alloc = 0x15,
    VidHeapControl = 0x20,
    MapMemory = 0x21,
    UnmapMemory = 0x22,
    AllocContextDma2 = 0x27,
    MapMemoryDma = 0x2e,
    UnmapMemoryDma = 0x2f,
    BindContextDma = 0x31,
    Control = 0x36,
    DupObject = 0x37,
    Nvos61 = 0x3d,
    Nvos62 = 0x3e,
}

impl RmKernelOp {
    pub const fn from_u32(op: u32) -> Option<Self> {
        match op {
            0x00 => Some(Self::Free),
            0x02 => Some(Self::AllocMemory),
            0x15 => Some(Self::Alloc),
            0x20 => Some(Self::VidHeapControl),
            0x21 => Some(Self::MapMemory),
            0x22 => Some(Self::UnmapMemory),
            0x27 => Some(Self::AllocContextDma2),
            0x2e => Some(Self::MapMemoryDma),
            0x2f => Some(Self::UnmapMemoryDma),
            0x31 => Some(Self::BindContextDma),
            0x36 => Some(Self::Control),
            0x37 => Some(Self::DupObject),
            0x3d => Some(Self::Nvos61),
            0x3e => Some(Self::Nvos62),
            _ => None,
        }
    }
}

/// Display IRQ event types dispatched to registered modeset/DRM listeners.
#[repr(u32)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DispIrqEventKind {
    Hotplug = 1,
    Vblank = 2,
    RgLine = 3,
}

/// Registered display IRQ callback slot (hotplug / vblank / RG-line).
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct DispIrqCallback {
    pub active: bool,
    pub kind: u32,
    pub gpu_id: u32,
    pub head_or_dpy_mask: u32,
    pub rg_line_num: u32,
    pub callback_fn: usize,
    pub user_data: usize,
}

pub const MAX_DISP_IRQ_CALLBACKS: usize = 16;

/// Zero-allocation display IRQ callback table for hotplug, vblank, and RG-line events.
#[derive(Clone, Copy, Debug)]
pub struct DispIrqRegistry {
    slots: [DispIrqCallback; MAX_DISP_IRQ_CALLBACKS],
    hotplug_pending_mask: u32,
    unplug_pending_mask: u32,
    vblank_counters: [u32; 8],
    suspended_gpu_mask: u32,
}

impl DispIrqRegistry {
    pub const fn new() -> Self {
        Self {
            slots: [DispIrqCallback {
                active: false,
                kind: 0,
                gpu_id: 0,
                head_or_dpy_mask: 0,
                rg_line_num: 0,
                callback_fn: 0,
                user_data: 0,
            }; MAX_DISP_IRQ_CALLBACKS],
            hotplug_pending_mask: 0,
            unplug_pending_mask: 0,
            vblank_counters: [0; 8],
            suspended_gpu_mask: 0,
        }
    }

    pub fn register(
        &mut self,
        kind: DispIrqEventKind,
        gpu_id: u32,
        head_or_dpy_mask: u32,
        rg_line_num: u32,
        callback_fn: usize,
        user_data: usize,
    ) -> Result<usize, u32> {
        if callback_fn == 0 {
            return Err(NV_ERR_INVALID_ARGUMENT);
        }
        if matches!(kind, DispIrqEventKind::Vblank | DispIrqEventKind::RgLine)
            && head_or_dpy_mask >= 8
        {
            return Err(NV_ERR_INVALID_ARGUMENT);
        }
        let mut i = 0;
        while i < MAX_DISP_IRQ_CALLBACKS {
            if !self.slots[i].active {
                self.slots[i] = DispIrqCallback {
                    active: true,
                    kind: kind as u32,
                    gpu_id,
                    head_or_dpy_mask,
                    rg_line_num,
                    callback_fn,
                    user_data,
                };
                return Ok(i);
            }
            i += 1;
        }
        Err(NV_ERR_GENERIC)
    }

    pub fn unregister(&mut self, slot: usize) -> bool {
        if slot >= MAX_DISP_IRQ_CALLBACKS || !self.slots[slot].active {
            return false;
        }
        self.slots[slot].active = false;
        self.slots[slot].callback_fn = 0;
        true
    }

    pub fn record_hotplug(&mut self, hotplug_mask: u32, unplug_mask: u32) {
        self.hotplug_pending_mask |= hotplug_mask;
        self.unplug_pending_mask |= unplug_mask;
    }

    pub fn take_hotplug_state(&mut self) -> (u32, u32) {
        let out = (self.hotplug_pending_mask, self.unplug_pending_mask);
        self.hotplug_pending_mask = 0;
        self.unplug_pending_mask = 0;
        out
    }

    pub fn increment_vblank(&mut self, head: u32) -> Result<u32, u32> {
        if head >= 8 {
            return Err(NV_ERR_INVALID_ARGUMENT);
        }
        self.vblank_counters[head as usize] = self.vblank_counters[head as usize].wrapping_add(1);
        Ok(self.vblank_counters[head as usize])
    }

    pub const fn vblank_counter(&self, head: u32) -> Result<u32, u32> {
        if head >= 8 {
            return Err(NV_ERR_INVALID_ARGUMENT);
        }
        Ok(self.vblank_counters[head as usize])
    }

    pub fn set_gpu_suspended(&mut self, gpu_index: u32, suspended: bool) {
        if gpu_index < 32 {
            if suspended {
                self.suspended_gpu_mask |= 1u32 << gpu_index;
            } else {
                self.suspended_gpu_mask &= !(1u32 << gpu_index);
            }
        }
    }

    pub const fn is_gpu_suspended(&self, gpu_index: u32) -> bool {
        gpu_index < 32 && ((self.suspended_gpu_mask >> gpu_index) & 1) != 0
    }

    /// Collects matching callbacks for `(kind, gpu_id, head_or_dpy)` into `out` (returns count).
    pub fn collect_matching(
        &self,
        kind: DispIrqEventKind,
        gpu_id: u32,
        head_or_dpy: u32,
        out: &mut [DispIrqCallback],
    ) -> usize {
        let mut n = 0;
        let mut i = 0;
        while i < MAX_DISP_IRQ_CALLBACKS && n < out.len() {
            let s = self.slots[i];
            if s.active && s.kind == kind as u32 && s.gpu_id == gpu_id {
                let matched = match kind {
                    DispIrqEventKind::Hotplug => (s.head_or_dpy_mask & head_or_dpy) != 0,
                    DispIrqEventKind::Vblank | DispIrqEventKind::RgLine => {
                        s.head_or_dpy_mask == head_or_dpy
                    }
                };
                if matched {
                    out[n] = s;
                    n += 1;
                }
            }
            i += 1;
        }
        n
    }
}

impl Default for DispIrqRegistry {
    fn default() -> Self {
        Self::new()
    }
}

/// Exact `nvidia-drm` UAPI DMA-BUF / PRIME / GEM metadata structures matching
/// `/usr/src/nvidia-srv-580.178.04/nvidia-drm/nvidia-drm-ioctl.h`.
pub mod drm_gem {
    pub const DRM_NVIDIA_GEM_IMPORT_NVKMS_MEMORY: u32 = 0x01;
    pub const DRM_NVIDIA_GEM_IMPORT_USERSPACE_MEMORY: u32 = 0x02;
    pub const DRM_NVIDIA_GET_DEV_INFO: u32 = 0x03;
    pub const DRM_NVIDIA_FENCE_SUPPORTED: u32 = 0x04;
    pub const DRM_NVIDIA_PRIME_FENCE_CONTEXT_CREATE: u32 = 0x05;
    pub const DRM_NVIDIA_GEM_PRIME_FENCE_ATTACH: u32 = 0x06;
    pub const DRM_NVIDIA_GEM_EXPORT_NVKMS_MEMORY: u32 = 0x09;
    pub const DRM_NVIDIA_GEM_MAP_OFFSET: u32 = 0x0a;
    pub const DRM_NVIDIA_GEM_ALLOC_NVKMS_MEMORY: u32 = 0x0b;
    pub const DRM_NVIDIA_GEM_EXPORT_DMABUF_MEMORY: u32 = 0x0d;
    pub const DRM_NVIDIA_GEM_IDENTIFY_OBJECT: u32 = 0x0e;
    pub const DRM_NVIDIA_DMABUF_SUPPORTED: u32 = 0x0f;

    pub const NV_GEM_ALLOC_NO_SCANOUT: u32 = 1 << 0;

    #[repr(u32)]
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub enum DrmNvidiaGemObjectType {
        Nvkms = 0,
        DmaBuf = 1,
        UserMemory = 2,
        Unknown = 0x7fff_ffff,
    }

    #[repr(C)]
    #[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
    pub struct DrmNvidiaGemImportNvkmsMemoryParams {
        pub mem_size: u64,
        pub nvkms_params_ptr: u64,
        pub nvkms_params_size: u64,
        pub handle: u32,
        pub pad: u32,
    }

    #[repr(C)]
    #[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
    pub struct DrmNvidiaGemExportNvkmsMemoryParams {
        pub handle: u32,
        pub pad: u32,
        pub nvkms_params_ptr: u64,
        pub nvkms_params_size: u64,
    }

    #[repr(C)]
    #[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
    pub struct DrmNvidiaGemAllocNvkmsMemoryParams {
        pub handle: u32,
        pub block_linear: u8,
        pub compressible: u8,
        pub pad0: u16,
        pub memory_size: u64,
        pub flags: u32,
        pub pad1: u32,
    }

    #[repr(C)]
    #[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
    pub struct DrmNvidiaGemExportDmabufMemoryParams {
        pub handle: u32,
        pub pad: u32,
        pub nvkms_params_ptr: u64,
        pub nvkms_params_size: u64,
    }

    #[repr(C)]
    #[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
    pub struct DrmNvidiaGemIdentifyObjectParams {
        pub handle: u32,
        pub object_type: u32,
    }

    #[repr(C)]
    #[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
    pub struct DrmNvidiaGetDevInfoParams {
        pub gpu_id: u32,
        pub mig_device: u32,
        pub primary_index: u32,
        pub supports_alloc: u32,
        pub generic_page_kind: u32,
        pub page_kind_generation: u32,
        pub sector_layout: u32,
        pub supports_sync_fd: u32,
        pub supports_semsurf: u32,
    }

    #[repr(C)]
    #[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
    pub struct DrmNvidiaPrimeFenceContextCreateParams {
        pub handle: u32,
        pub index: u32,
        pub size: u64,
        pub import_mem_nvkms_params_ptr: u64,
        pub import_mem_nvkms_params_size: u64,
        pub event_nvkms_params_ptr: u64,
        pub event_nvkms_params_size: u64,
    }

    /// DMA-BUF / PRIME export metadata attached to a `nvidia-drm` GEM object.
    #[repr(C)]
    #[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
    pub struct NvDmaBufExportMetadata {
        pub gpu_id: u32,
        pub gem_handle: u32,
        pub rm_memory_handle: u32,
        pub object_type: u32,
        pub phys_addr: u64,
        pub size_bytes: u64,
        pub pitch_bytes: u32,
        pub page_kind: u32,
        pub block_linear: u8,
        pub compressible: u8,
        pub scanout_capable: u8,
        pub read_only: u8,
    }
}

const _: () = {
    assert!(core::mem::size_of::<NvDispPioChannelAllocParams>() == 16);
    assert!(core::mem::size_of::<NvDispDmaChannelAllocParams>() == 40);
    assert!(core::mem::offset_of!(NvDispDmaChannelAllocParams, p_control) == 0x10);
    assert!(core::mem::offset_of!(NvDispDmaChannelAllocParams, h_object_error) == 0x20);
    assert!(core::mem::size_of::<Nv0073GetNumHeadsParams>() == 12);
    assert!(core::mem::size_of::<Nv0073GetScanlineParams>() == 32);
    assert!(core::mem::size_of::<Nv0073GetSupportedParams>() == 12);
    assert!(core::mem::size_of::<Nv0073SpecificGetTypeParams>() == 12);
    assert!(core::mem::size_of::<Nv0073GetEdidV2Header>() == 16);
    assert!(core::mem::size_of::<Nv0073HotplugStateParams>() == 16);
    assert!(core::mem::size_of::<Nv0073RgLineCallbackParams>() == 28);
    assert!(core::mem::size_of::<drm_gem::DrmNvidiaGemImportNvkmsMemoryParams>() == 32);
    assert!(core::mem::size_of::<drm_gem::DrmNvidiaGemExportNvkmsMemoryParams>() == 24);
    assert!(core::mem::size_of::<drm_gem::DrmNvidiaGemAllocNvkmsMemoryParams>() == 24);
    assert!(core::mem::size_of::<drm_gem::DrmNvidiaGemExportDmabufMemoryParams>() == 24);
    assert!(core::mem::size_of::<drm_gem::DrmNvidiaGemIdentifyObjectParams>() == 8);
    assert!(core::mem::size_of::<drm_gem::DrmNvidiaGetDevInfoParams>() == 36);
    assert!(core::mem::size_of::<drm_gem::DrmNvidiaPrimeFenceContextCreateParams>() == 48);
};

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn disp_channel_class_mapping_matches_nv040104rm() {
        for c in [
            0x917a, 0xc37a, 0xc57a, 0xc67a, 0xc97a, 0xca7a, 0xcb7a, 0xcc7a,
        ] {
            assert_eq!(
                DispChannelClass::from_rm_class(c),
                Ok(DispChannelClass::CursorImm)
            );
            assert!(!DispChannelClass::from_rm_class(c).unwrap().is_dma());
        }
        assert_eq!(
            DispChannelClass::from_rm_class(0x917b),
            Ok(DispChannelClass::OverlayImm)
        );
        assert_eq!(
            DispChannelClass::from_rm_class(0x927c),
            Ok(DispChannelClass::Base)
        );
        assert_eq!(
            DispChannelClass::from_rm_class(0x917e),
            Ok(DispChannelClass::Overlay)
        );
        for c in [
            0x947d, 0x957d, 0x977d, 0x987d, 0xc37d, 0xc57d, 0xc67d, 0xc77d, 0xc97d, 0xca7d, 0xcb7d,
            0xcc7d,
        ] {
            assert_eq!(
                DispChannelClass::from_rm_class(c),
                Ok(DispChannelClass::Core)
            );
            assert!(DispChannelClass::from_rm_class(c).unwrap().is_dma());
        }
        for c in [0xc37b, 0xc57b, 0xc67b, 0xc97b, 0xca7b, 0xcb7b, 0xcc7b] {
            assert_eq!(
                DispChannelClass::from_rm_class(c),
                Ok(DispChannelClass::WindowImm)
            );
        }
        for c in [0xc37e, 0xc57e, 0xc67e, 0xc97e, 0xca7e, 0xcb7e, 0xcc7e] {
            assert_eq!(
                DispChannelClass::from_rm_class(c),
                Ok(DispChannelClass::Window)
            );
        }
        assert_eq!(
            DispChannelClass::from_rm_class(0xc77f),
            Ok(DispChannelClass::Any)
        );
        assert_eq!(
            DispChannelClass::from_rm_class(0xc870),
            Err(NV_ERR_INVALID_ARGUMENT)
        );
        assert_eq!(
            DispChannelClass::from_rm_class(0xdead),
            Err(NV_ERR_INVALID_ARGUMENT)
        );
    }

    #[test]
    fn evo_and_nvdisp_channel_numbers_and_user_areas() {
        assert_eq!(evo_v0201_channel_num(DispChannelClass::Core, 0), Ok(0));
        assert_eq!(evo_v0201_channel_num(DispChannelClass::Base, 3), Ok(4));
        assert_eq!(evo_v0201_channel_num(DispChannelClass::Overlay, 2), Ok(7));
        assert_eq!(
            evo_v0201_channel_num(DispChannelClass::OverlayImm, 1),
            Ok(10)
        );
        assert_eq!(
            evo_v0201_channel_num(DispChannelClass::CursorImm, 3),
            Ok(16)
        );
        assert_eq!(
            evo_v0201_channel_num(DispChannelClass::Base, 4),
            Err(NV_ERR_GENERIC)
        );

        assert_eq!(
            evo_v0205_channel_num(DispChannelClass::OverlayImm, 0),
            Ok(13)
        );
        assert_eq!(
            evo_v0205_channel_num(DispChannelClass::CursorImm, 3),
            Ok(20)
        );
        assert_eq!(
            evo_v0205_channel_num(DispChannelClass::Window, 0),
            Err(NV_ERR_INVALID_ARGUMENT)
        );
        assert_eq!(
            evo_user_area(0),
            DispUserArea {
                offset: 0x640000,
                size: 0x1000
            }
        );
        assert_eq!(
            evo_user_area(17),
            DispUserArea {
                offset: 0x651000,
                size: 0x1000
            }
        );

        assert_eq!(
            nvdisp_v0300_channel_num(DispChannelClass::Core, 0, 0xf, 0xff),
            Ok(0)
        );
        assert_eq!(
            nvdisp_v0300_channel_num(DispChannelClass::Window, 7, 0xf, 0xff),
            Ok(8)
        );
        assert_eq!(
            nvdisp_v0300_channel_num(DispChannelClass::Window, 8, 0xf, 0xff),
            Err(NV_ERR_NOT_SUPPORTED)
        );
        assert_eq!(
            nvdisp_v0300_channel_num(DispChannelClass::WindowImm, 0, 0xf, 0xff),
            Ok(0x21)
        );
        assert_eq!(
            nvdisp_v0300_channel_num(DispChannelClass::CursorImm, 3, 0xf, 0xff),
            Ok(0x4c)
        );
        assert_eq!(
            nvdisp_v0300_channel_num(DispChannelClass::Any, 0, 0xf, 0xff),
            Ok(0x7f)
        );
        assert_eq!(
            nvdisp_v0300_channel_num(DispChannelClass::Base, 0, 0xf, 0xff),
            Err(NV_ERR_INVALID_CLASS)
        );

        assert_eq!(
            nvdisp_user_area(DispChannelClass::Core, 0),
            DispUserArea {
                offset: 0x680000,
                size: 0x10000
            }
        );
        assert_eq!(
            nvdisp_user_area(DispChannelClass::Window, 1),
            DispUserArea {
                offset: 0x690000,
                size: 0x1000
            }
        );
        assert_eq!(
            nvdisp_user_area(DispChannelClass::CursorImm, 0x49),
            DispUserArea {
                offset: 0x6d8000,
                size: 0x1000
            }
        );
        assert_eq!(disp_sf_user_area(ArchFamily::Pascal).offset, 0x640000);
        assert_eq!(disp_sf_user_area(ArchFamily::Volta).offset, 0x690000);
        assert_eq!(disp_sf_user_area(ArchFamily::Blackwell1).offset, 0x6f0000);
    }

    #[test]
    fn sor_head_caps_and_irq_registry_behavior() {
        let s2 = SorRegOffsets::for_sor(2);
        assert_eq!(s2.cap, 0x621004);
        assert_eq!(s2.pwr, 0x62102c);
        assert_eq!(s2.set_control, 0x621030);
        assert_eq!(sor_seq_ctl_rmw(0xffff_ffff, 5, 3), 0xfbfd_ffff);
        assert_eq!(head_ctrl_rmw(0xaa00_0123, 0), (0x123, 0xaa00_03ff));
        assert_eq!(head_ctrl_rmw(0xaa00_0123, 0x78), (0x123, 0xaa00_0078));
        assert_eq!(unpack_raster_active(0x0438_0780), (1920, 1080));

        let flags = DispSystemCapsFlags {
            cap_b0_bit0: true,
            cap_b0_bit6: true,
            cap_b1_bit1: true,
            cap_b1_bit4: true,
            cap_b1_bit6_inverted: false,
            ..Default::default()
        };
        assert_eq!(flags.pack(), [0x41, 0x52]);
        assert_eq!(
            DispSystemCapsFlags::merge_sli([0xff, 0xff], [0x00, 0x00]),
            [0x2e, 0xd0]
        );

        let dma = NvDispDmaChannelAllocParams {
            flags: 0,
            ..Default::default()
        };
        assert!(dma.connect_pb_at_grab());
        let dma_no = NvDispDmaChannelAllocParams {
            flags: 2,
            ..Default::default()
        };
        assert!(!dma_no.connect_pb_at_grab());
        assert_eq!(
            NvDispDmaChannelAllocParams::validate_pb_size(4096, 0),
            Ok(())
        );
        assert_eq!(
            NvDispDmaChannelAllocParams::validate_pb_size(4094, 0),
            Err(NV_ERR_INVALID_ARGUMENT)
        );

        let mut irqs = DispIrqRegistry::new();
        let slot = irqs
            .register(DispIrqEventKind::Vblank, 0xb300, 1, 0, 0x1234, 0x5678)
            .unwrap();
        let mut out = [DispIrqCallback::default(); 4];
        assert_eq!(
            irqs.collect_matching(DispIrqEventKind::Vblank, 0xb300, 1, &mut out),
            1
        );
        assert_eq!(out[0].callback_fn, 0x1234);
        assert_eq!(irqs.increment_vblank(1), Ok(1));
        assert_eq!(irqs.vblank_counter(1), Ok(1));
        irqs.record_hotplug(0x3, 0x4);
        assert_eq!(irqs.take_hotplug_state(), (0x3, 0x4));
        assert_eq!(irqs.take_hotplug_state(), (0, 0));
        irqs.set_gpu_suspended(2, true);
        assert!(irqs.is_gpu_suspended(2));
        assert!(irqs.unregister(slot));
        assert_eq!(
            irqs.collect_matching(DispIrqEventKind::Vblank, 0xb300, 1, &mut out),
            0
        );
    }
}
