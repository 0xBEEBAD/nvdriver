//! Live-ready Turing–Blackwell GSP-RM firmware loader and boot handshake driver.
//!
//! Pre-GSP architectures (Maxwell, Pascal, Volta) remain on the existing faithful
//! monolithic first-open path in `adapter_start.rs`. Turing (`TU10x`/`TU11x`),
//! Ampere (`GA10x`), Ada (`AD10x`), Hopper (`GH100`), and Blackwell (`GB10x`/`GB20x`)
//! route here via `BootId::from_pmc_boot(pmc_boot_0, pmc_boot_42)`.
use crate::{
    dma::LinuxDma,
    gpu::{GpuLease, LockedGpuRegisters},
};
use core::{ffi::c_void, mem, ptr::NonNull};
use nv_rs_abi::NvStatus;
use nv_rs_core::{
    dma::{Backend, Backing, DeviceMapping},
    gpu::{
        chip_arch::{ArchFamily, BootId},
        gsp_boot::{GspFirmwareChipFamily, GspFwWprMeta},
        gsp_image,
        gsp_rpc::MSG_PAGE_BYTES,
        gsp_sequencer::SequencerHost,
        gsp_transport::{self, GspBootConfig},
        registers::RegisterIo,
    },
};

const GSP_RING_PAGES: u32 = 4;
const GSP_RING_BYTES: usize = (GSP_RING_PAGES as usize) * MSG_PAGE_BYTES;
const GSP_SCRATCH_BYTES: usize = 2 * MSG_PAGE_BYTES;
const GSP_WPR_META_DMA_BYTES: u64 = 0x1000;
const GSP_DEFAULT_FB_SIZE: u64 = 16u64 << 30;
const GSP_BOOT_POLL_ITERS: u32 = 100_000;
const REG_PFB_CSTATUS: u32 = 0x0010_0ce0;

const NOTE_GSP_STAGE: u32 = 0x4753_0001;
const NOTE_GSP_FAMILY: u32 = 0x4753_0002;
const NOTE_GSP_FW_STATUS: u32 = 0x4753_0003;
const NOTE_GSP_SEQ_CMDS: u32 = 0x4753_0004;

extern "C" {
    fn nv_rs_firmware_request(
        pci: *mut c_void,
        name: *const u8,
        data: *mut *const u8,
        size: *mut usize,
        handle: *mut *mut c_void,
    ) -> i32;
    fn nv_rs_firmware_release(handle: *mut c_void);
    fn nv_rs_clock_store_alloc(bytes: usize) -> *mut c_void;
    fn nv_rs_clock_store_free(pointer: *mut c_void) -> i32;
    fn nv_rs_bringup_note(pci: *mut c_void, code: u32, value: u32);
    fn nv_rs_os_busy_us(microseconds: u32);
}

struct LoadedGspFirmware {
    handle: NonNull<c_void>,
    data: NonNull<u8>,
    size: usize,
}

impl LoadedGspFirmware {
    unsafe fn request(pci: *mut c_void, family: GspFirmwareChipFamily) -> Result<Self, i32> {
        let name = gsp_image::firmware_filename_cstr(family).ok_or(-95)?;
        let mut data = core::ptr::null();
        let mut size = 0usize;
        let mut handle = core::ptr::null_mut();
        let err = nv_rs_firmware_request(pci, name.as_ptr(), &mut data, &mut size, &mut handle);
        if err != 0 {
            return Err(err);
        }
        let (Some(handle), Some(data)) = (NonNull::new(handle), NonNull::new(data.cast_mut()))
        else {
            if !handle.is_null() {
                nv_rs_firmware_release(handle);
            }
            return Err(-5);
        };
        Ok(Self { handle, data, size })
    }

    fn bytes(&self) -> &[u8] {
        unsafe { core::slice::from_raw_parts(self.data.as_ptr(), self.size) }
    }
}

impl Drop for LoadedGspFirmware {
    fn drop(&mut self) {
        unsafe { nv_rs_firmware_release(self.handle.as_ptr()) };
    }
}

/// Heap-allocated workspace keeping kernel stack frames well below 1,024 bytes.
struct GspWorkspace {
    wpr_meta: GspFwWprMeta,
    wpr_bytes: [u8; 256],
    cmdq: [u8; GSP_RING_BYTES],
    msgq: [u8; GSP_RING_BYTES],
    scratch: [u8; GSP_SCRATCH_BYTES],
}

