//! GPU-bound classes of the RM API and the information controls that need no engine state.
//!
//! Classes: `NV01_DEVICE_0` (0x80, Device), `NV20_SUBDEVICE_0` (0x2080, Subdevice),
//! `NV2081_BINAPI` (0x2081, BinaryApi) and `NV_CONFIDENTIAL_COMPUTE` (0xcb33).
//!
//! Every rule was observed by executing the original (580.178.04) on a GPU object that its
//! own probe and attach routines built for a GV100 (`tools/check_rmapi_binary.py`, record
//! `target/rmapi/original-rmapi-gpu.txt`, replayed without a mask by `rmapi::gpu_tests`).
//! That object is constructed but not initialized: the state stages that follow the attach
//! in the original's first open are not executed there, and they do not exist in this
//! driver. The commands implemented here are the ones whose inputs are fixed by the PCI
//! function, by the registers the attach reads, or by request-time bookkeeping; the table
//! [`UNAVAILABLE`] names what each other workload command is missing.
//!
//! | command | original handler | inputs |
//! |---|---|---|
//! | 0x800280 | `_nv022207rm` -> `_nv031413rm` | GPUs of the device instance |
//! | 0x800289 | `_nv022213rm` | `os_is_grid_supported`, GPU+0xe00, GPU+0x4de6 |
//! | 0x20800119 | `_nv057843rm` | GPU+0x4de3, +0x4de4, +0x4de5, +0x90e, +0x4de2 |
//! | 0x20800131 | `_nv057864rm` | GPU+0x1e2c |
//! | 0x20800145 / 0x20800146 | `_nv057773rm` / `_nv057886rm` | GPU+0x1e2c, GPU+0x1e34 |
//! | 0x20801701 | `_nv058218rm` | GPU+0xd10..+0xd1c (`_nv030823rm` from PMC_BOOT_0), +0xd38 |
//! | 0x20801801 | `_nv057435rm` | GPU+0xcec, +0xcf4, +0xcf8 (`_nv030601rm`) |
//! | 0x2080182b | `_nv057419rm` -> `_nv057420rm` | none on GV100 (`_nv017359rm` is empty) |
//! | 0x20803601 | `_nv057956rm` -> `_nv057957rm` | none without GSP |
//! | 0x20808159 | `_nv057845rm` -> `_nv030743rm` | GPU+0x6d66..+0x6d8e |
//! | 0x20808162 | `_nv057749rm` | GPU+0x541f on GV100 |
//! | 0x20810108 | `_nv017850rm` -> `_nv029325rm` | none on GV100 (no entries) |
//! | 0xcb330101 | `_nv021482rm` | system properties +0xa4..+0xa8, GPU manager capabilities |
//!
//! Slice 3b adds the commands whose state the original's constructors and the start of its
//! PreInit pass build; the producers are in `rmapi::providers`:
//!
//! | command | original handler | producer |
//! |---|---|---|
//! | 0x800292 | `_nv022202rm` -> `_nv030463rm` | `providers::class_db` |
//! | 0x801402 | `_nv022229rm` -> `_nv013913rm` -> `_nv039407rm` | `providers::kernel_bus` |
//! | 0x2080182a | `_nv057446rm` -> `_nv057447rm` | `providers::bif` |
//! | 0x2080220c / 0x20802210 | `_nv058617rm` / `_nv058619rm` -> `_nv042163rm` | `providers::kernel_rc` |
//!
//! Slice 3c adds the engine list, whose state the copy-engine stage bodies of the first
//! open produce (`providers::kernel_ce`), and slice 4 the address-space objects
//! (`rmapi::vaspace`):
//!
//! | command or class | original | producer |
//! |---|---|---|
//! | 0x20800170 | `_nv057800rm` -> `_nv031235rm` | `providers::kernel_ce` |
//! | 0x90f1, 0x801806 | `_nv059869rm`, `_nv022155rm` | `vaspace::construct`, `vaspace::va_caps` |
//! | 0x503c, 0x503c0102, 0x503c0103 | `_nv059452rm`, `_nv059454rm`, `_nv059457rm` | `vaspace::P2p` |
//!
//! Slice 6 adds the channel classes and their controls (`rmapi::channel`, hardware effects
//! behind `channel::Engine`) and the event class (`rmapi::event`).
use crate::resources::ResourceDescriptor;
use crate::rmapi::channel::{self, Engine, MemoryInfo, PageDir, Resolver, SpaceInfo};
use crate::rmapi::control_table::ControlMethod;
use crate::rmapi::event;
use crate::rmapi::memory::{self, Backing, OsMemory, VideoRegion};
use crate::rmapi::providers::bif::{self, Atomics};
use crate::rmapi::providers::class_db::{self, DisplayFuse, Stage};
use crate::rmapi::providers::kernel_bus::{self, Chipset};
use crate::rmapi::providers::kernel_ce::{self, CeMapping};
use crate::rmapi::providers::kernel_rc::{self, Requests, Watchdog};
use crate::rmapi::server::{ObjectRef, Objects, Scope};
use crate::rmapi::status;
use crate::rmapi::system::GpuTable;
use crate::rmapi::vaspace::{self, Constructed, P2p, VaSpace};
use nv_rs_abi::NvStatus;
#[cfg(test)]
extern crate std;

pub const CLASS_DEVICE: u32 = 0x80;
pub const CLASS_SUBDEVICE: u32 = 0x2080;
pub const CLASS_BINARY_API: u32 = 0x2081;
pub const CLASS_CONFIDENTIAL_COMPUTE: u32 = 0xcb33;

pub const CMD_NUM_SUBDEVICES: u32 = 0x80_0280;
pub const CMD_VIRTUALIZATION_MODE: u32 = 0x80_0289;
pub const CMD_SIMULATION_INFO: u32 = 0x2080_0119;
pub const CMD_QUERY_COMPUTE_MODE_RULES: u32 = 0x2080_0131;
pub const CMD_ACQUIRE_COMPUTE_MODE_RESERVATION: u32 = 0x2080_0145;
pub const CMD_RELEASE_COMPUTE_MODE_RESERVATION: u32 = 0x2080_0146;
pub const CMD_ARCH_INFO: u32 = 0x2080_1701;
pub const CMD_PCI_INFO: u32 = 0x2080_1801;
pub const CMD_C2C_INFO: u32 = 0x2080_182b;
pub const CMD_GSP_FEATURES: u32 = 0x2080_3601;
pub const CMD_BYTE_TABLE: u32 = 0x2080_8159;
pub const CMD_PREDICATE: u32 = 0x2080_8162;
pub const CMD_BINARY_API_108: u32 = 0x2081_0108;
pub const CMD_CC_CAPABILITIES: u32 = 0xcb33_0101;
pub const CMD_CLASS_LIST: u32 = 0x80_0292;
pub const CMD_HOST_CAPS: u32 = 0x80_1402;
pub const CMD_PCIE_GPU_ATOMICS: u32 = 0x2080_182a;
pub const CMD_RC_RELEASE_WATCHDOG_REQUESTS: u32 = 0x2080_220c;
pub const CMD_RC_SOFT_DISABLE_WATCHDOG: u32 = 0x2080_2210;
pub const CMD_ENGINES: u32 = 0x2080_0170;

/// Commands on GPU-bound objects that have a body here.
pub const IMPLEMENTED: [u32; 33] = [
    CMD_NUM_SUBDEVICES,
    CMD_VIRTUALIZATION_MODE,
    CMD_SIMULATION_INFO,
    CMD_QUERY_COMPUTE_MODE_RULES,
    CMD_ACQUIRE_COMPUTE_MODE_RESERVATION,
    CMD_RELEASE_COMPUTE_MODE_RESERVATION,
    CMD_ARCH_INFO,
    CMD_PCI_INFO,
    CMD_C2C_INFO,
    CMD_GSP_FEATURES,
    CMD_BYTE_TABLE,
    CMD_PREDICATE,
    CMD_BINARY_API_108,
    CMD_CC_CAPABILITIES,
    CMD_CLASS_LIST,
    CMD_HOST_CAPS,
    CMD_PCIE_GPU_ATOMICS,
    CMD_RC_RELEASE_WATCHDOG_REQUESTS,
    CMD_RC_SOFT_DISABLE_WATCHDOG,
    CMD_ENGINES,
    vaspace::CMD_VA_CAPS,
    vaspace::CMD_P2P_REGISTER_VA_SPACE,
    vaspace::CMD_P2P_UNREGISTER_VA_SPACE,
    memory::CMD_ADDR_SPACE_TYPE,
    memory::CMD_P2P_REGISTER_VIDMEM,
    memory::CMD_P2P_UNREGISTER_VIDMEM,
    channel::CMD_SCHEDULE,
    channel::CMD_SET_TIMESLICE,
    channel::CMD_PREEMPT,
    channel::CMD_CHANNEL_LIST,
    channel::CMD_CLASS_ENGINE_ID,
    channel::CMD_WORK_SUBMIT_TOKEN,
    channel::CMD_CTX_BUFFER_SIZE,
];

/// Workload commands on client, device, subdevice and BinaryApi objects without a body:
/// command, original handler `_nv<n>rm`, and the producer of the state the handler reads
/// that this driver lacks. Each answers NOT_SUPPORTED after the entry checks. "constructed"
/// is the oracle's GPU after the original's attach, without any state stage; the statuses
/// and byte differences against the capture of an initialized V100 were observed by
/// executing the original handler there. The chains are tabulated with their evidence in
/// the implementation notes (section 7.5).
pub static UNAVAILABLE: [(u32, u32, &str); 22] = [
    (0x13a, 19705, "per-pair P2P capabilities: needs an initialized GPU pair (status 0x1f on the constructed GPU) and the KernelBif and KernelNvlink link state of Init and Load"),
    (0x80_1307, 22176, "MemoryManager capability bits (_nv043913rm): equal to the capture once KernelMemorySystem and MemoryManager PreInitLocked have run in the oracle, but the writers of the twelve property bytes it reads were not traced"),
    (0x80_1909, 22243, "KernelPerf CUDA limit state"),
    (0x2080_0102, 57817, "GPU information table by index (_nv029324rm -> _nv060460rm): equal to the capture for the workload's eleven indexes after the PreInit prologue, but the per-index readers were not read"),
    (0x2080_0110, 57825, "name string: board identification from the VBIOS and the PCI id tables, built in the state stages (INVALID_STATE after the sweep)"),
    (0x2080_0111, 57842, "short name string (INVALID_STATE after the sweep)"),
    (0x2080_012f, 57871, "ECC units and counters: MemorySystem, Graphics, FIFO, PMU and NVLink objects after Load (NOT_SUPPORTED after the sweep)"),
    (0x2080_014a, 57810, "GPU UUID: produced with the PMU-provided identity during Load (status 0x31 after the sweep)"),
    (0x2080_0195, 57789, "compute policy configuration: PMU object state (status 0x31 after the sweep)"),
    (0x2080_1201, 58173, "KernelGraphics static information (kgraphicsLoadStaticInfo at PostLoad; the handler faults without it)"),
    (0x2080_1210, 58205, "preemption mode of a channel group's graphics context: the closed handler was not read (requirements open question 7)"),
    (0x2080_121b, 58169, "KernelGraphics static information (SM order): loaded as one unit by KernelGraphics PostLoad _nv041068rm, which needs a running FECS (status 0x16 in the oracle)"),
    (0x2080_1227, 58160, "KernelGraphics capability table (same static information)"),
    (0x2080_122a, 58170, "KernelGraphics static information (GPC mask; same unit)"),
    (0x2080_122b, 58182, "KernelGraphics static information (TPC masks; same unit)"),
    (0x2080_1303, 57667, "framebuffer information by index: indexes 0x17, 0x18, 0x19, 0x1b, 0x22, 0x23 equal the capture after the two memory PreInit bodies; RAM and heap sizes need MemorySystem and MemoryManager InitLocked, which do not run in the oracle (_nv045882rm faults in _nv044284rm)"),
    (0x2080_1803, 57434, "PCI BAR information: KernelBus+0x50c, +0x510, +0x550 as KernelBus PreInitLocked _nv039599rm leaves them (equal to the capture after it); its body was not read"),
    (0x2080_1823, 57427, "bus information by index: link state indexes (0xb, 0x2d, 6) still differ after OBJBIF and KernelBif InitLocked; they need the Load stage"),
    (0x2080_200a, 58209, "KernelPerf boost state (the handler faults after the sweep)"),
    (0x2080_2a0a, 57478, "copy-engine capabilities: the engine mask follows providers::kernel_ce, but the per-engine capability bits (OBJCE HAL +0x2a0, +0x278, +0x2f0, KernelCE HAL +0x160) and the NVLink-dependent bits were not read; the oracle's reply differs from the capture in six capability bytes"),
    (0x2080_3002, 57433, "NVLink status: KernelNvlink link state (executes; 260 bytes differ)"),
    (0x2080_3801, 57954, "graphics-manager floorsweeping information: KernelGraphicsManager and KernelMIGManager after Init (executes with an assertion; 11 bytes differ)"),
];

/// Number of byte entries behind 0x20808159 (GPU+0x6d66..=GPU+0x6d8e).
pub const BYTE_TABLE_ENTRIES: usize = 0x29;
/// `NV2080_MAX_SUBDEVICES`: the subdevice constructor refuses larger instance numbers.
pub const MAX_SUBDEVICES: u32 = 8;
pub const MAX_DEVICE_INSTANCE: u32 = 0x1f;

const DEVICE_FLAG_VASPACE_SIZE: u32 = 0x8;
const DEVICE_FLAG_RESTRICT_RANGE: u32 = 0x800;
const DEVICE_FLAG_2000: u32 = 0x2000;
const DEVICE_FLAG_4000: u32 = 0x4000;

/// What the original's probe and attach leave in the GPU object for the commands above.
/// The register-derived fields are named with the routine that fills them.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct GpuFacts {
    /// GPU+0xde0: PMC_BOOT_0 (BAR0 0x0), read by the attach.
    pub boot0: u32,
    /// GPU+0xcec: PCI device and vendor id, `_nv030601rm` from BAR0 0x88000.
    pub pci_device_id: u32,
    /// GPU+0xcf4: PCI subsystem and subsystem vendor id, from BAR0 0x8802c.
    pub pci_subsystem_id: u32,
    /// GPU+0xcf8: PCI revision, low byte of BAR0 0x88008.
    pub pci_revision: u32,
    /// BAR0 0x1373a0 and 0x21c04 as the attach-time fuse query of the display engines read
    /// them; `None` while the driver has not read them from the GPU.
    pub display_fuse: Option<DisplayFuse>,
    /// Whether the missing-engine sweep of PreInit has been applied to the class database.
    pub swept: bool,
    /// The copy-engine topology (`providers::kernel_ce`).
    pub ce: CeState,
    /// The framebuffer range the physical memory allocator manages, once the memory
    /// manager's heap exists (`rmapi::memory`); `None` leaves video memory unavailable.
    pub video: Option<VideoRegion>,
    pub props: GpuProps,
}

/// What is known of the copy-engine class update of KernelCE StateLoad.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CeState {
    /// The load has not run: every constructed copy engine still owns its classes.
    NotLoaded,
    /// The load is taken as done but the PCE-LCE registers could not be read.
    Unknown,
    /// The PCE-LCE words the registers held.
    Loaded(CeMapping),
}

/// Bytes and words of the GPU object that no routine of this driver produces. The values a
/// GV100 has after the original's constructors are the defaults (all zero); the oracle
/// varies each to pin the handler logic.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct GpuProps {
    /// GPU+0xe00 (IS_VIRTUAL).
    pub is_virtual: bool,
    /// GPU+0x4de6 (passthrough).
    pub passthru: bool,
    /// GPU+0x4de3, +0x4de4, +0x4de5, +0x90e, +0x4de2: simulation and emulation properties.
    /// On hardware `_nv030643rm` derives them from BAR0 0x1070 during the attach.
    pub simulation: [bool; 5],
    /// GPU+0xd38, the fourth field of 0x20801701. No attach routine writes it.
    pub subrevision: u8,
    /// GPU+0x541f, the reply of 0x20808162 on GV100.
    pub byte_541f: u8,
    /// GPU+0x6d66.., the replies of 0x20808159.
    pub byte_table: [u8; BYTE_TABLE_ENTRIES],
    /// GPU+0x1e2c: compute mode rules (0 default, 1 exclusive thread, 2 prohibited,
    /// 3 exclusive process). Set by 0x20800130, which has no body here.
    pub compute_mode_rules: u32,
    /// GPU+0x1e34: client that holds the compute-mode reservation, or 0.
    pub compute_reservation: u32,
    /// GPU+0x93f, an input of the host capabilities (0x801402).
    pub byte_93f: bool,
    /// OBJBIF+0xbf0..: the PCIe atomics records (0x2080182a). Zero after the constructors.
    pub atomics: Atomics,
    /// KernelRc watchdog request counts and flags (0x2080220c, 0x20802210).
    pub watchdog: Watchdog,
}

impl GpuProps {
    pub const fn new() -> Self {
        Self {
            is_virtual: false,
            passthru: false,
            simulation: [false; 5],
            subrevision: 0,
            byte_541f: 0,
            byte_table: [0; BYTE_TABLE_ENTRIES],
            compute_mode_rules: 0,
            compute_reservation: 0,
            byte_93f: false,
            atomics: Atomics::new(),
            watchdog: Watchdog::new(),
        }
    }
}

impl Default for GpuProps {
    fn default() -> Self {
        Self::new()
    }
}

impl GpuFacts {
    pub const fn new(boot0: u32, device_id: u32, subsystem_id: u32, revision: u8) -> Self {
        Self {
            boot0,
            pci_device_id: device_id,
            pci_subsystem_id: subsystem_id,
            pci_revision: revision as u32,
            display_fuse: None,
            swept: false,
            ce: CeState::NotLoaded,
            video: None,
            props: GpuProps::new(),
        }
    }
    /// State of the class database, when its inputs are known. After the sweep the display
    /// fuse decides which records are left; without a read of it the list is unavailable.
    pub fn class_stage(&self) -> Option<Stage> {
        if !self.swept {
            return Some(Stage::Constructed);
        }
        let fuse = self.display_fuse?;
        Some(match self.ce {
            CeState::Loaded(mapping) => kernel_ce::stage(fuse, &mapping),
            // With the mapping unknown the class list is taken as unaffected, which holds
            // unless every copy engine is stubbed.
            CeState::NotLoaded | CeState::Unknown => Stage::Swept(fuse),
        })
    }
    /// The class database the engine table is built from; unknown when the copy-engine
    /// registers were not read.
    pub fn engine_stage(&self) -> Option<Stage> {
        if self.swept && self.ce == CeState::Unknown {
            return None;
        }
        self.class_stage()
    }
    /// `_nv030823rm`: architecture, implementation and revision from PMC_BOOT_0.
    pub fn arch(&self) -> [u32; 3] {
        let boot0 = self.boot0;
        let architecture = (boot0 >> 3 & 0x20 | boot0 >> 24 & 0x1f) << 4;
        let implementation = boot0 >> 20 & 0xf;
        let revision = (boot0 >> 4 & 0xf) << 4 | boot0 & 0xf;
        [architecture, implementation, revision]
    }
    /// The chip the commands of this module were established for.
    pub fn is_gv100(&self) -> bool {
        let [architecture, implementation, _] = self.arch();
        (architecture, implementation) == (0x140, 0)
    }
}