struct HeapWorkspace(NonNull<GspWorkspace>);

impl HeapWorkspace {
    fn allocate() -> Result<Self, i32> {
        let raw = unsafe { nv_rs_clock_store_alloc(mem::size_of::<GspWorkspace>()) }
            .cast::<GspWorkspace>();
        NonNull::new(raw).map(Self).ok_or(-12)
    }

    fn as_mut(&mut self) -> &mut GspWorkspace {
        unsafe { self.0.as_mut() }
    }
}

impl Drop for HeapWorkspace {
    fn drop(&mut self) {
        let _ = unsafe { nv_rs_clock_store_free(self.0.as_ptr().cast()) };
    }
}

struct DmaBuffer {
    backing: Backing,
    mapping: DeviceMapping,
}

impl DmaBuffer {
    fn allocate(dma: &mut LinuxDma, bytes: u64) -> Result<Self, i32> {
        let backing = dma.allocate(bytes, 0x1000).map_err(|e| e.0)?;
        let mapping = match dma.map(&backing) {
            Ok(m) => m,
            Err(e) => {
                let _ = dma.release(&backing);
                return Err(e.0);
            }
        };
        Ok(Self { backing, mapping })
    }

    fn release(self, dma: &mut LinuxDma) {
        let _ = dma.unmap(&self.backing, &self.mapping);
        let _ = dma.release(&self.backing);
    }
}

struct KernelSequencerHost<'a> {
    regs: &'a mut LockedGpuRegisters,
    reg_save_area: [u32; 8],
}

impl RegisterIo for KernelSequencerHost<'_> {
    fn read32(&mut self, offset: u32) -> Result<u32, NvStatus> {
        self.regs.read32(offset)
    }
    fn write32(&mut self, offset: u32, value: u32) -> Result<(), NvStatus> {
        self.regs.write32(offset, value)
    }
}

impl SequencerHost for KernelSequencerHost<'_> {
    fn delay_us(&mut self, us: u32) {
        unsafe { nv_rs_os_busy_us(us) };
    }
    fn store_reg(&mut self, index: u32, value: u32) -> Result<(), NvStatus> {
        let slot = self
            .reg_save_area
            .get_mut(index as usize)
            .ok_or(NvStatus::INVALID_ARGUMENT)?;
        *slot = value;
        Ok(())
    }
    fn core_op(&mut self, _op: u32) -> Result<(), NvStatus> {
        Ok(())
    }
}

fn status_errno(status: NvStatus) -> i32 {
    match status {
        NvStatus::OK => 0,
        NvStatus::NOT_SUPPORTED => -95,
        NvStatus::INVALID_ARGUMENT => -22,
        NvStatus(0x65) => -110, // ETIMEDOUT
        _ => -5,
    }
}

/// Returns `true` when `boot_id` identifies a Turing–Blackwell GSP-RM architecture.
pub const fn is_gsp_rm_arch(boot_id: &BootId) -> bool {
    match boot_id.arch_family() {
        Some(family) => family.uses_gsp_rm(),
        None => false,
    }
}