/// System-wide inputs of the commands above.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SystemProps {
    /// System object +0x67 (0x27b).
    pub memop: bool,
    /// System object +0x6c, +0x6d, +0x6e (0x136).
    pub fabric: [bool; 3],
    /// System object +0xa4, +0xa5, +0xa7, +0xa8: confidential-computing state of the CPU
    /// side, which the original takes from the `os_cc_*` probes at construction.
    pub cc: [bool; 4],
    /// `os_is_grid_supported()`.
    pub grid_supported: bool,
    /// The chipset object (system+0x208): inputs of the host capabilities (0x801402).
    pub chipset: Chipset,
}

impl SystemProps {
    pub const fn new() -> Self {
        Self {
            memop: false,
            fabric: [false; 3],
            cc: [false; 4],
            grid_supported: false,
            chipset: Chipset::new(),
        }
    }
}

impl Default for SystemProps {
    fn default() -> Self {
        Self::new()
    }
}

fn put(params: &mut [u8], offset: usize, value: u32) {
    params[offset..offset + 4].copy_from_slice(&value.to_le_bytes());
}
fn get(params: &[u8], offset: usize) -> u32 {
    u32::from_le_bytes(params[offset..offset + 4].try_into().unwrap())
}
fn quad(params: &[u8], offset: usize) -> u64 {
    u64::from_le_bytes(params[offset..offset + 8].try_into().unwrap())
}
/// A byte copy the compiler does not lower to a `memcpy` call: the kernel build of this
/// crate cannot link one.
fn copy_block(target: &mut [u8], source: &[u8]) {
    for (to, from) in target.iter_mut().zip(source) {
        *to = core::hint::black_box(*from);
    }
}
fn clear(params: &mut [u8]) {
    for byte in params.iter_mut() {
        *byte = core::hint::black_box(0);
    }
}

/// 0x800289 `NV0080_CTRL_CMD_GPU_GET_VIRTUALIZATION_MODE` (8 bytes): mode word and the GRID
/// byte; the three bytes after it are not written. Modes 3 and 4 need a vGPU hypervisor
/// host, which Linux bare metal is not (`os_is_vgx_hyper` is false).
pub fn virtualization_mode(system: &SystemProps, gpu: &GpuProps, params: &mut [u8]) -> NvStatus {
    params[4] = u8::from(system.grid_supported);
    let mode = if gpu.is_virtual {
        2
    } else if gpu.passthru {
        1
    } else {
        0
    };
    put(params, 0, mode);
    status::OK
}

/// 0x20800119 `NV2080_CTRL_CMD_GPU_GET_SIMULATION_INFO` (4 bytes) for a chip that is not
/// one of the two the closed handler special-cases (`_nv054300rm`; GV100 is neither).
pub fn simulation_info(gpu: &GpuProps, params: &mut [u8]) -> NvStatus {
    let [p4de3, p4de4, p4de5, p90e, p4de2] = gpu.simulation;
    let kind = if p4de3 {
        1
    } else if p4de4 {
        3
    } else if p4de5 {
        4
    } else if p90e {
        5
    } else if p4de2 {
        0xffff_ffff
    } else {
        0
    };
    put(params, 0, kind);
    status::OK
}

/// 0x20801701 `NV2080_CTRL_CMD_MC_GET_ARCH_INFO` (16 bytes).
pub fn arch_info(gpu: &GpuFacts, params: &mut [u8]) -> NvStatus {
    let [architecture, implementation, revision] = gpu.arch();
    clear(params);
    put(params, 0, architecture);
    put(params, 4, implementation);
    put(params, 8, revision);
    params[12] = gpu.props.subrevision;
    status::OK
}

/// 0x20801801 `NV2080_CTRL_CMD_BUS_GET_PCI_INFO` (16 bytes) of a PCI GPU.
pub fn pci_info(gpu: &GpuFacts, params: &mut [u8]) -> NvStatus {
    put(params, 0, gpu.pci_device_id);
    put(params, 4, gpu.pci_subsystem_id);
    put(params, 8, gpu.pci_revision);
    put(params, 12, gpu.pci_device_id >> 16);
    status::OK
}

/// 0x20808159 (332 bytes, closed-only): a count of 1..=41 followed by (index, value)
/// pairs; each value becomes the byte GPU+0x6d66+index. A count outside the range, or any
/// index of 41 or more, is INVALID_ARGUMENT and nothing reaches the caller.
pub fn byte_table(gpu: &GpuProps, params: &mut [u8]) -> NvStatus {
    let count = get(params, 0) as usize;
    if count == 0 || count > BYTE_TABLE_ENTRIES {
        return status::INVALID_ARGUMENT;
    }
    if (0..count).any(|entry| get(params, 4 + 8 * entry) as usize >= BYTE_TABLE_ENTRIES) {
        return status::INVALID_ARGUMENT;
    }
    for entry in 0..count {
        let index = get(params, 4 + 8 * entry) as usize;
        put(params, 8 + 8 * entry, u32::from(gpu.byte_table[index]));
    }
    status::OK
}

/// 0xcb330101 `NV_CONF_COMPUTE_CTRL_CMD_SYSTEM_GET_CAPABILITIES` (6 bytes). Byte 0 is the
/// CPU capability; bytes 1..=5 come from the GPU manager's confidential-computing
/// capabilities, which stay clear without a ConfidentialCompute engine (a GV100 has none).
pub fn cc_capabilities(system: &SystemProps, params: &mut [u8]) -> NvStatus {
    let [enabled, a5, a7, a8] = system.cc;
    clear(params);
    params[0] = match (enabled, a5, a7, a8) {
        (false, ..) => 0,
        (true, true, ..) => 3,
        (true, false, true, _) => 4,
        (true, false, false, true) => 2,
        (true, false, false, false) => 1,
    };
    status::OK
}

/// 0x20800145: the client takes the compute-mode reservation of the GPU.
pub fn acquire_reservation(gpu: &mut GpuProps, client: u32) -> NvStatus {
    match gpu.compute_mode_rules {
        0 => {}
        2 => return status::STATE_IN_USE,
        _ if gpu.compute_reservation != 0 => return status::STATE_IN_USE,
        _ => {}
    }
    gpu.compute_reservation = client;
    status::OK
}

/// 0x20800146: only the holder can release.
pub fn release_reservation(gpu: &mut GpuProps, client: u32) -> NvStatus {
    if gpu.compute_reservation == client {
        gpu.compute_reservation = 0;
        status::OK
    } else {
        status::STATE_IN_USE
    }
}

/// 0x800292 `NV0080_CTRL_CMD_GPU_GET_CLASSLIST_V2` (804 bytes): the handler stores the
/// capacity 200 in the count word, then `gpuGetClassList` writes the classes and the count.
/// With more classes than the capacity the status is 0x3a and the count word keeps 200.
pub fn class_list(stage: Stage, params: &mut [u8]) -> NvStatus {
    put(params, 0, class_db::CLASS_LIST_CAPACITY);
    let (head, list) = params.split_at_mut(4);
    match class_db::class_list(stage, class_db::CLASS_LIST_CAPACITY, list) {
        Ok(count) => {
            head.copy_from_slice(&count.to_le_bytes());
            status::OK
        }
        Err(status) => status,
    }
}

/// 0x801402 `NV0080_CTRL_CMD_HOST_GET_CAPS_V2` (3 bytes) of a one-GPU device.
pub fn host_caps(system: &SystemProps, gpu: &GpuProps, params: &mut [u8]) -> NvStatus {
    params[..kernel_bus::HOST_CAPS_BYTES]
        .copy_from_slice(&kernel_bus::host_caps(&system.chipset, gpu.byte_93f));
    status::OK
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    /// `instance` is the device instance.
    Device,
    /// `instance` is the subdevice instance.
    Subdevice,
    BinaryApi,
    ConfidentialCompute,
    /// 0x90f1; its state is in the space table.
    VaSpace,
    /// 0x503c; its registrations are in the P2P table.
    ThirdPartyP2p,
    /// 0x40, 0x3e, 0x50a0 or 0x71; its state is in the memory table.
    Memory,
    /// 0xa06c, 0x9067, 0xc36f, 0xc3c0 and 0xc3b5; their state is in the channel table.
    ChannelGroup,
    ContextShare,
    Channel,
    EngineObject,
    /// 0x79; its registration is in the event table.
    Event,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Entry {
    pub client: u32,
    pub handle: u32,
    pub parent: u32,
    pub kind: Kind,
    /// GPU id of the GPU the object is bound to; 0 for objects without one.
    pub gpu_id: u32,
    pub instance: u32,
    /// GPU instance the control cache files this object's replies under: the original
    /// records it when a device or a subdevice is allocated and drops it at their release.
    pub cache_instance: Option<u8>,
    /// RC watchdog requests of a subdevice (Subdevice +0x689..+0x68b).
    pub watchdog: Requests,
    /// VA mode of a device (`NV_DEVICE_ALLOCATION_VAMODE_*`).
    pub va_mode: u32,
    /// A device made without VA flags and sizes: its default address space is the plain one.
    pub va_plain: bool,
}

/// Address spaces and ThirdPartyP2P objects a node can hold; a full table answers
/// INSUFFICIENT_RESOURCES where the original would allocate.
pub const VA_SPACES: usize = 32;
pub const P2P_OBJECTS: usize = 8;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct SpaceEntry {
    client: u32,
    handle: u32,
    space: Constructed,
    /// The page directory the owner of an externally owned space registered.
    directory: Option<PageDir>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct P2pEntry {
    client: u32,
    handle: u32,
    state: P2p,
}

/// State of the GPU-bound objects, beside the resource server's handle database.
pub struct GpuClasses<const N: usize> {
    entries: [Option<Entry>; N],
    spaces: [Option<SpaceEntry>; VA_SPACES],
    p2p: [Option<P2pEntry>; P2P_OBJECTS],
    /// Memory objects and their CPU mappings (`rmapi::memory`).
    pub memory: memory::Table,
    /// Channel groups, context shares, channels and engine objects (`rmapi::channel`).
    pub channels: channel::Table,
    /// OS event records and registered events (`rmapi::event`).
    pub events: event::Table,
    /// Handles in the order the server destroyed them (the oracle comparison reads it).
    #[cfg(test)]
    pub destroyed: std::vec::Vec<u32>,
}

impl<const N: usize> Default for GpuClasses<N> {
    fn default() -> Self {
        Self::new()
    }
}

impl<const N: usize> GpuClasses<N> {
    pub const fn new() -> Self {
        Self {
            entries: [None; N],
            spaces: [None; VA_SPACES],
            p2p: [None; P2P_OBJECTS],
            memory: memory::Table::new(),
            channels: channel::Table::new(),
            events: event::Table::new(),
            #[cfg(test)]
            destroyed: std::vec::Vec::new(),
        }
    }
    pub fn find(&self, client: u32, handle: u32) -> Option<Entry> {
        self.entries
            .iter()
            .flatten()
            .find(|entry| entry.client == client && entry.handle == handle)
            .copied()
    }
    /// The first device bound to `gpu_id`, in table order.
    pub fn device_on(&self, gpu_id: u32) -> Option<Entry> {
        self.entries
            .iter()
            .flatten()
            .find(|entry| entry.kind == Kind::Device && entry.gpu_id == gpu_id)
            .copied()
    }
    pub fn len(&self) -> usize {
        self.entries.iter().flatten().count()
    }
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }
    fn insert(&mut self, entry: Entry) -> NvStatus {
        match self.entries.iter_mut().find(|slot| slot.is_none()) {
            Some(slot) => {
                *slot = Some(entry);
                status::OK
            }
            None => status::INSUFFICIENT_RESOURCES,
        }
    }
    fn find_mut(&mut self, client: u32, handle: u32) -> Option<&mut Entry> {
        self.entries
            .iter_mut()
            .flatten()
            .find(|entry| entry.client == client && entry.handle == handle)
    }
    /// The control cache's GPU attribute of an object.
    pub fn cache_instance(&self, client: u32, handle: u32) -> Option<u8> {
        self.find(client, handle)?.cache_instance
    }
    /// The address space behind a 0x90f1 object.
    pub fn space(&self, client: u32, handle: u32) -> Option<VaSpace> {
        self.spaces
            .iter()
            .flatten()
            .find(|entry| entry.client == client && entry.handle == handle)
            .map(|entry| match entry.space {
                Constructed::New(space) => space,
                Constructed::DeviceDefault => VaSpace::DEVICE_DEFAULT,
            })
    }
    /// Records (or with `None` forgets) the page directory of an externally owned
    /// address space: what `gvaspaceExternalRootDirCommit` `_nv034568rm` and
    /// `gvaspaceExternalRootDirRevoke` `_nv034570rm` leave in the space. The UVM side
    /// calls this from its `set_page_directory` and `unset_page_directory`; a context
    /// share or a channel in the space needs the directory (`rmapi::channel`).
    pub fn set_page_directory(
        &mut self,
        client: u32,
        handle: u32,
        directory: Option<PageDir>,
    ) -> NvStatus {
        let Some(entry) = self
            .spaces
            .iter_mut()
            .flatten()
            .find(|entry| entry.client == client && entry.handle == handle)
        else {
            return status::OBJECT_NOT_FOUND;
        };
        match entry.space {
            Constructed::New(space) if space.externally_owned => {
                entry.directory = directory;
                status::OK
            }
            _ => status::INVALID_ARGUMENT,
        }
    }
    /// The device at or above an object.
    fn ancestor_device(&self, client: u32, handle: u32) -> Option<Entry> {
        let mut entry = self.find(client, handle)?;
        for _ in 0..8 {
            if entry.kind == Kind::Device {
                return Some(entry);
            }
            entry = self.find(client, entry.parent)?;
        }
        None
    }
    fn p2p_mut(&mut self, client: u32, handle: u32) -> Option<&mut P2p> {
        self.p2p
            .iter_mut()
            .flatten()
            .find(|entry| entry.client == client && entry.handle == handle)
            .map(|entry| &mut entry.state)
    }
    /// The device above a device or subdevice entry.
    fn device_of(&self, entry: &Entry) -> Option<Entry> {
        match entry.kind {
            Kind::Device => Some(*entry),
            Kind::Subdevice => self.find(entry.client, entry.parent),
            _ => None,
        }
    }
    fn remove(&mut self, client: u32, handle: u32) -> Option<Entry> {
        for slot in self.spaces.iter_mut() {
            if slot.is_some_and(|entry| entry.client == client && entry.handle == handle) {
                *slot = None;
            }
        }
        for slot in self.p2p.iter_mut() {
            if slot.is_some_and(|entry| entry.client == client && entry.handle == handle) {
                *slot = None;
            }
        }
        self.entries
            .iter_mut()
            .find(|slot| slot.is_some_and(|entry| entry.client == client && entry.handle == handle))
            .and_then(Option::take)
    }
}

/// The other objects of a client as the channel classes look them up.
struct View<'a> {
    entries: &'a [Option<Entry>],
    spaces: &'a [Option<SpaceEntry>],
    memory: &'a memory::Table,
    /// The device above the object of the request.
    device: Option<Entry>,
}

impl Resolver for View<'_> {
    fn space(&self, client: u32, handle: u32) -> Result<SpaceInfo, NvStatus> {
        if handle == 0 {
            // The default space of the device; a device in MULTIPLE_VASPACES mode has none.
            return match self.device {
                Some(device) if device.va_mode != 2 && device.va_plain => Ok(SpaceInfo {
                    handle: 0,
                    space: VaSpace::DEVICE_DEFAULT,
                    directory: None,
                }),
                _ => Err(status::INVALID_STATE),
            };
        }
        if handle == client {
            // The client's own object is not an address space.
            return Err(status::INVALID_OBJECT_HANDLE);
        }
        let entry = self
            .entries
            .iter()
            .flatten()
            .find(|entry| entry.client == client && entry.handle == handle)
            .ok_or(status::OBJECT_NOT_FOUND)?;
        if entry.kind != Kind::VaSpace {
            return Err(status::INVALID_OBJECT_HANDLE);
        }
        let entry = self
            .spaces
            .iter()
            .flatten()
            .find(|entry| entry.client == client && entry.handle == handle)
            .ok_or(status::INVALID_STATE)?;
        Ok(SpaceInfo {
            handle,
            space: match entry.space {
                Constructed::New(space) => space,
                Constructed::DeviceDefault => VaSpace::DEVICE_DEFAULT,
            },
            directory: entry.directory,
        })
    }
    fn memory(&self, client: u32, handle: u32) -> Option<MemoryInfo> {
        self.memory.find(client, handle).map(|object| MemoryInfo {
            size: object.size,
            backing: object.backing,
        })
    }
}

/// The class behaviour for one request: the object table and the GPUs it refers to.
pub struct Bound<'a, const N: usize> {
    pub classes: &'a mut GpuClasses<N>,
    pub gpus: &'a mut GpuTable,
    /// The operating-system side of memory objects.
    pub os: &'a mut dyn OsMemory,
    /// The hardware side of the channel classes.
    pub engine: &'a mut dyn Engine,
    /// The nested user buffer of a command that has one (0x80170d: the channel handles
    /// in, the channel ids out); empty when the adapter copied none.
    pub nested: &'a mut [u8],
}