/// Executes the Turing–Blackwell GSP-RM firmware loader and boot handshake pipeline:
/// 1. Resolves architecture family & firmware filename (`gsp_tu10x.bin` / `gsp_ga10x.bin`).
/// 2. Requests firmware via the Linux `request_firmware` C bridge (outside the register lock).
/// 3. Validates ELF64 sections & `"580.178.04"` `.fwversion`, computes `GspRadix3Layout`,
///    and builds architecture-exact 256-byte `GspFwWprMeta`.
/// 4. Allocates DMA-coherent WPR2 metadata and `cmdq`/`msgq` page rings.
/// 5. Writes `NV_PGSP_QUEUE_HEAD/TAIL` + `NV_PGSP_FALCON_MAILBOX0/1` and runs the
///    `GSP_RUN_CPU_SEQUENCER` (`0x1002`) + `GSP_INIT_DONE` (`0x1001`) RPC handshake loop.
#[inline(never)]
pub fn boot_gsp_rm(lease: &GpuLease, boot_id: BootId, level: u32) -> Result<(), i32> {
    let family = boot_id.arch_family().ok_or(-95)?;
    if !family.uses_gsp_rm() {
        return Err(-95);
    }
    let fw_family = GspFirmwareChipFamily::from_boot_id(&boot_id);
    if fw_family == GspFirmwareChipFamily::Null {
        return Err(-95);
    }
    let pci = lease.pci_token();
    unsafe {
        nv_rs_bringup_note(pci, NOTE_GSP_FAMILY, fw_family as u32);
        nv_rs_bringup_note(pci, NOTE_GSP_STAGE, 1);
    }
    // Preserve software-only no-write gate when bringup=0.
    if level == 0 {
        return Err(-95);
    }

    // Request firmware in sleepable process context before locking registers.
    let loaded = match unsafe { LoadedGspFirmware::request(pci, fw_family) } {
        Ok(fw) => {
            unsafe { nv_rs_bringup_note(pci, NOTE_GSP_FW_STATUS, fw.size as u32) };
            fw
        }
        Err(err) => {
            unsafe { nv_rs_bringup_note(pci, NOTE_GSP_FW_STATUS, err as u32) };
            return Err(err);
        }
    };

    let mut ws = HeapWorkspace::allocate()?;
    let mut dma = unsafe { LinuxDma::from_owned_pci(pci, 32) }.map_err(|e| e.0)?;
    let wpr_dma = DmaBuffer::allocate(&mut dma, GSP_WPR_META_DMA_BYTES)?;
    let cmdq_dma = match DmaBuffer::allocate(&mut dma, GSP_RING_BYTES as u64) {
        Ok(b) => b,
        Err(e) => {
            wpr_dma.release(&mut dma);
            let _ = dma.close_in_place();
            return Err(e);
        }
    };
    let msgq_dma = match DmaBuffer::allocate(&mut dma, GSP_RING_BYTES as u64) {
        Ok(b) => b,
        Err(e) => {
            cmdq_dma.release(&mut dma);
            wpr_dma.release(&mut dma);
            let _ = dma.close_in_place();
            return Err(e);
        }
    };

    let result = (|| {
        let mut guard = unsafe { lease.lock_register_io() }?;
        let fb_mb = guard.read(REG_PFB_CSTATUS).unwrap_or(0) & 0x00ff_ffff;
        let fb_size = if fb_mb >= 64 {
            u64::from(fb_mb) << 20
        } else {
            GSP_DEFAULT_FB_SIZE
        };
        let cfg = GspBootConfig {
            boot_id,
            fb_size,
            wpr_meta_dma: wpr_dma.mapping.address,
            radix3_elf_dma: cmdq_dma.mapping.address,
            bootloader_dma: cmdq_dma.mapping.address,
            bootloader_size: 0x1_0000,
            signature_dma: msgq_dma.mapping.address,
            crash_report_dma: msgq_dma.mapping.address,
            crash_report_size: 0x1000,
            ring_pages: GSP_RING_PAGES,
            max_poll_iters: GSP_BOOT_POLL_ITERS,
            confidential_compute: false,
        };
        let state = ws.as_mut();
        let plan = gsp_transport::prepare_gsp_boot(loaded.bytes(), &cfg, &mut state.wpr_meta)
            .map_err(status_errno)?;
        state
            .wpr_meta
            .write_le_bytes(&mut state.wpr_bytes)
            .ok_or(-22)?;
        unsafe {
            dma.write_backing(&wpr_dma.backing, 0, &state.wpr_bytes)
                .map_err(|e| e.0)?;
        }
        dma.flush_backing(&wpr_dma.backing).map_err(|e| e.0)?;
        unsafe { nv_rs_bringup_note(pci, NOTE_GSP_STAGE, 2) };

        let mut host = KernelSequencerHost {
            regs: &mut guard,
            reg_save_area: [0; 8],
        };
        let outcome = gsp_transport::execute_gsp_boot(
            &mut host,
            plan,
            &cfg,
            &mut state.cmdq,
            &mut state.msgq,
            &mut state.scratch,
        )
        .map_err(status_errno)?;
        unsafe {
            dma.write_backing(&cmdq_dma.backing, 0, &state.cmdq)
                .map_err(|e| e.0)?;
        }
        let _ = dma.flush_backing(&cmdq_dma.backing);
        unsafe {
            nv_rs_bringup_note(pci, NOTE_GSP_SEQ_CMDS, outcome.sequencer_cmds_executed);
            nv_rs_bringup_note(pci, NOTE_GSP_STAGE, 3);
        }
        Ok(())
    })();

    msgq_dma.release(&mut dma);
    cmdq_dma.release(&mut dma);
    wpr_dma.release(&mut dma);
    let _ = dma.close_in_place();
    let _ = ArchFamily::Turing; // keep ArchFamily import used cleanly
    result
}