impl<const N: usize> Bound<'_, N> {
    /// Device: the allocation prologue `_nv054074rm`, then the constructor `_nv022139rm`.
    fn device(&mut self, object: &ObjectRef, params: &[u8], scope: &Scope) -> NvStatus {
        // Prologue: the device class needs its parameter block and a GPU that
        // gpumgrGetGpu returns (an initialized one) for the device instance.
        if params.len() < 56 {
            return status::INVALID_ARGUMENT;
        }
        let instance = get(params, 0);
        if instance > MAX_DEVICE_INSTANCE {
            return status::INVALID_ARGUMENT;
        }
        // gpumgrGetDeviceGpuMask of an unused instance is empty and the original then
        // looks at GPU instance 0.
        let prologue = self
            .gpus
            .attached_device(instance)
            .or_else(|| self.gpus.attached_instance(0));
        if prologue.is_none() {
            return status::INVALID_STATE;
        }
        let share = get(params, 4);
        let flags = get(params, 16);
        let (va_size, va_start, va_limit) = (quad(params, 24), quad(params, 32), quad(params, 40));
        if flags & DEVICE_FLAG_RESTRICT_RANGE != 0 && (va_limit < va_start || va_limit == 0) {
            return status::INVALID_ARGUMENT;
        }
        let Some(gpu_id) = self.gpus.attached_device(instance) else {
            return status::INVALID_CLASS;
        };
        if share != 0 && share != object.client {
            match (scope.owner_of)(share) {
                None => return status::INVALID_OBJECT_HANDLE,
                Some(owner) if owner != scope.caller.owner => return status::INVALID_CLIENT,
                Some(_) => {}
            }
        }
        if flags & DEVICE_FLAG_VASPACE_SIZE != 0 && va_size == 0 {
            return status::INVALID_ARGUMENT;
        }
        if flags & DEVICE_FLAG_4000 != 0 && flags & DEVICE_FLAG_2000 == 0 {
            return status::INVALID_ARGUMENT;
        }
        // osIsGpuAccessible: the calling process holds the GPU's device node open. The
        // original asks this of every caller that is not kernel-privileged.
        if !self.gpus.accessible(gpu_id, scope.caller) {
            return status::INSUFFICIENT_PERMISSIONS;
        }
        self.classes.insert(Entry {
            client: object.client,
            handle: object.handle,
            parent: object.parent,
            kind: Kind::Device,
            gpu_id,
            instance,
            cache_instance: self.gpus.instance_of(gpu_id).map(|instance| instance as u8),
            watchdog: Requests::default(),
            va_mode: get(params, 48),
            va_plain: flags == 0 && va_size == 0 && va_start == 0 && va_limit == 0,
        })
    }

    /// Subdevice (`_nv057381rm`): an instance below 8 that the device does not have yet.
    fn subdevice(&mut self, object: &ObjectRef, params: &[u8]) -> NvStatus {
        let Some(device) = self.classes.find(object.client, object.parent) else {
            return status::INVALID_OBJECT_PARENT;
        };
        let instance = if params.len() >= 4 { get(params, 0) } else { 0 };
        if instance >= MAX_SUBDEVICES {
            return status::INVALID_CLASS;
        }
        let duplicate = self.classes.entries.iter().flatten().any(|entry| {
            entry.kind == Kind::Subdevice
                && entry.client == object.client
                && entry.parent == object.parent
                && entry.instance == instance
        });
        if duplicate {
            return status::INSUFFICIENT_RESOURCES;
        }
        self.classes.insert(Entry {
            client: object.client,
            handle: object.handle,
            parent: object.parent,
            kind: Kind::Subdevice,
            gpu_id: device.gpu_id,
            instance,
            cache_instance: device.cache_instance,
            watchdog: Requests::default(),
            va_mode: 0,
            va_plain: false,
        })
    }

    /// 0x90f1 under a device or a subdevice (`vaspace::construct`).
    fn va_space(&mut self, object: &ObjectRef, params: &mut [u8]) -> NvStatus {
        let Some(device) = self
            .classes
            .find(object.client, object.parent)
            .and_then(|parent| self.classes.device_of(&parent))
        else {
            return status::INVALID_OBJECT_PARENT;
        };
        if !self
            .gpus
            .facts_mut(device.gpu_id)
            .is_some_and(|facts| facts.is_gv100())
        {
            // The format constants of `vaspace` are a GV100's.
            return status::NOT_SUPPORTED;
        }
        let default = (device.va_mode != 2 && device.va_plain).then_some(VaSpace::DEVICE_DEFAULT);
        if get(params, 0) == 3 && device.va_mode != 2 && !device.va_plain {
            return status::NOT_SUPPORTED;
        }
        let space = match vaspace::construct(params, device.va_mode, default.as_ref()) {
            Ok(space) => space,
            Err(status) => return status,
        };
        let Some(slot) = self.classes.spaces.iter_mut().find(|slot| slot.is_none()) else {
            return status::INSUFFICIENT_RESOURCES;
        };
        *slot = Some(SpaceEntry {
            client: object.client,
            handle: object.handle,
            space,
            directory: None,
        });
        let result = self.child(object, Kind::VaSpace);
        if result != status::OK {
            self.classes.remove(object.client, object.handle);
        }
        result
    }

    /// 0x503c under a subdevice (`_nv059452rm`).
    fn third_party_p2p(&mut self, object: &ObjectRef, params: &[u8]) -> NvStatus {
        let result = vaspace::p2p_type(params);
        if result != status::OK {
            return result;
        }
        let Some(slot) = self.classes.p2p.iter_mut().find(|slot| slot.is_none()) else {
            return status::INSUFFICIENT_RESOURCES;
        };
        *slot = Some(P2pEntry {
            client: object.client,
            handle: object.handle,
            state: P2p::new(),
        });
        let result = self.child(object, Kind::ThirdPartyP2p);
        if result != status::OK {
            self.classes.remove(object.client, object.handle);
        }
        result
    }

    /// 0x801806 on a device: the space named by the handle at +164, or the device's own.
    fn va_caps(&self, device: &Entry, params: &mut [u8]) -> NvStatus {
        let handle = get(params, 164);
        let space = if handle == 0 {
            if device.va_mode == 2 {
                return status::INVALID_STATE;
            }
            if !device.va_plain {
                return status::NOT_SUPPORTED;
            }
            VaSpace::DEVICE_DEFAULT
        } else {
            match self.classes.find(device.client, handle) {
                None => return status::OBJECT_NOT_FOUND,
                Some(entry) if entry.kind != Kind::VaSpace => return status::INVALID_OBJECT_HANDLE,
                Some(_) => match self.classes.space(device.client, handle) {
                    Some(space) => space,
                    None => return status::INVALID_STATE,
                },
            }
        };
        vaspace::va_caps(&space, params)
    }

    /// The device above the parent of a new object, with the GPU id.
    fn device_above(&self, object: &ObjectRef) -> Option<Entry> {
        self.classes
            .find(object.client, object.parent)
            .and_then(|parent| self.classes.device_of(&parent))
    }

    /// Enters a constructed memory object into both tables.
    fn memory_entry(&mut self, object: &ObjectRef, entry: memory::Object) -> NvStatus {
        if let Err(status) = self.classes.memory.insert(entry) {
            return status;
        }
        let result = self.child(object, Kind::Memory);
        if result != status::OK {
            self.classes.memory.remove(object.client, object.handle);
        }
        result
    }

    /// 0x40 (`memory::video`): frames of the GPU's physical memory allocator.
    fn video_memory(&mut self, object: &ObjectRef, params: &mut [u8]) -> NvStatus {
        let Some(device) = self.device_above(object) else {
            return status::INVALID_OBJECT_PARENT;
        };
        let region = match self.gpus.facts_mut(device.gpu_id) {
            Some(facts) if facts.is_gv100() => facts.video,
            _ => None,
        };
        let Some(region) = region else {
            // No memory manager heap for this GPU (the first open has not built one).
            return status::NOT_SUPPORTED;
        };
        if !self.classes.memory.has_room() {
            return status::INSUFFICIENT_RESOURCES;
        }
        let table = &self.classes.memory;
        let used = |index: usize| table.video_extent(device.gpu_id, index);
        let granted = match memory::video(params, &region, &used) {
            Ok(granted) => granted,
            Err(status) => return status,
        };
        self.memory_entry(
            object,
            memory::Object {
                client: object.client,
                handle: object.handle,
                gpu: device.gpu_id,
                size: granted.size,
                backing: Backing::Video {
                    offset: granted.offset,
                    bytes: granted.size,
                    page: granted.page,
                },
                p2p: 0,
            },
        )
    }

    /// 0x3e (`memory::system`): pages of the operating system.
    fn system_memory(&mut self, object: &ObjectRef, params: &mut [u8]) -> NvStatus {
        let Some(device) = self.device_above(object) else {
            return status::INVALID_OBJECT_PARENT;
        };
        if !self.classes.memory.has_room() {
            return status::INSUFFICIENT_RESOURCES;
        }
        let mut reply = [0u8; memory::PARAMS];
        copy_block(&mut reply, &params[..memory::PARAMS]);
        let request = match memory::system(&mut reply) {
            Ok(request) => request,
            Err(status) => return status,
        };
        let count = request.size / 0x1000;
        let pages = match self.os.alloc_pages(
            device.gpu_id,
            count,
            request.page,
            request.contiguous,
            request.cache,
            request.node,
        ) {
            Ok(pages) => pages,
            Err(status) => return status,
        };
        if let Some(refused) = request.refused {
            self.os.free_pages(
                device.gpu_id,
                pages,
                count,
                request.contiguous,
                request.cache,
            );
            return refused;
        }
        if request.kernel_mapping {
            if let Err(status) = self.os.kernel_map(device.gpu_id, pages, request.size) {
                self.os.free_pages(
                    device.gpu_id,
                    pages,
                    count,
                    request.contiguous,
                    request.cache,
                );
                return status;
            }
        }
        copy_block(&mut params[..memory::PARAMS], &reply);
        self.memory_entry(
            object,
            memory::Object {
                client: object.client,
                handle: object.handle,
                gpu: device.gpu_id,
                size: request.size,
                backing: Backing::System {
                    pages,
                    contiguous: request.contiguous,
                    cache: request.cache,
                    gpu_cacheable: request.gpu_cacheable,
                    kernel_mapped: request.kernel_mapping,
                },
                p2p: 0,
            },
        )
    }

    /// 0x50a0 (`memory::virtual_memory`): a range of an RM-managed address space.
    fn virtual_memory(&mut self, object: &ObjectRef, params: &mut [u8]) -> NvStatus {
        let Some(device) = self.device_above(object) else {
            return status::INVALID_OBJECT_PARENT;
        };
        if let Err(status) = memory::virtual_prologue(params) {
            return status;
        }
        // vaspaceGetByHandleOrDeviceDefault.
        let handle = get(params, 108);
        let space = if handle == 0 {
            if device.va_mode == 2 {
                return status::INVALID_STATE;
            }
            // Reservations in a device's own address space are not established.
            return status::NOT_SUPPORTED;
        } else {
            match self.classes.find(object.client, handle) {
                None => return status::OBJECT_NOT_FOUND,
                Some(entry) if entry.kind != Kind::VaSpace => return status::INVALID_OBJECT_HANDLE,
                Some(_) => match self.classes.space(object.client, handle) {
                    Some(space) => space,
                    None => return status::INVALID_STATE,
                },
            }
        };
        if !self.classes.memory.has_room() {
            return status::INSUFFICIENT_RESOURCES;
        }
        let heap = memory::Heap {
            start: space.start,
            limit: space.limit,
            externally_owned: space.externally_owned,
        };
        let table = &self.classes.memory;
        let used = |index: usize| table.virtual_extent(object.client, handle, index);
        let reserves = memory::virtual_reserves(params);
        let mut reply = [0u8; memory::PARAMS];
        copy_block(&mut reply, &params[..memory::PARAMS]);
        let range = match memory::virtual_memory(&mut reply, &heap, &used) {
            Ok(range) => range,
            Err(status) => return status,
        };
        if let (true, Some(range)) = (reserves, range) {
            let size = range.last - range.base + 1;
            if self.os.reserve_page_tables(device.gpu_id, range.base, size) != status::OK {
                // The original does not give the range back to the address heap: it is
                // lost until the address space goes.
                let _ = self.classes.memory.insert(memory::Object {
                    client: object.client,
                    handle: 0,
                    gpu: device.gpu_id,
                    size,
                    backing: Backing::Virtual {
                        space: handle,
                        range: Some(range),
                    },
                    p2p: 0,
                });
                return status::INSUFFICIENT_RESOURCES;
            }
        }
        copy_block(&mut params[..memory::PARAMS], &reply);
        self.memory_entry(
            object,
            memory::Object {
                client: object.client,
                handle: object.handle,
                gpu: device.gpu_id,
                size: quad(params, 64),
                backing: Backing::Virtual {
                    space: handle,
                    range,
                },
                p2p: 0,
            },
        )
    }

    /// 0x71 as `NV_ESC_RM_ALLOC_MEMORY` builds it: a pinned page array (descriptor type 1)
    /// whose token is the descriptor. Any other request for the class is not established.
    fn os_descriptor_memory(
        &mut self,
        object: &ObjectRef,
        params: &mut [u8],
        scope: &Scope,
    ) -> NvStatus {
        let Some(device) = self.device_above(object) else {
            return status::INVALID_OBJECT_PARENT;
        };
        if !scope.caller.pinned || get(params, 32) != 1 {
            return status::NOT_SUPPORTED;
        }
        let (attr, attr2) = (get(params, 8), get(params, 12));
        let (lock, limit) = (quad(params, 16), quad(params, 24));
        // osCreateMemFromOsDescriptor, then osCreateOsDescriptorFromPageArray.
        if limit == 0 {
            return status::INVALID_PARAM_STRUCT;
        }
        if !matches!(attr >> 29, 1 | 5) || attr >> 27 & 3 == 2 {
            return status::INVALID_FLAGS;
        }
        if !self.classes.memory.has_room() {
            return status::INSUFFICIENT_RESOURCES;
        }
        let count = 1 + limit / 0x1000;
        let pages =
            match self
                .os
                .register_user_pages(device.gpu_id, lock, count, attr2 >> 25 & 3 == 2)
            {
                Ok(pages) => pages,
                Err(status) => return status,
            };
        let result = self.memory_entry(
            object,
            memory::Object {
                client: object.client,
                handle: object.handle,
                gpu: device.gpu_id,
                size: count * 0x1000,
                backing: Backing::UserPages {
                    lock,
                    pages,
                    writable: attr2 & 0x40_0000 == 0,
                },
                p2p: 0,
            },
        );
        if result != status::OK {
            self.os.unregister_user_pages(device.gpu_id, pages, count);
        }
        result
    }

    /// 0xd01 `NV0000_CTRL_CMD_CLIENT_GET_ADDR_SPACE_TYPE` (`_nv019591rm`): the address
    /// space behind an object of the client. Register windows (0xc361, 0x90e6) have no
    /// class here yet.
    fn address_space_type(&self, client: u32, params: &mut [u8]) -> NvStatus {
        let handle = get(params, 0);
        if handle == client {
            return status::INVALID_OBJECT;
        }
        let Some(entry) = self.classes.find(client, handle) else {
            return status::OBJECT_NOT_FOUND;
        };
        let kind = match entry.kind {
            Kind::Memory => match self
                .classes
                .memory
                .find(client, handle)
                .map(|object| object.backing)
            {
                Some(Backing::Video { .. }) => memory::ADDR_SPACE_FBMEM,
                Some(Backing::System { .. } | Backing::UserPages { .. }) => {
                    memory::ADDR_SPACE_SYSMEM
                }
                Some(Backing::Virtual { .. }) => return status::INVALID_ARGUMENT,
                None => return status::INVALID_STATE,
            },
            // An object without a GPU behind it.
            Kind::ConfidentialCompute => return status::INVALID_OBJECT,
            _ => return status::NOT_SUPPORTED,
        };
        put(params, 8, kind);
        status::OK
    }

    /// 0x503c0104 and 0x503c0105 on a ThirdPartyP2P object: the registration of a video
    /// memory object. Only the workload's form is established: a video memory object of
    /// the client, registered once, then unregistered.
    fn p2p_video_memory(
        &mut self,
        object: &ObjectRef,
        register: bool,
        params: &mut [u8],
    ) -> NvStatus {
        let handle = get(params, 0);
        let Some(entry) = self.classes.memory.find_mut(object.client, handle) else {
            return if register {
                status::NOT_SUPPORTED
            } else {
                status::OBJECT_NOT_FOUND
            };
        };
        if !matches!(entry.backing, Backing::Video { .. }) {
            return status::NOT_SUPPORTED;
        }
        if register {
            if entry.p2p != 0
                || quad(params, 24)
                    .checked_add(quad(params, 16))
                    .is_none_or(|end| end > entry.size)
            {
                return status::NOT_SUPPORTED;
            }
            entry.p2p = object.handle;
            status::OK
        } else if entry.p2p == object.handle {
            entry.p2p = 0;
            status::OK
        } else {
            status::OBJECT_NOT_FOUND
        }
    }

    /// The device above the parent of a channel-class object, when its GPU is one the
    /// channel rules were established for.
    fn channel_device(&mut self, object: &ObjectRef) -> Result<Entry, NvStatus> {
        // deviceGetByHandle of the constructors.
        let Some(device) = self.classes.ancestor_device(object.client, object.parent) else {
            return Err(status::INVALID_ARGUMENT);
        };
        if !self
            .gpus
            .facts_mut(device.gpu_id)
            .is_some_and(|facts| facts.is_gv100())
        {
            return Err(status::NOT_SUPPORTED);
        }
        Ok(device)
    }

    /// 0xa06c under a device (`channel::Table::group_alloc`).
    fn channel_group(&mut self, object: &ObjectRef, params: &[u8], scope: &Scope) -> NvStatus {
        let device = match self.channel_device(object) {
            Ok(device) => device,
            Err(status) => return status,
        };
        let classes = &mut *self.classes;
        let view = View {
            entries: &classes.entries,
            spaces: &classes.spaces,
            memory: &classes.memory,
            device: Some(device),
        };
        let result = classes.channels.group_alloc(
            &mut *self.engine,
            &view,
            &channel::GroupRequest {
                client: object.client,
                handle: object.handle,
                gpu: device.gpu_id,
                va_mode: device.va_mode,
                params,
                internal: scope.internal,
            },
        );
        if result != status::OK {
            return result;
        }
        let result = self.child(object, Kind::ChannelGroup);
        if result != status::OK {
            self.classes
                .channels
                .group_free(&mut *self.engine, object.client, object.handle);
        }
        result
    }

    /// 0x9067 under a group (`channel::Table::share_alloc`).
    fn context_share(&mut self, object: &ObjectRef, params: &mut [u8]) -> NvStatus {
        let device = match self.channel_device(object) {
            Ok(device) => device,
            Err(status) => return status,
        };
        let classes = &mut *self.classes;
        let view = View {
            entries: &classes.entries,
            spaces: &classes.spaces,
            memory: &classes.memory,
            device: Some(device),
        };
        let result = classes.channels.share_alloc(
            &mut *self.engine,
            &view,
            &mut channel::ShareRequest {
                client: object.client,
                handle: object.handle,
                parent: object.parent,
                params,
            },
        );
        if result != status::OK {
            return result;
        }
        let result = self.child(object, Kind::ContextShare);
        if result != status::OK {
            self.classes
                .channels
                .share_free(object.client, object.handle);
        }
        result
    }

    /// 0xc36f under a group or a device (`channel::Table::channel_alloc`).
    fn gpfifo_channel(&mut self, object: &ObjectRef, params: &mut [u8], scope: &Scope) -> NvStatus {
        let device = match self.channel_device(object) {
            Ok(device) => device,
            Err(status) => return status,
        };
        let parent_is_group = self
            .classes
            .find(object.client, object.parent)
            .is_some_and(|parent| parent.kind == Kind::ChannelGroup);
        let classes = &mut *self.classes;
        let view = View {
            entries: &classes.entries,
            spaces: &classes.spaces,
            memory: &classes.memory,
            device: Some(device),
        };
        let result = classes.channels.channel_alloc(
            &mut *self.engine,
            &view,
            scope.owner_of,
            &mut channel::ChannelRequest {
                client: object.client,
                handle: object.handle,
                parent: object.parent,
                parent_is_group,
                gpu: device.gpu_id,
                owner: scope.caller.owner,
                params,
                internal: scope.internal,
            },
        );
        if result != status::OK {
            return result;
        }
        let result = self.child(object, Kind::Channel);
        if result != status::OK {
            self.classes
                .channels
                .channel_free(&mut *self.engine, object.client, object.handle);
        }
        result
    }

    /// 0xc3c0 and 0xc3b5 under a channel (`channel::Table::object_alloc`).
    fn engine_object(&mut self, object: &ObjectRef, params: &[u8]) -> NvStatus {
        let device = match self.channel_device(object) {
            Ok(device) => device,
            Err(status) => return status,
        };
        // The class database of the GPU says which engines still own the class.
        let Some(stage) = self
            .gpus
            .facts_mut(device.gpu_id)
            .and_then(|facts| facts.class_stage())
        else {
            return status::NOT_SUPPORTED;
        };
        let class_on = |class: u32, descriptor: u32| {
            class_db::records(stage).any(|record| record == (class, descriptor))
        };
        let classes = &mut *self.classes;
        let view = View {
            entries: &classes.entries,
            spaces: &classes.spaces,
            memory: &classes.memory,
            device: Some(device),
        };
        let result = classes.channels.object_alloc(
            &mut *self.engine,
            &view,
            &channel::ObjectRequest {
                client: object.client,
                handle: object.handle,
                parent: object.parent,
                class: object.class,
                params,
                class_on: &class_on,
            },
        );
        if result != status::OK {
            return result;
        }
        let result = self.child(object, Kind::EngineObject);
        if result != status::OK {
            let classes = &mut *self.classes;
            let view = View {
                entries: &classes.entries,
                spaces: &classes.spaces,
                memory: &classes.memory,
                device: Some(device),
            };
            classes
                .channels
                .object_free(&mut *self.engine, &view, object.client, object.handle);
        }
        result
    }

    /// 0x79 (and 0x05 after the fixup) under any object (`event::Table::construct`).
    fn event(&mut self, object: &ObjectRef, class: u32, params: &mut [u8]) -> NvStatus {
        let classes = &mut *self.classes;
        let entries = &classes.entries;
        let client = object.client;
        // Objects that implement INotifier.
        let source = |handle: u32| {
            let entry = entries
                .iter()
                .flatten()
                .find(|entry| entry.client == client && entry.handle == handle)?;
            match entry.kind {
                Kind::Subdevice => Some(event::Source::Subdevice),
                Kind::Channel | Kind::EngineObject => Some(event::Source::Notifier),
                _ => None,
            }
        };
        let result = classes.events.construct(
            &mut event::Request {
                client,
                handle: object.handle,
                class,
                params,
            },
            &source,
        );
        if result != status::OK {
            return result;
        }
        let result = self.child(object, Kind::Event);
        if result != status::OK {
            self.classes.events.destruct(client, object.handle);
        }
        result
    }

    /// Controls of the channel classes and the two device and subdevice commands that
    /// read channel state.
    fn channel_control(
        &mut self,
        object: &ObjectRef,
        entry: &Entry,
        cmd: u32,
        params: &mut [u8],
    ) -> NvStatus {
        let device = self.classes.ancestor_device(object.client, object.handle);
        let classes = &mut *self.classes;
        let view = View {
            entries: &classes.entries,
            spaces: &classes.spaces,
            memory: &classes.memory,
            device,
        };
        let (client, handle) = (object.client, object.handle);
        let channels = &mut classes.channels;
        match (entry.kind, cmd) {
            (Kind::ChannelGroup, channel::CMD_SCHEDULE) => {
                channels.schedule(&mut *self.engine, &view, client, handle, params)
            }
            (Kind::ChannelGroup, channel::CMD_SET_TIMESLICE) => {
                channels.set_timeslice(&mut *self.engine, client, handle, params)
            }
            (Kind::ChannelGroup, channel::CMD_PREEMPT) => {
                channels.preempt(&mut *self.engine, client, handle, params)
            }
            (Kind::Channel, channel::CMD_CLASS_ENGINE_ID) => {
                channels.class_engine_id(client, handle, params)
            }
            (Kind::Channel, channel::CMD_WORK_SUBMIT_TOKEN) => {
                channels.work_submit_token(&mut *self.engine, &mut *self.os, client, handle, params)
            }
            (Kind::Device, channel::CMD_CHANNEL_LIST) => {
                channels.channel_list(client, params, self.nested)
            }
            (Kind::Subdevice, channel::CMD_CTX_BUFFER_SIZE) => {
                channels.context_buffer_size(&mut *self.engine, client, params)
            }
            _ => status::NOT_SUPPORTED,
        }
    }

    fn child(&mut self, object: &ObjectRef, kind: Kind) -> NvStatus {
        let gpu_id = self
            .classes
            .find(object.client, object.parent)
            .map_or(0, |parent| parent.gpu_id);
        self.classes.insert(Entry {
            client: object.client,
            handle: object.handle,
            parent: object.parent,
            kind,
            gpu_id,
            instance: 0,
            cache_instance: None,
            watchdog: Requests::default(),
            va_mode: 0,
            va_plain: false,
        })
    }
}

impl<const N: usize> Objects for Bound<'_, N> {
    fn construct(
        &mut self,
        object: &ObjectRef,
        _: &'static ResourceDescriptor,
        params: &mut [u8],
        scope: &Scope,
    ) -> NvStatus {
        match object.class {
            CLASS_DEVICE => self.device(object, params, scope),
            CLASS_SUBDEVICE => self.subdevice(object, params),
            CLASS_BINARY_API => self.child(object, Kind::BinaryApi),
            CLASS_CONFIDENTIAL_COMPUTE => self.child(object, Kind::ConfidentialCompute),
            vaspace::CLASS_VASPACE => self.va_space(object, params),
            vaspace::CLASS_THIRD_PARTY_P2P => self.third_party_p2p(object, params),
            memory::CLASS_VIDEO => self.video_memory(object, params),
            memory::CLASS_SYSTEM => self.system_memory(object, params),
            memory::CLASS_VIRTUAL => self.virtual_memory(object, params),
            memory::CLASS_OS_DESCRIPTOR => self.os_descriptor_memory(object, params, scope),
            channel::CLASS_GROUP => self.channel_group(object, params, scope),
            channel::CLASS_SHARE => self.context_share(object, params),
            channel::CLASS_CHANNEL => self.gpfifo_channel(object, params, scope),
            channel::CLASS_COMPUTE | channel::CLASS_COPY => self.engine_object(object, params),
            event::CLASS_OS_EVENT
            | event::CLASS_KERNEL_CALLBACK
            | event::CLASS_KERNEL_CALLBACK_EX => self.event(object, object.class, params),
            // No other class has a constructor yet.
            _ => status::NOT_SUPPORTED,
        }
    }

    fn destruct(&mut self, object: &ObjectRef) {
        #[cfg(test)]
        self.classes.destroyed.push(object.handle);
        match self
            .classes
            .find(object.client, object.handle)
            .map(|entry| entry.kind)
        {
            Some(Kind::Event) => self.classes.events.destruct(object.client, object.handle),
            Some(Kind::EngineObject) => {
                let classes = &mut *self.classes;
                let view = View {
                    entries: &classes.entries,
                    spaces: &classes.spaces,
                    memory: &classes.memory,
                    device: None,
                };
                classes.channels.object_free(
                    &mut *self.engine,
                    &view,
                    object.client,
                    object.handle,
                );
            }
            Some(Kind::Channel) => {
                let channel = self.classes.channels.channel(object.client, object.handle);
                self.classes
                    .channels
                    .channel_free(&mut *self.engine, object.client, object.handle);
                // The channel held a reference on the descriptor of its USERD memory: an
                // object that was freed meanwhile gives its frames back with the last
                // such channel.
                if let Some(channel) = channel.filter(|channel| channel.userd_memory == 0) {
                    if !self
                        .classes
                        .channels
                        .userd_orphan(channel.gpu, channel.userd_base)
                    {
                        self.classes
                            .memory
                            .drop_video_orphan(channel.gpu, channel.userd_base);
                    }
                }
            }
            Some(Kind::ContextShare) => self
                .classes
                .channels
                .share_free(object.client, object.handle),
            Some(Kind::ChannelGroup) => {
                self.classes
                    .channels
                    .group_free(&mut *self.engine, object.client, object.handle)
            }
            // An internal child of a channel-class constructor (no entry of its own).
            None => {
                self.classes
                    .channels
                    .internal_free(&mut *self.engine, object.client, object.handle)
            }
            _ => {}
        }
        // A video memory object that still holds the USERD of a live channel: the frames
        // stay allocated until the channel goes (memdescFree defers the release while the
        // descriptor has other references).
        let deferred = self
            .classes
            .memory
            .find(object.client, object.handle)
            .filter(|memory| matches!(memory.backing, Backing::Video { .. }))
            .filter(|_| {
                self.classes
                    .channels
                    .userd_released(object.client, object.handle)
            });
        if let Some(memory) = self.classes.memory.remove(object.client, object.handle) {
            // The object's CPU mappings end with it, in the order they were made.
            let os = &mut *self.os;
            self.classes
                .memory
                .drop_mappings(object.client, object.handle, |mapping| {
                    match memory.backing {
                        Backing::System { pages, .. } => os.user_unmap(pages, mapping.address),
                        Backing::Video { .. } => os.unmap_video(memory.gpu, mapping.address),
                        _ => {}
                    }
                });
            memory::release(&memory, self.os);
        }
        if let Some(memory) = deferred {
            // Kept as a range without a handle; a full table loses the range's
            // protection, which cannot happen right after a removal.
            let _ = self.classes.memory.insert(memory::Object {
                handle: 0,
                p2p: 0,
                ..memory
            });
        }
        let Some(entry) = self.classes.remove(object.client, object.handle) else {
            return;
        };
        if entry.kind == Kind::VaSpace {
            self.classes
                .memory
                .drop_orphans(object.client, object.handle);
        }
        // subdeviceDestruct: the client's compute-mode reservation goes with any of its
        // subdevices on that GPU.
        if entry.kind == Kind::Subdevice {
            if let Some(gpu) = self.gpus.facts_mut(entry.gpu_id) {
                if gpu.props.compute_reservation == object.client {
                    gpu.props.compute_reservation = 0;
                }
                // subdeviceDestruct: its watchdog requests are released.
                let mut requests = entry.watchdog;
                kernel_rc::change_state(
                    &mut gpu.props.watchdog,
                    &mut requests,
                    kernel_rc::OP_CLIENT_DESTRUCTION,
                );
            }
        }
    }

    fn client_control(&mut self, client: u32, cmd: u32, params: &mut [u8]) -> NvStatus {
        match cmd {
            memory::CMD_ADDR_SPACE_TYPE => self.address_space_type(client, params),
            _ => status::NOT_SUPPORTED,
        }
    }

    fn dependant(&mut self, object: &ObjectRef) -> Option<u32> {
        // A reservation in an address space goes before the space (refAddDependant).
        if object.class == vaspace::CLASS_VASPACE {
            if let Some(handle) = self.classes.memory.in_space(object.client, object.handle) {
                return Some(handle);
            }
            // So do the context shares and the groups bound to the space.
            if let Some(handle) = self.classes.channels.in_space(object.client, object.handle) {
                return Some(handle);
            }
        }
        // A channel depends on its error notifier and on its context share; a physical
        // channel on its channel; the context shares of a group on the group's class
        // 0x93 object.
        let channels = &self.classes.channels;
        if let Some(handle) = channels
            .notified_by(object.client, object.handle)
            .or_else(|| channels.sharing(object.client, object.handle))
            .or_else(|| channels.physical_of(object.client, object.handle))
            .or_else(|| channels.share_of_context(object.client, object.handle))
        {
            return Some(handle);
        }
        self.classes
            .p2p
            .iter()
            .flatten()
            .find(|entry| {
                entry.client == object.client
                    && entry.handle != object.handle
                    && entry.state.depends_on(object.handle)
            })
            .map(|entry| entry.handle)
    }

    fn control(
        &mut self,
        object: &ObjectRef,
        method: &ControlMethod,
        params: &mut [u8],
    ) -> NvStatus {
        let Some(entry) = self.classes.find(object.client, object.handle) else {
            return status::NOT_SUPPORTED;
        };
        let system = self.gpus.props;
        if method.id == CMD_CC_CAPABILITIES {
            return cc_capabilities(&system, params);
        }
        if matches!(
            entry.kind,
            Kind::ChannelGroup | Kind::ContextShare | Kind::Channel | Kind::EngineObject
        ) || matches!(
            method.id,
            channel::CMD_CHANNEL_LIST | channel::CMD_CTX_BUFFER_SIZE
        ) {
            return self.channel_control(object, &entry, method.id, params);
        }
        if matches!(
            method.id,
            memory::CMD_P2P_REGISTER_VIDMEM | memory::CMD_P2P_UNREGISTER_VIDMEM
        ) {
            return self.p2p_video_memory(
                object,
                method.id == memory::CMD_P2P_REGISTER_VIDMEM,
                params,
            );
        }
        let Some(gpu) = self.gpus.facts_mut(entry.gpu_id) else {
            // The GPU left the driver while the object was alive.
            return status::INVALID_STATE;
        };
        if !gpu.is_gv100() {
            // The bodies below were established for a GV100 only.
            return status::NOT_SUPPORTED;
        }
        match method.id {
            // One GPU per device: this driver builds no multi-GPU devices.
            CMD_NUM_SUBDEVICES => {
                put(params, 0, 1);
                status::OK
            }
            CMD_VIRTUALIZATION_MODE => virtualization_mode(&system, &gpu.props, params),
            CMD_SIMULATION_INFO => simulation_info(&gpu.props, params),
            CMD_QUERY_COMPUTE_MODE_RULES => {
                put(params, 0, gpu.props.compute_mode_rules);
                status::OK
            }
            CMD_ACQUIRE_COMPUTE_MODE_RESERVATION => {
                acquire_reservation(&mut gpu.props, object.client)
            }
            CMD_RELEASE_COMPUTE_MODE_RESERVATION => {
                release_reservation(&mut gpu.props, object.client)
            }
            CMD_ARCH_INFO => arch_info(gpu, params),
            CMD_PCI_INFO => pci_info(gpu, params),
            // The handler clears the block and the GV100 bus object adds nothing.
            CMD_C2C_INFO | CMD_GSP_FEATURES => {
                clear(params);
                status::OK
            }
            CMD_BYTE_TABLE => byte_table(&gpu.props, params),
            CMD_PREDICATE => {
                params[0] = gpu.props.byte_541f;
                status::OK
            }
            // No entries: the flag byte, the entry count and the trailing byte are cleared.
            CMD_BINARY_API_108 => {
                params[0] = 0;
                put(params, 0x84, 0);
                params[0x3d8] = 0;
                status::OK
            }
            CMD_CLASS_LIST => match gpu.class_stage() {
                Some(stage) => class_list(stage, params),
                // The sweep ran but the display fuse was never read from the GPU.
                None => status::NOT_SUPPORTED,
            },
            CMD_HOST_CAPS => host_caps(&system, &gpu.props, params),
            CMD_ENGINES => {
                let stage = gpu.engine_stage();
                // The handler takes the GPU's device lock itself (`_nv054100rm`), which
                // fails for a GPU that gpumgrGetGpu no longer returns.
                if self.gpus.instance_of(entry.gpu_id).is_none() {
                    return status::INVALID_DEVICE;
                }
                match stage {
                    Some(stage) => kernel_ce::engines(stage, params),
                    // The copy-engine registers were never read from the GPU.
                    None => status::NOT_SUPPORTED,
                }
            }
            vaspace::CMD_VA_CAPS => self.va_caps(&entry, params),
            vaspace::CMD_P2P_REGISTER_VA_SPACE | vaspace::CMD_P2P_UNREGISTER_VA_SPACE => {
                let exists = self.classes.find(object.client, get(params, 0)).is_some();
                let Some(p2p) = self.classes.p2p_mut(object.client, object.handle) else {
                    return status::INVALID_STATE;
                };
                if method.id == vaspace::CMD_P2P_REGISTER_VA_SPACE {
                    p2p.register(params, exists)
                } else {
                    p2p.unregister(params)
                }
            }
            CMD_PCIE_GPU_ATOMICS => bif::supported_gpu_atomics(&gpu.props.atomics, params),
            CMD_RC_RELEASE_WATCHDOG_REQUESTS | CMD_RC_SOFT_DISABLE_WATCHDOG => {
                let operation = if method.id == CMD_RC_SOFT_DISABLE_WATCHDOG {
                    kernel_rc::OP_SOFT_DISABLE
                } else {
                    kernel_rc::OP_RELEASE
                };
                let mut requests = entry.watchdog;
                let result =
                    kernel_rc::change_state(&mut gpu.props.watchdog, &mut requests, operation);
                if let Some(holder) = self.classes.find_mut(object.client, object.handle) {
                    holder.watchdog = requests;
                }
                result
            }
            _ => status::NOT_SUPPORTED,
        }
    }
}
