//! Kernel C-ABI FFI bridge for RM-side `nvUvmInterface*` entry points (580.178.04).
//!
//! Backs the `nv_rs_uvm_iface_*` symbols with the zero-allocation, no-std
//! `nv_rs_core::uvm::interface_dispatch::UvmInterfaceRegistry` (76/76 handlers,
//! 18/18 C-ABI structs verified against `/usr/src/nvidia-srv-580.178.04/common/inc/nv_uvm_types.h`).
//!
//! Symbol names are prefixed `nv_rs_uvm_iface_*` so `nvidia_rs.ko` can load
//! side-by-side with stock `nvidia.ko` during Dual-GPU Parity runs without
//! colliding on Linux's global `EXPORT_SYMBOL(nvUvmInterface*)` namespace.
//! A standalone build without stock `nvidia.ko` can alias `nvUvmInterface*`
//! directly to these entry points.

use core::{ptr, slice};
use nv_rs_abi::NvStatus;
use nv_rs_core::gpu::multi_gpu::{PeerLink, INVALID_PEER_ID};
use nv_rs_core::uvm::interface_abi::{
    UvmGpuAccessCntrConfig, UvmGpuAccessCntrInfo, UvmGpuAddressSpaceInfo, UvmGpuAllocInfo,
    UvmGpuCaps, UvmGpuChannelAllocParams, UvmGpuClientInfo, UvmGpuCopyEnginesCaps, UvmGpuEccInfo,
    UvmGpuFbInfo, UvmGpuInfo, UvmGpuNvlinkInfo, UvmGpuP2PCapsParams,
    UvmGpuPagingChannelAllocParams, UvmGpuTsgAllocParams, UvmLinkType, UvmPlatformInfo,
};
use nv_rs_core::uvm::interface_dispatch::{
    UvmGpuDescriptor, UvmGpuPlatformInfo, UvmInterfaceRegistry, NV_ERR_NOT_SUPPORTED,
};

extern "C" {
    fn nv_rs_rm_api_lock();
    fn nv_rs_rm_api_unlock();
    fn nv_rs_uvm_fault_poll_stop();
    #[cfg(not(nv_rs_edu_guest))]
    fn nv_rs_rmapi_os_page_phys(token: u64, page_index: u64, phys: *mut u64) -> u32;
}

static mut UVM_IFACE: UvmInterfaceRegistry = UvmInterfaceRegistry::new(false, false);
static mut UVM_RUNLIST_SCRATCH: [(u16, u16, u64, u64); 32] = [(0, 0, 0, 0); 32];

struct LockGuard;

impl LockGuard {
    #[inline(always)]
    unsafe fn acquire() -> Self {
        nv_rs_rm_api_lock();
        Self
    }
}

impl Drop for LockGuard {
    #[inline(always)]
    fn drop(&mut self) {
        unsafe { nv_rs_rm_api_unlock() };
    }
}

#[inline(always)]
unsafe fn iface_mut() -> &'static mut UvmInterfaceRegistry {
    &mut *ptr::addr_of_mut!(UVM_IFACE)
}

/// Registers a live Tesla V100-SXM2-32GB GPU UUID in the RM↔UVM interface table.
///
/// # Safety
/// Must be called while `nv_rs_rm_api_lock` is already held (e.g., from `activate_runtime`
/// on `nvidia_rs_rt` while the opener thread holds `nv_rs_rm_api_lock`). Re-acquiring the
/// lock here would self-deadlock.
#[inline(never)]
pub(crate) unsafe fn register_live_gv100(
    gpu_id: u32,
    uuid: [u8; 16],
    pci_dev_cookie: usize,
    bar0_vaddr: usize,
    fault_ring_cpu: usize,
    fault_ring_size: u32,
) {
    let mut desc = UvmGpuDescriptor::tesla_v100_32gb(uuid);
    desc.gpu_id = gpu_id;
    desc.pci_dev_cookie = pci_dev_cookie;
    desc.bar0_vaddr = bar0_vaddr;
    desc.fault_ring_cpu = fault_ring_cpu;
    desc.fault_ring_size = fault_ring_size;
    let iface = iface_mut();
    iface.set_pma_base(0x4_0000_0000);
    let _ = iface.add_probed_gpu(desc);
}

#[no_mangle]
#[inline(never)]
pub unsafe extern "C" fn nv_rs_uvm_iface_register_uvm_callbacks(ops_cookie: usize) -> u32 {
    let _guard = LockGuard::acquire();
    iface_mut().register_uvm_callbacks(ops_cookie).0
}

#[no_mangle]
#[inline(never)]
pub unsafe extern "C" fn nv_rs_uvm_iface_deregister_uvm_ops() {
    let _guard = LockGuard::acquire();
    iface_mut().deregister_uvm_ops();
}

#[no_mangle]
#[inline(never)]
pub unsafe extern "C" fn nv_rs_uvm_iface_register_gpu(
    uuid: *const [u8; 16],
    out_info: *mut UvmGpuPlatformInfo,
) -> u32 {
    if uuid.is_null() || out_info.is_null() {
        return NvStatus::INVALID_ARGUMENT.0;
    }
    let _guard = LockGuard::acquire();
    match iface_mut().register_gpu(&*uuid) {
        Ok(info) => {
            *out_info = info;
            NvStatus::OK.0
        }
        Err(st) => st.0,
    }
}

#[no_mangle]
#[inline(never)]
pub unsafe extern "C" fn nv_rs_uvm_iface_unregister_gpu(uuid: *const [u8; 16]) {
    if uuid.is_null() {
        return;
    }
    let _guard = LockGuard::acquire();
    iface_mut().unregister_gpu(&*uuid);
}

#[no_mangle]
#[inline(never)]
pub unsafe extern "C" fn nv_rs_uvm_iface_session_create(
    session_out: *mut u64,
    platform_out: *mut UvmPlatformInfo,
) -> u32 {
    if session_out.is_null() || platform_out.is_null() {
        return NvStatus::INVALID_ARGUMENT.0;
    }
    let _guard = LockGuard::acquire();
    match iface_mut().session_create() {
        Ok((handle, plat)) => {
            *session_out = handle;
            *platform_out = plat;
            NvStatus::OK.0
        }
        Err(st) => st.0,
    }
}

#[no_mangle]
#[inline(never)]
pub unsafe extern "C" fn nv_rs_uvm_iface_session_destroy(session: u64) -> u32 {
    let _guard = LockGuard::acquire();
    iface_mut().session_destroy(session).0
}

#[no_mangle]
#[inline(never)]
pub unsafe extern "C" fn nv_rs_uvm_iface_device_create(
    session: u64,
    uuid: *const [u8; 16],
    device_out: *mut u64,
) -> u32 {
    if uuid.is_null() || device_out.is_null() {
        return NvStatus::INVALID_ARGUMENT.0;
    }
    let _guard = LockGuard::acquire();
    match iface_mut().device_create(session, &*uuid) {
        Ok(handle) => {
            *device_out = handle;
            NvStatus::OK.0
        }
        Err(st) => st.0,
    }
}

#[no_mangle]
#[inline(never)]
pub unsafe extern "C" fn nv_rs_uvm_iface_device_destroy(device: u64) {
    let _guard = LockGuard::acquire();
    iface_mut().device_destroy(device);
}

#[no_mangle]
#[inline(never)]
pub unsafe extern "C" fn nv_rs_uvm_iface_get_gpu_info(
    uuid: *const [u8; 16],
    client_info: *const UvmGpuClientInfo,
    out_info: *mut UvmGpuInfo,
) -> u32 {
    if uuid.is_null() || client_info.is_null() || out_info.is_null() {
        return NvStatus::INVALID_ARGUMENT.0;
    }
    let _guard = LockGuard::acquire();
    match iface_mut().get_gpu_info(&*uuid, *client_info) {
        Ok(info) => {
            *out_info = info;
            NvStatus::OK.0
        }
        Err(st) => st.0,
    }
}

#[no_mangle]
#[inline(never)]
pub unsafe extern "C" fn nv_rs_uvm_iface_get_fb_info(
    device: u64,
    out_info: *mut UvmGpuFbInfo,
) -> u32 {
    if out_info.is_null() {
        return NvStatus::INVALID_ARGUMENT.0;
    }
    let _guard = LockGuard::acquire();
    match iface_mut().get_fb_info(device) {
        Ok(info) => {
            *out_info = info;
            NvStatus::OK.0
        }
        Err(st) => st.0,
    }
}

#[no_mangle]
#[inline(never)]
pub unsafe extern "C" fn nv_rs_uvm_iface_get_ecc_info(
    device: u64,
    out_info: *mut UvmGpuEccInfo,
) -> u32 {
    if out_info.is_null() {
        return NvStatus::INVALID_ARGUMENT.0;
    }
    let _guard = LockGuard::acquire();
    match iface_mut().get_ecc_info(device) {
        Ok(info) => {
            *out_info = info;
            NvStatus::OK.0
        }
        Err(st) => st.0,
    }
}

#[no_mangle]
#[inline(never)]
pub unsafe extern "C" fn nv_rs_uvm_iface_get_nvlink_info(
    device: u64,
    out_info: *mut UvmGpuNvlinkInfo,
) -> u32 {
    if out_info.is_null() {
        return NvStatus::INVALID_ARGUMENT.0;
    }
    let _guard = LockGuard::acquire();
    match iface_mut().get_nvlink_info(device) {
        Ok(info) => {
            *out_info = info;
            NvStatus::OK.0
        }
        Err(st) => st.0,
    }
}

#[no_mangle]
#[inline(never)]
pub unsafe extern "C" fn nv_rs_uvm_iface_query_caps(
    device: u64,
    out_caps: *mut UvmGpuCaps,
) -> u32 {
    if out_caps.is_null() {
        return NvStatus::INVALID_ARGUMENT.0;
    }
    let _guard = LockGuard::acquire();
    match iface_mut().query_caps(device) {
        Ok(caps) => {
            *out_caps = caps;
            NvStatus::OK.0
        }
        Err(st) => st.0,
    }
}

#[no_mangle]
#[inline(never)]
pub unsafe extern "C" fn nv_rs_uvm_iface_query_copy_engines_caps(
    device: u64,
    out_caps: *mut UvmGpuCopyEnginesCaps,
) -> u32 {
    if out_caps.is_null() {
        return NvStatus::INVALID_ARGUMENT.0;
    }
    let _guard = LockGuard::acquire();
    iface_mut()
        .query_copy_engines_caps_into(device, &mut *out_caps)
        .0
}

#[no_mangle]
#[inline(never)]
pub unsafe extern "C" fn nv_rs_uvm_iface_memory_alloc_fb(
    va_space: u64,
    length: u64,
    gpu_va_out: *mut u64,
    alloc_info: *mut UvmGpuAllocInfo,
) -> u32 {
    if gpu_va_out.is_null() || alloc_info.is_null() {
        return NvStatus::INVALID_ARGUMENT.0;
    }
    let _guard = LockGuard::acquire();
    match iface_mut().memory_alloc_fb(va_space, length, &mut *alloc_info) {
        Ok(va) => {
            *gpu_va_out = va;
            NvStatus::OK.0
        }
        Err(st) => st.0,
    }
}

#[no_mangle]
#[inline(never)]
pub unsafe extern "C" fn nv_rs_uvm_iface_memory_alloc_sys(
    va_space: u64,
    length: u64,
    page_phys_list: *const u64,
    page_count: u64,
    gpu_va_out: *mut u64,
    alloc_info: *mut UvmGpuAllocInfo,
) -> u32 {
    if gpu_va_out.is_null() || alloc_info.is_null() {
        return NvStatus::INVALID_ARGUMENT.0;
    }
    let _guard = LockGuard::acquire();
    let iface = iface_mut();
    match iface.memory_alloc_sys(va_space, length, &mut *alloc_info) {
        Ok(va) => {
            if !page_phys_list.is_null() && page_count > 0 {
                if let Some((gpu_id, _bar0, pde3, pde0)) = iface.vas_hw_info(va_space) {
                    if gpu_id != 0 && pde3 != 0 && pde0 != 0 {
                        let pages =
                            core::slice::from_raw_parts(page_phys_list, page_count as usize);
                        let _ =
                            crate::rmapi_node::uvm_hw_map_pages(gpu_id, pde3, pde0, va, pages);
                    }
                }
            }
            *gpu_va_out = va;
            NvStatus::OK.0
        }
        Err(st) => st.0,
    }
}

#[no_mangle]
#[inline(never)]
pub unsafe extern "C" fn nv_rs_uvm_iface_memory_free(va_space: u64, gpu_va: u64) {
    let _guard = LockGuard::acquire();
    iface_mut().memory_free(va_space, gpu_va);
}

#[no_mangle]
#[inline(never)]
pub unsafe extern "C" fn nv_rs_uvm_iface_service_device_interrupts_rm(device: u64) -> u32 {
    let _guard = LockGuard::acquire();
    iface_mut().service_device_interrupts_rm(device).0
}

#[no_mangle]
#[inline(never)]
pub unsafe extern "C" fn nv_rs_uvm_iface_own_page_fault_intr(device: u64, own: bool) -> u32 {
    if own {
        // Yield hardware replayable fault buffer polling to stock nvidia-uvm.ko.
        nv_rs_uvm_fault_poll_stop();
    }
    let _guard = LockGuard::acquire();
    iface_mut().own_page_fault_intr(device, own).0
}

#[no_mangle]
#[inline(never)]
pub unsafe extern "C" fn nv_rs_uvm_iface_address_space_create(
    device: u64,
    va_base: u64,
    va_size: u64,
    enable_ats: bool,
    va_space_out: *mut u64,
    info_out: *mut UvmGpuAddressSpaceInfo,
) -> u32 {
    if va_space_out.is_null() || info_out.is_null() {
        return NvStatus::INVALID_ARGUMENT.0;
    }
    let _guard = LockGuard::acquire();
    let iface = iface_mut();
    match iface.address_space_create(device, va_base, va_size, enable_ats) {
        Ok((handle, info)) => {
            if let Some((gpu_id, _bar0)) = iface.device_hw_ids(device) {
                if gpu_id != 0 {
                    if let Some((pde3, pde0)) = crate::rmapi_node::uvm_hw_create_vas(gpu_id) {
                        iface.set_vas_hw_pdb(handle, pde3, pde0);
                    }
                }
            }
            *va_space_out = handle;
            *info_out = info;
            NvStatus::OK.0
        }
        Err(st) => st.0,
    }
}

#[no_mangle]
#[inline(never)]
pub unsafe extern "C" fn nv_rs_uvm_iface_address_space_destroy(va_space: u64) -> u32 {
    let _guard = LockGuard::acquire();
    iface_mut().address_space_destroy(va_space).0
}

#[no_mangle]
#[inline(never)]
pub unsafe extern "C" fn nv_rs_uvm_iface_set_page_directory(
    va_space: u64,
    phys_address: u64,
    num_entries: u32,
    vidmem_aperture: bool,
    pasid: u32,
    dma_addr_out: *mut u64,
) -> u32 {
    static mut UVM_INST_SCRATCH: [u64; 32] = [0; 32];
    if dma_addr_out.is_null() {
        return NvStatus::INVALID_ARGUMENT.0;
    }
    let _guard = LockGuard::acquire();
    let iface = iface_mut();
    let prev_hw = iface.vas_hw_info(va_space);
    let user_vas = iface.vas_user_handles(va_space);
    match iface.set_page_directory(
        va_space,
        phys_address,
        num_entries,
        vidmem_aperture,
        pasid,
    ) {
        Ok(addr) => {
            if let Some((user_client, user_va_space)) = user_vas {
                let _ = crate::rmapi_node::set_vaspace_page_directory_full(
                    user_client,
                    user_va_space,
                    Some(phys_address),
                    num_entries,
                    !vidmem_aperture,
                );
                if vidmem_aperture {
                    iface.set_vas_hw_pde3(va_space, phys_address);
                }
                #[cfg(not(nv_rs_edu_guest))]
                if let Some((gpu_id, _, _, _)) = prev_hw {
                    if gpu_id != 0 {
                        crate::rmapi_node::flush_gpu_tlb(gpu_id, phys_address);
                    }
                }
            } else if let Some((gpu_id, _bar0, old_pde3, _pde0)) = prev_hw {
                if gpu_id != 0 && old_pde3 != 0 && phys_address != 0 {
                    let scratch = &mut *ptr::addr_of_mut!(UVM_INST_SCRATCH);
                    let n = iface.collect_vas_channel_insts(va_space, scratch);
                    crate::rmapi_node::uvm_hw_set_page_directory(
                        gpu_id,
                        old_pde3,
                        phys_address,
                        vidmem_aperture,
                        &scratch[..n],
                    );
                    if vidmem_aperture {
                        iface.set_vas_hw_pde3(va_space, phys_address);
                    }
                }
            }
            *dma_addr_out = addr;
            NvStatus::OK.0
        }
        Err(st) => st.0,
    }
}

#[no_mangle]
#[inline(never)]
pub unsafe extern "C" fn nv_rs_uvm_iface_unset_page_directory(va_space: u64) -> u32 {
    let _guard = LockGuard::acquire();
    let iface = iface_mut();
    if let Some((user_client, user_va_space)) = iface.vas_user_handles(va_space) {
        let _ = crate::rmapi_node::set_vaspace_page_directory_full(
            user_client,
            user_va_space,
            None,
            0,
            false,
        );
    }
    iface.unset_page_directory(va_space).0
}

#[no_mangle]
#[inline(never)]
pub unsafe extern "C" fn nv_rs_uvm_iface_p2p_object_create(
    dev1: u64,
    dev2: u64,
    p2p_handle_out: *mut u32,
) -> u32 {
    if p2p_handle_out.is_null() {
        return NvStatus::INVALID_ARGUMENT.0;
    }
    let _guard = LockGuard::acquire();
    let iface = iface_mut();
    let hw_pair = match (iface.device_hw_ids(dev1), iface.device_hw_ids(dev2)) {
        (Some((g1, _)), Some((g2, _))) if g1 != 0 && g2 != 0 && g1 != g2 => Some((g1, g2)),
        _ => None,
    };
    if let Some((g1, g2)) = hw_pair {
        if crate::rmapi_node::setup_p2p_mailbox_pair(g1, g2).is_none() {
            return NV_ERR_NOT_SUPPORTED.0;
        }
    }
    match iface.p2p_object_create(dev1, dev2) {
        Ok(h) => {
            *p2p_handle_out = h;
            NvStatus::OK.0
        }
        Err(st) => {
            if let Some((g1, g2)) = hw_pair {
                crate::rmapi_node::teardown_p2p_mailbox_pair(g1, g2);
            }
            st.0
        }
    }
}

#[no_mangle]
#[inline(never)]
pub unsafe extern "C" fn nv_rs_uvm_iface_p2p_object_destroy(session: u64, p2p_handle: u32) -> u32 {
    let _guard = LockGuard::acquire();
    let iface = iface_mut();
    if let Some((dev1, dev2)) = iface.p2p_object_devices(session, p2p_handle) {
        if let (Some((g1, _)), Some((g2, _))) =
            (iface.device_hw_ids(dev1), iface.device_hw_ids(dev2))
        {
            if g1 != 0 && g2 != 0 && g1 != g2 {
                crate::rmapi_node::teardown_p2p_mailbox_pair(g1, g2);
            }
        }
    }
    iface.p2p_object_destroy(session, p2p_handle).0
}

#[no_mangle]
#[inline(never)]
pub unsafe extern "C" fn nv_rs_uvm_iface_tsg_allocate(
    va_space: u64,
    params: *const UvmGpuTsgAllocParams,
    tsg_out: *mut u64,
) -> u32 {
    if params.is_null() || tsg_out.is_null() {
        return NvStatus::INVALID_ARGUMENT.0;
    }
    let _guard = LockGuard::acquire();
    match iface_mut().tsg_allocate(va_space, *params) {
        Ok(h) => {
            *tsg_out = h;
            NvStatus::OK.0
        }
        Err(st) => st.0,
    }
}

#[no_mangle]
#[inline(never)]
pub unsafe extern "C" fn nv_rs_uvm_iface_tsg_destroy(tsg: u64) -> u32 {
    let _guard = LockGuard::acquire();
    iface_mut().tsg_destroy(tsg).0
}

#[no_mangle]
#[inline(never)]
pub unsafe extern "C" fn nv_rs_uvm_iface_channel_allocate(
    tsg: u64,
    params: *const UvmGpuChannelAllocParams,
    userd_phys: u64,
    gpfifo_phys: u64,
    gpfifo_bytes: u64,
    channel_out: *mut u64,
    hw_runlist_out: *mut u32,
    hw_chid_out: *mut u32,
    bar0_vaddr_out: *mut u64,
) -> u32 {
    if params.is_null()
        || channel_out.is_null()
        || hw_runlist_out.is_null()
        || hw_chid_out.is_null()
        || bar0_vaddr_out.is_null()
    {
        return NvStatus::INVALID_ARGUMENT.0;
    }
    let _guard = LockGuard::acquire();
    let iface = iface_mut();
    let p = *params;
    match iface.channel_allocate(tsg, p) {
        Ok(h) => {
            let mut out_runlist = 1u32;
            let mut out_chid = (h & 0xfff) as u32;
            let mut out_bar0 = 0u64;
            if userd_phys != 0 && gpfifo_phys != 0 && gpfifo_bytes != 0 {
                if let Some((_vas, gpu_id, bar0, pde3, pde0, runlist, hw_tsg_id)) =
                    iface.tsg_hw_info(tsg)
                {
                    if gpu_id != 0 && pde3 != 0 && pde0 != 0 {
                        if let (Some(gpfifo_va), Some(hw_chid)) = (
                            iface.alloc_internal_gpu_va(gpfifo_bytes, 0x1000),
                            iface.channel_hw_chid(h),
                        ) {
                            let _ = crate::rmapi_node::uvm_hw_map_range(
                                gpu_id,
                                pde3,
                                pde0,
                                gpfifo_va,
                                gpfifo_phys,
                                gpfifo_bytes,
                                false,
                            );
                            if let Some(inst_phys) = crate::rmapi_node::uvm_hw_bind_ce_channel(
                                gpu_id,
                                u32::from(hw_chid),
                                pde3,
                                gpfifo_va,
                                p.num_gp_fifo_entries,
                                userd_phys,
                            ) {
                                let _ = iface.channel_set_hw(
                                    h, gpu_id, runlist, hw_tsg_id, inst_phys, userd_phys,
                                );
                                let scratch = &mut *ptr::addr_of_mut!(UVM_RUNLIST_SCRATCH);
                                let n = iface.collect_runlist_channels(gpu_id, runlist, scratch);
                                crate::rmapi_node::uvm_hw_submit_ce_runlist(
                                    gpu_id,
                                    runlist,
                                    &scratch[..n],
                                );
                                out_runlist = runlist;
                                out_chid = u32::from(hw_chid);
                                out_bar0 = bar0 as u64;
                            }
                        }
                    }
                }
            }
            *channel_out = h;
            *hw_runlist_out = out_runlist;
            *hw_chid_out = out_chid;
            *bar0_vaddr_out = out_bar0;
            NvStatus::OK.0
        }
        Err(st) => st.0,
    }
}

#[no_mangle]
#[inline(never)]
pub unsafe extern "C" fn nv_rs_uvm_iface_channel_destroy(channel: u64) -> u32 {
    let _guard = LockGuard::acquire();
    let iface = iface_mut();
    let hw_info = iface.channel_hw_info(channel);
    if let Some((gpu_id, _runlist, hw_tsg_id, hw_chid)) = hw_info {
        crate::rmapi_node::uvm_hw_disable_preempt_ce_channel(
            gpu_id,
            u32::from(hw_tsg_id),
            u32::from(hw_chid),
        );
    }
    let st = iface.channel_destroy(channel).0;
    if let Some((gpu_id, runlist, _hw_tsg_id, hw_chid)) = hw_info {
        let scratch = &mut *ptr::addr_of_mut!(UVM_RUNLIST_SCRATCH);
        let n = iface.collect_runlist_channels(gpu_id, runlist, scratch);
        crate::rmapi_node::uvm_hw_submit_ce_runlist(gpu_id, runlist, &scratch[..n]);
        crate::rmapi_node::uvm_hw_finish_unbind_ce_channel(gpu_id, u32::from(hw_chid));
    }
    st
}

#[no_mangle]
#[inline(never)]
pub unsafe extern "C" fn nv_rs_uvm_iface_paging_channel_allocate(
    device: u64,
    params: *const UvmGpuPagingChannelAllocParams,
    channel_out: *mut u64,
) -> u32 {
    if params.is_null() || channel_out.is_null() {
        return NvStatus::INVALID_ARGUMENT.0;
    }
    let _guard = LockGuard::acquire();
    match iface_mut().paging_channel_allocate(device, *params) {
        Ok(h) => {
            *channel_out = h;
            NvStatus::OK.0
        }
        Err(st) => st.0,
    }
}

#[no_mangle]
#[inline(never)]
pub unsafe extern "C" fn nv_rs_uvm_iface_paging_channel_destroy(channel: u64) -> u32 {
    let _guard = LockGuard::acquire();
    iface_mut().paging_channel_destroy(channel).0
}

#[no_mangle]
#[inline(never)]
pub unsafe extern "C" fn nv_rs_uvm_iface_toggle_prefetch_faults(device: u64, enable: bool) -> u32 {
    let _guard = LockGuard::acquire();
    iface_mut().toggle_prefetch_faults(device, enable).0
}

#[no_mangle]
#[inline(never)]
pub unsafe extern "C" fn nv_rs_uvm_iface_report_fatal_error(error: u32) {
    let _guard = LockGuard::acquire();
    iface_mut().report_fatal_error(NvStatus(error));
}

#[no_mangle]
#[inline(never)]
pub unsafe extern "C" fn nv_rs_uvm_iface_init_access_cntr_info(
    device: u64,
    out_info: *mut UvmGpuAccessCntrInfo,
) -> u32 {
    if out_info.is_null() {
        return NvStatus::INVALID_ARGUMENT.0;
    }
    let _guard = LockGuard::acquire();
    match iface_mut().init_access_cntr_info(device) {
        Ok(info) => {
            *out_info = info;
            NvStatus::OK.0
        }
        Err(st) => st.0,
    }
}

#[no_mangle]
#[inline(never)]
pub unsafe extern "C" fn nv_rs_uvm_iface_destroy_access_cntr_info(device: u64, handle: u32) -> u32 {
    let _guard = LockGuard::acquire();
    iface_mut().destroy_access_cntr_info(device, handle).0
}

#[no_mangle]
#[inline(never)]
pub unsafe extern "C" fn nv_rs_uvm_iface_enable_access_cntr(
    device: u64,
    handle: u32,
    config: *const UvmGpuAccessCntrConfig,
) -> u32 {
    if config.is_null() {
        return NvStatus::INVALID_ARGUMENT.0;
    }
    let _guard = LockGuard::acquire();
    iface_mut().enable_access_cntr(device, handle, *config).0
}

#[no_mangle]
#[inline(never)]
pub unsafe extern "C" fn nv_rs_uvm_iface_disable_access_cntr(device: u64, handle: u32) -> u32 {
    let _guard = LockGuard::acquire();
    iface_mut().disable_access_cntr(device, handle).0
}

#[no_mangle]
#[inline(never)]
pub unsafe extern "C" fn nv_rs_uvm_iface_flush_replayable_fault_buffer(device: u64) -> u32 {
    let _guard = LockGuard::acquire();
    iface_mut().flush_replayable_fault_buffer(device).0
}

#[no_mangle]
#[inline(never)]
pub unsafe extern "C" fn nv_rs_uvm_iface_has_pending_non_replayable_faults(
    device: u64,
    out_pending: *mut bool,
) -> u32 {
    if out_pending.is_null() {
        return NvStatus::INVALID_ARGUMENT.0;
    }
    let _guard = LockGuard::acquire();
    match iface_mut().has_pending_non_replayable_faults(device) {
        Ok(p) => {
            *out_pending = p;
            NvStatus::OK.0
        }
        Err(st) => st.0,
    }
}

#[no_mangle]
#[inline(never)]
pub unsafe extern "C" fn nv_rs_uvm_iface_dup_address_space(
    device: u64,
    user_client: u32,
    user_va_space: u32,
    va_space_out: *mut u64,
    info_out: *mut UvmGpuAddressSpaceInfo,
) -> u32 {
    if va_space_out.is_null() || info_out.is_null() {
        return NvStatus::INVALID_ARGUMENT.0;
    }
    let _guard = LockGuard::acquire();
    match iface_mut().dup_address_space(device, user_client, user_va_space) {
        Ok((h, info)) => {
            *va_space_out = h;
            *info_out = info;
            NvStatus::OK.0
        }
        Err(st) => st.0,
    }
}

#[no_mangle]
#[inline(never)]
pub unsafe extern "C" fn nv_rs_uvm_iface_dup_allocation(
    src_va_space: u64,
    src_address: u64,
    dst_va_space: u64,
    dst_va_alignment: u64,
    dst_address_out: *mut u64,
) -> u32 {
    if dst_address_out.is_null() {
        return NvStatus::INVALID_ARGUMENT.0;
    }
    let _guard = LockGuard::acquire();
    match iface_mut().dup_allocation(src_va_space, src_address, dst_va_space, dst_va_alignment) {
        Ok(addr) => {
            *dst_address_out = addr;
            NvStatus::OK.0
        }
        Err(st) => st.0,
    }
}

#[no_mangle]
#[inline(never)]
pub unsafe extern "C" fn nv_rs_uvm_iface_dup_memory(
    device: u64,
    user_client: u32,
    user_memory: u32,
    duped_handle_out: *mut u32,
    kind_out: *mut u32,
    sysmem_out: *mut u8,
    dev_desc_out: *mut u8,
    contig_out: *mut u8,
    page_size_out: *mut u64,
    phys_addr_out: *mut u64,
    size_out: *mut u64,
    uuid_out: *mut u8,
) -> u32 {
    if duped_handle_out.is_null() {
        return NvStatus::INVALID_ARGUMENT.0;
    }
    let _guard = LockGuard::acquire();
    let iface = iface_mut();
    #[cfg(not(nv_rs_edu_guest))]
    let mem_lookup = crate::rmapi_node::lookup_memory(user_client, user_memory);
    #[cfg(nv_rs_edu_guest)]
    let mem_lookup: Option<(bool, u32, u64, u64, u8)> = None;

    match iface.dup_memory(device, user_client, user_memory) {
        Ok(h) => {
            *duped_handle_out = h;
            let (kind, sysmem, dev_desc, contig, page_size, phys_addr, size, uuid) =
                if let Some((is_video, mem_gpu_id, token_or_vram, sz, pte_kind)) = mem_lookup {
                    let uuid = iface
                        .gpu_uuid_by_id(mem_gpu_id)
                        .or_else(|| iface.device_uuid(device))
                        .unwrap_or([0u8; 16]);
                    (
                        u32::from(pte_kind),
                        u8::from(!is_video),
                        1u8,
                        u8::from(is_video),
                        4096u64,
                        if is_video { token_or_vram } else { 0 },
                        sz,
                        uuid,
                    )
                } else {
                    let uuid = iface.device_uuid(device).unwrap_or([0u8; 16]);
                    (0, 1, 1, 0, 4096, 0, 4096, uuid)
                };
            if !kind_out.is_null() {
                *kind_out = kind;
            }
            if !sysmem_out.is_null() {
                *sysmem_out = sysmem;
            }
            if !dev_desc_out.is_null() {
                *dev_desc_out = dev_desc;
            }
            if !contig_out.is_null() {
                *contig_out = contig;
            }
            if !page_size_out.is_null() {
                *page_size_out = page_size;
            }
            if !phys_addr_out.is_null() {
                *phys_addr_out = phys_addr;
            }
            if !size_out.is_null() {
                *size_out = size;
            }
            if !uuid_out.is_null() {
                for (i, &b) in uuid.iter().enumerate() {
                    *uuid_out.add(i) = b;
                }
            }
            NvStatus::OK.0
        }
        Err(st) => st.0,
    }
}

#[no_mangle]
#[inline(never)]
pub unsafe extern "C" fn nv_rs_uvm_iface_free_duped_handle(device: u64, duped_handle: u32) -> u32 {
    let _guard = LockGuard::acquire();
    iface_mut().free_duped_handle(device, duped_handle).0
}

#[no_mangle]
#[inline(never)]
pub unsafe extern "C" fn nv_rs_uvm_iface_memory_cpu_map(
    va_space: u64,
    gpu_va: u64,
    length: u64,
    cpu_ptr_out: *mut u64,
) -> u32 {
    if cpu_ptr_out.is_null() {
        return NvStatus::INVALID_ARGUMENT.0;
    }
    let _guard = LockGuard::acquire();
    match iface_mut().memory_cpu_map(va_space, gpu_va, length) {
        Ok(p) => {
            *cpu_ptr_out = p;
            NvStatus::OK.0
        }
        Err(st) => st.0,
    }
}

#[no_mangle]
#[inline(never)]
pub unsafe extern "C" fn nv_rs_uvm_iface_memory_cpu_unmap(va_space: u64, cpu_ptr: u64) -> u32 {
    let _guard = LockGuard::acquire();
    iface_mut().memory_cpu_unmap(va_space, cpu_ptr).0
}

#[no_mangle]
#[inline(never)]
pub unsafe extern "C" fn nv_rs_uvm_iface_retain_channel(
    va_space: u64,
    user_client: u32,
    user_channel: u32,
    retained_out: *mut u64,
    inst_base_out: *mut u64,
    runlist_out: *mut u32,
    chid_out: *mut u32,
    tsg_id_out: *mut u32,
    engine_type_out: *mut u32,
    ctx_vram_out: *mut u64,
    ctx_size_out: *mut u64,
    uuid_out: *mut u8,
) -> u32 {
    if retained_out.is_null() {
        return NvStatus::INVALID_ARGUMENT.0;
    }
    let _guard = LockGuard::acquire();
    let iface = iface_mut();
    match iface.retain_channel(va_space, user_client, user_channel) {
        Ok(h) => {
            *retained_out = h;
            #[cfg(not(nv_rs_edu_guest))]
            let ch_lookup = crate::rmapi_node::lookup_channel(user_client, user_channel);
            #[cfg(nv_rs_edu_guest)]
            let ch_lookup: Option<(u32, u32, u32, u64, u64, u64)> = None;
            let (runlist_id, group_id, chid, inst_addr, ctx_vram, ctx_size) =
                ch_lookup.unwrap_or((0, 0, 0, 0, 0, 0));
            let engine_type = if runlist_id == 0 { 1u32 } else { 2u32 };
            if !inst_base_out.is_null() {
                *inst_base_out = inst_addr;
            }
            if !runlist_out.is_null() {
                *runlist_out = runlist_id;
            }
            if !chid_out.is_null() {
                *chid_out = chid;
            }
            if !tsg_id_out.is_null() {
                *tsg_id_out = group_id;
            }
            if !engine_type_out.is_null() {
                *engine_type_out = engine_type;
            }
            if !ctx_vram_out.is_null() {
                *ctx_vram_out = if runlist_id == 0 { ctx_vram } else { 0 };
            }
            if !ctx_size_out.is_null() {
                *ctx_size_out = if runlist_id == 0 { ctx_size } else { 0 };
            }
            if !uuid_out.is_null() {
                let uuid = iface
                    .vas_hw_info(va_space)
                    .and_then(|(gid, _, _, _)| iface.gpu_uuid_by_id(gid))
                    .unwrap_or([0u8; 16]);
                for (i, &b) in uuid.iter().enumerate() {
                    *uuid_out.add(i) = b;
                }
            }
            NvStatus::OK.0
        }
        Err(st) => st.0,
    }
}

#[no_mangle]
#[inline(never)]
pub unsafe extern "C" fn nv_rs_uvm_iface_bind_channel_resources(
    retained_channel: u64,
    resource_ids: *const u32,
    resource_vas: *const u64,
    count: u32,
) -> u32 {
    let _guard = LockGuard::acquire();
    let iface = iface_mut();
    let st = iface.bind_channel_resources(retained_channel, count);
    if st != NvStatus::OK {
        return st.0;
    }
    #[cfg(not(nv_rs_edu_guest))]
    if let Some((va_space, user_client, user_channel)) =
        iface.retained_channel_info(retained_channel)
    {
        let mut res_pairs = [(0u32, 0u64); 4];
        let n = if !resource_ids.is_null() && !resource_vas.is_null() {
            (count as usize).min(res_pairs.len())
        } else {
            0
        };
        for (i, slot) in res_pairs.iter_mut().take(n).enumerate() {
            *slot = (*resource_ids.add(i), *resource_vas.add(i));
        }
        let (bind_st, gpu_id) =
            crate::rmapi_node::bind_channel_context(user_client, user_channel, &res_pairs[..n]);
        if bind_st != NvStatus::OK {
            return bind_st.0;
        }
        if n > 0 {
            if let Some((_, _, pde3, _)) = iface.vas_hw_info(va_space) {
                if gpu_id != 0 && pde3 != 0 {
                    crate::rmapi_node::uvm_hw_map_global_ctx_in_pde3(gpu_id, pde3);
                }
            }
        }
    }
    NvStatus::OK.0
}

#[no_mangle]
#[inline(never)]
pub unsafe extern "C" fn nv_rs_uvm_iface_stop_channel(
    retained_channel: u64,
    immediate: bool,
) -> u32 {
    let _guard = LockGuard::acquire();
    let iface = iface_mut();
    #[cfg(not(nv_rs_edu_guest))]
    if let Some((_va_space, user_client, user_channel)) =
        iface.retained_channel_info(retained_channel)
    {
        crate::rmapi_node::stop_channel_context(user_client, user_channel);
    }
    iface.stop_channel(retained_channel, immediate).0
}

#[no_mangle]
#[inline(never)]
pub unsafe extern "C" fn nv_rs_uvm_iface_release_channel(retained_channel: u64) -> u32 {
    let _guard = LockGuard::acquire();
    iface_mut().release_channel(retained_channel).0
}

#[no_mangle]
#[inline(never)]
pub unsafe extern "C" fn nv_rs_uvm_iface_paging_channels_map(
    src_va_space: u64,
    src_address: u64,
    device: u64,
    dst_address_out: *mut u64,
) -> u32 {
    if dst_address_out.is_null() {
        return NvStatus::INVALID_ARGUMENT.0;
    }
    let _guard = LockGuard::acquire();
    match iface_mut().paging_channels_map(src_va_space, src_address, device) {
        Ok(addr) => {
            *dst_address_out = addr;
            NvStatus::OK.0
        }
        Err(st) => st.0,
    }
}

#[no_mangle]
#[inline(never)]
pub unsafe extern "C" fn nv_rs_uvm_iface_paging_channels_unmap(
    src_va_space: u64,
    device: u64,
) -> u32 {
    let _guard = LockGuard::acquire();
    iface_mut().paging_channels_unmap(src_va_space, device).0
}

#[no_mangle]
#[inline(never)]
pub unsafe extern "C" fn nv_rs_uvm_iface_paging_channel_push_stream(
    channel: u64,
    method_stream: *const u8,
    method_stream_size: usize,
) -> u32 {
    if method_stream.is_null() && method_stream_size != 0 {
        return NvStatus::INVALID_ARGUMENT.0;
    }
    let bytes = if method_stream_size == 0 {
        &[]
    } else {
        slice::from_raw_parts(method_stream, method_stream_size)
    };
    let _guard = LockGuard::acquire();
    iface_mut().paging_channel_push_stream(channel, bytes).0
}

#[no_mangle]
#[inline(never)]
pub unsafe extern "C" fn nv_rs_uvm_iface_report_non_replayable_fault(device: u64) -> u32 {
    let _guard = LockGuard::acquire();
    iface_mut().report_non_replayable_fault(device).0
}

#[no_mangle]
#[inline(never)]
pub unsafe extern "C" fn nv_rs_uvm_iface_get_non_replayable_faults(
    device: u64,
    count_out: *mut u32,
) -> u32 {
    if count_out.is_null() {
        return NvStatus::INVALID_ARGUMENT.0;
    }
    let _guard = LockGuard::acquire();
    match iface_mut().get_non_replayable_faults(device) {
        Ok(n) => {
            *count_out = n;
            NvStatus::OK.0
        }
        Err(st) => st.0,
    }
}

#[no_mangle]
#[inline(never)]
pub unsafe extern "C" fn nv_rs_uvm_iface_get_pma_object(device: u64, pma_out: *mut u64) -> u32 {
    if pma_out.is_null() {
        return NvStatus::INVALID_ARGUMENT.0;
    }
    let _guard = LockGuard::acquire();
    match iface_mut().get_pma_object(device) {
        Ok(p) => {
            *pma_out = p;
            NvStatus::OK.0
        }
        Err(st) => st.0,
    }
}

#[no_mangle]
#[inline(never)]
pub unsafe extern "C" fn nv_rs_uvm_iface_pma_register_eviction_callbacks(cookie: usize) -> u32 {
    let _guard = LockGuard::acquire();
    iface_mut().pma_register_eviction_callbacks(cookie).0
}

#[no_mangle]
#[inline(never)]
pub unsafe extern "C" fn nv_rs_uvm_iface_pma_unregister_eviction_callbacks() {
    let _guard = LockGuard::acquire();
    iface_mut().pma_unregister_eviction_callbacks();
}

#[no_mangle]
#[inline(never)]
pub unsafe extern "C" fn nv_rs_uvm_iface_init_fault_info(
    device: u64,
    replayable_sz_out: *mut u32,
    non_replayable_sz_out: *mut u32,
    bar0_vaddr_out: *mut u64,
    ring_cpu_out: *mut u64,
    handle_out: *mut u32,
) -> u32 {
    if replayable_sz_out.is_null()
        || non_replayable_sz_out.is_null()
        || bar0_vaddr_out.is_null()
        || ring_cpu_out.is_null()
        || handle_out.is_null()
    {
        return NvStatus::INVALID_ARGUMENT.0;
    }
    let _guard = LockGuard::acquire();
    let iface = iface_mut();
    match iface.init_fault_info(device) {
        Ok((r, nr)) => {
            let (bar0, ring_cpu, handle) = iface
                .device_live_fault_backing(device)
                .unwrap_or((0, 0, (device as u32) | 0x4600_0000));
            *replayable_sz_out = r;
            *non_replayable_sz_out = nr;
            *bar0_vaddr_out = bar0 as u64;
            *ring_cpu_out = ring_cpu as u64;
            *handle_out = handle;
            NvStatus::OK.0
        }
        Err(st) => st.0,
    }
}

#[no_mangle]
#[inline(never)]
pub unsafe extern "C" fn nv_rs_uvm_iface_destroy_fault_info(device: u64) -> u32 {
    let _guard = LockGuard::acquire();
    iface_mut().destroy_fault_info(device).0
}

#[no_mangle]
#[inline(never)]
pub unsafe extern "C" fn nv_rs_uvm_iface_get_external_alloc_ptes(
    va_space: u64,
    duped_handle: u32,
    offset: u64,
    size: u64,
    caching_type: u32,
    mapping_type: u32,
    format_type: u32,
    mapping_page_size: u64,
    pte_buf: *mut u64,
    pte_buf_bytes: u64,
    num_written_out: *mut u64,
    num_remaining_out: *mut u64,
) -> u32 {
    if num_written_out.is_null() || num_remaining_out.is_null() {
        return NvStatus::INVALID_ARGUMENT.0;
    }
    let _guard = LockGuard::acquire();
    let iface = iface_mut();
    if let Err(st) = iface.get_external_alloc_ptes(va_space, duped_handle, offset, size) {
        return st.0;
    }
    let page_size = if mapping_page_size != 0 && mapping_page_size.is_power_of_two() {
        mapping_page_size
    } else {
        4096
    };
    let total_ptes = size / page_size;
    let cap_ptes = pte_buf_bytes / 8;
    let to_write = if pte_buf.is_null() {
        0
    } else {
        total_ptes.min(cap_ptes)
    };
    #[cfg(not(nv_rs_edu_guest))]
    if to_write > 0 {
        use nv_rs_core::uvm::mmu_v2;
        use nv_rs_core::uvm::va_space::Protection;
        let vas_gpu_id = iface.vas_hw_info(va_space).map_or(0, |(gid, _, _, _)| gid);
        if let Some((_dev, user_client, user_obj)) = iface.duped_handle_info(duped_handle) {
            if let Some((is_video, mem_gpu_id, token_or_vram, _total_sz, obj_kind)) =
                crate::rmapi_node::lookup_memory(user_client, user_obj)
            {
                let is_peer_vram =
                    is_video && vas_gpu_id != 0 && mem_gpu_id != 0 && vas_gpu_id != mem_gpu_id;
                let peer_id = if is_peer_vram {
                    let Some(pid) = crate::rmapi_node::ensure_p2p_peer_id(vas_gpu_id, mem_gpu_id)
                    else {
                        return NV_ERR_NOT_SUPPORTED.0;
                    };
                    pid
                } else {
                    0
                };
                let (mut prot, mut cached) = mmu_v2::decode_external_attrs(
                    mapping_type,
                    caching_type,
                    is_video && !is_peer_vram,
                );
                if is_peer_vram {
                    // Hardware GV100 PCIe P2P Mailbox (`NV_MMU_VER2_PTE_APERTURE_PEER_MEMORY`):
                    // uncached in local L2 (`VOL=1`), PCIe atomics disabled (`ATOMIC_DISABLE=1`).
                    cached = false;
                    if matches!(prot, Protection::ReadWriteAtomic) {
                        prot = Protection::ReadWrite;
                    }
                }
                let kind = if is_peer_vram {
                    mmu_v2::PTE_KIND_PITCH
                } else if format_type == 1 {
                    mmu_v2::PTE_KIND_GENERIC_16BX2
                } else {
                    u64::from(obj_kind)
                };
                for i in 0..to_write {
                    let byte_off = offset + i * page_size;
                    let phys = if is_video {
                        token_or_vram + byte_off
                    } else {
                        let mut p = 0u64;
                        if nv_rs_rmapi_os_page_phys(token_or_vram, byte_off / 4096, &mut p) != 0 {
                            return NvStatus::INVALID_ARGUMENT.0;
                        }
                        p
                    };
                    let pte = if is_peer_vram {
                        mmu_v2::make_pte_peer_4k_kind(phys, peer_id, prot, cached, kind)
                    } else {
                        mmu_v2::make_pte_4k_kind(phys, is_video, prot, cached, kind)
                    };
                    *pte_buf.add(i as usize) = pte;
                }
            }
        }
    }
    *num_written_out = to_write;
    *num_remaining_out = total_ptes.saturating_sub(to_write);
    NvStatus::OK.0
}

#[no_mangle]
#[inline(never)]
pub unsafe extern "C" fn nv_rs_uvm_iface_get_external_alloc_phys_addrs(
    va_space: u64,
    duped_handle: u32,
    offset: u64,
    size: u64,
    mapping_page_size: u64,
    phys_buf: *mut u64,
    phys_buf_bytes: u64,
    num_written_out: *mut u64,
    num_remaining_out: *mut u64,
) -> u32 {
    if num_written_out.is_null() || num_remaining_out.is_null() {
        return NvStatus::INVALID_ARGUMENT.0;
    }
    let _guard = LockGuard::acquire();
    let iface = iface_mut();
    if let Err(st) = iface.get_external_alloc_phys_addrs(va_space, duped_handle, offset, size) {
        return st.0;
    }
    let page_size = if mapping_page_size != 0 && mapping_page_size.is_power_of_two() {
        mapping_page_size
    } else {
        4096
    };
    let total = size / page_size;
    let cap = phys_buf_bytes / 8;
    let to_write = if phys_buf.is_null() {
        0
    } else {
        total.min(cap)
    };
    #[cfg(not(nv_rs_edu_guest))]
    if to_write > 0 {
        if let Some((_dev, user_client, user_obj)) = iface.duped_handle_info(duped_handle) {
            if let Some((is_video, _mem_gpu_id, token_or_vram, _total_sz, _kind)) =
                crate::rmapi_node::lookup_memory(user_client, user_obj)
            {
                for i in 0..to_write {
                    let byte_off = offset + i * page_size;
                    let phys = if is_video {
                        token_or_vram + byte_off
                    } else {
                        let mut p = 0u64;
                        if nv_rs_rmapi_os_page_phys(token_or_vram, byte_off / 4096, &mut p) != 0 {
                            return NvStatus::INVALID_ARGUMENT.0;
                        }
                        p
                    };
                    *phys_buf.add(i as usize) = phys;
                }
            }
        }
    }
    *num_written_out = to_write;
    *num_remaining_out = total.saturating_sub(to_write);
    NvStatus::OK.0
}

#[no_mangle]
#[inline(never)]
pub unsafe extern "C" fn nv_rs_uvm_iface_get_channel_resource_ptes(
    va_space: u64,
    resource_descriptor: u64,
    offset: u64,
    size: u64,
    mapping_page_size: u64,
    pte_buf: *mut u64,
    pte_buf_bytes: u64,
    num_written_out: *mut u64,
    num_remaining_out: *mut u64,
) -> u32 {
    if num_written_out.is_null() || num_remaining_out.is_null() {
        return NvStatus::INVALID_ARGUMENT.0;
    }
    let _guard = LockGuard::acquire();
    if let Err(st) = iface_mut().get_channel_resource_ptes(va_space, resource_descriptor, offset, size)
    {
        return st.0;
    }
    let page_size = if mapping_page_size != 0 && mapping_page_size.is_power_of_two() {
        mapping_page_size
    } else {
        4096
    };
    let total_ptes = size / page_size;
    let cap_ptes = pte_buf_bytes / 8;
    let to_write = if pte_buf.is_null() {
        0
    } else {
        total_ptes.min(cap_ptes)
    };
    if to_write > 0 {
        use nv_rs_core::uvm::mmu_v2;
        use nv_rs_core::uvm::va_space::Protection;
        for i in 0..to_write {
            let phys = resource_descriptor + offset + i * page_size;
            let pte = mmu_v2::make_pte_4k(phys, true, Protection::ReadWriteAtomic, true);
            *pte_buf.add(i as usize) = pte;
        }
    }
    *num_written_out = to_write;
    *num_remaining_out = total_ptes.saturating_sub(to_write);
    NvStatus::OK.0
}

#[no_mangle]
#[inline(never)]
pub unsafe extern "C" fn nv_rs_uvm_iface_pma_alloc_pages(
    pma: u64,
    page_size: u64,
    out_pages: *mut u64,
    page_count: usize,
) -> u32 {
    if out_pages.is_null() && page_count != 0 {
        return NvStatus::INVALID_ARGUMENT.0;
    }
    let pages = if page_count == 0 {
        &mut []
    } else {
        slice::from_raw_parts_mut(out_pages, page_count)
    };
    let _guard = LockGuard::acquire();
    iface_mut().pma_alloc_pages(pma, page_size, pages).0
}

#[no_mangle]
#[inline(never)]
pub unsafe extern "C" fn nv_rs_uvm_iface_pma_pin_pages(
    pma: u64,
    pages_ptr: *const u64,
    page_count: usize,
    page_size: u64,
) -> u32 {
    if pages_ptr.is_null() && page_count != 0 {
        return NvStatus::INVALID_ARGUMENT.0;
    }
    let pages = if page_count == 0 {
        &[]
    } else {
        slice::from_raw_parts(pages_ptr, page_count)
    };
    let _guard = LockGuard::acquire();
    iface_mut().pma_pin_pages(pma, pages, page_size).0
}

#[no_mangle]
#[inline(never)]
pub unsafe extern "C" fn nv_rs_uvm_iface_pma_free_pages(
    pma: u64,
    pages_ptr: *const u64,
    page_count: usize,
    page_size: u64,
) -> u32 {
    if pages_ptr.is_null() && page_count != 0 {
        return NvStatus::INVALID_ARGUMENT.0;
    }
    let pages = if page_count == 0 {
        &[]
    } else {
        slice::from_raw_parts(pages_ptr, page_count)
    };
    let _guard = LockGuard::acquire();
    iface_mut().pma_free_pages(pma, pages, page_size).0
}

#[no_mangle]
#[inline(never)]
pub unsafe extern "C" fn nv_rs_uvm_iface_csl_init_context(
    channel: u64,
    csl_ctx_out: *mut u64,
) -> u32 {
    if csl_ctx_out.is_null() {
        return NvStatus::INVALID_ARGUMENT.0;
    }
    let _guard = LockGuard::acquire();
    match iface_mut().csl_init_context(channel) {
        Ok(h) => {
            *csl_ctx_out = h;
            NvStatus::OK.0
        }
        Err(st) => st.0,
    }
}

#[no_mangle]
#[inline(never)]
pub unsafe extern "C" fn nv_rs_uvm_iface_deinit_csl_context(csl_ctx: u64) -> u32 {
    let _guard = LockGuard::acquire();
    iface_mut().deinit_csl_context(csl_ctx).0
}

#[no_mangle]
#[inline(never)]
pub unsafe extern "C" fn nv_rs_uvm_iface_csl_rotate_key(
    ctx_handles: *const u64,
    count: usize,
) -> u32 {
    if ctx_handles.is_null() && count != 0 {
        return NvStatus::INVALID_ARGUMENT.0;
    }
    let handles = if count == 0 {
        &[]
    } else {
        slice::from_raw_parts(ctx_handles, count)
    };
    let _guard = LockGuard::acquire();
    iface_mut().csl_rotate_key(handles).0
}

#[no_mangle]
#[inline(never)]
pub unsafe extern "C" fn nv_rs_uvm_iface_csl_rotate_iv(csl_ctx: u64) -> u32 {
    let _guard = LockGuard::acquire();
    iface_mut().csl_rotate_iv(csl_ctx).0
}

#[no_mangle]
#[inline(never)]
pub unsafe extern "C" fn nv_rs_uvm_iface_csl_increment_iv(
    csl_ctx: u64,
    increment: u64,
    new_iv_out: *mut u64,
) -> u32 {
    if new_iv_out.is_null() {
        return NvStatus::INVALID_ARGUMENT.0;
    }
    let _guard = LockGuard::acquire();
    match iface_mut().csl_increment_iv(csl_ctx, increment) {
        Ok(v) => {
            *new_iv_out = v;
            NvStatus::OK.0
        }
        Err(st) => st.0,
    }
}

#[no_mangle]
#[inline(never)]
pub unsafe extern "C" fn nv_rs_uvm_iface_csl_query_message_pool(
    csl_ctx: u64,
    remaining_out: *mut u64,
) -> u32 {
    if remaining_out.is_null() {
        return NvStatus::INVALID_ARGUMENT.0;
    }
    let _guard = LockGuard::acquire();
    match iface_mut().csl_query_message_pool(csl_ctx) {
        Ok(r) => {
            *remaining_out = r;
            NvStatus::OK.0
        }
        Err(st) => st.0,
    }
}

#[no_mangle]
#[inline(never)]
pub unsafe extern "C" fn nv_rs_uvm_iface_csl_log_encryption(csl_ctx: u64, buffer_size: u32) -> u32 {
    let _guard = LockGuard::acquire();
    iface_mut().csl_log_encryption(csl_ctx, buffer_size).0
}

#[no_mangle]
#[inline(never)]
pub unsafe extern "C" fn nv_rs_uvm_iface_csl_encrypt(
    csl_ctx: u64,
    input: *const u8,
    output: *mut u8,
    len: usize,
) -> u32 {
    if (input.is_null() || output.is_null()) && len != 0 {
        return NvStatus::INVALID_ARGUMENT.0;
    }
    let inp = if len == 0 {
        &[]
    } else {
        slice::from_raw_parts(input, len)
    };
    let out = if len == 0 {
        &mut []
    } else {
        slice::from_raw_parts_mut(output, len)
    };
    let _guard = LockGuard::acquire();
    iface_mut().csl_encrypt(csl_ctx, inp, out).0
}

#[no_mangle]
#[inline(never)]
pub unsafe extern "C" fn nv_rs_uvm_iface_csl_decrypt(
    csl_ctx: u64,
    input: *const u8,
    output: *mut u8,
    len: usize,
) -> u32 {
    if (input.is_null() || output.is_null()) && len != 0 {
        return NvStatus::INVALID_ARGUMENT.0;
    }
    let inp = if len == 0 {
        &[]
    } else {
        slice::from_raw_parts(input, len)
    };
    let out = if len == 0 {
        &mut []
    } else {
        slice::from_raw_parts_mut(output, len)
    };
    let _guard = LockGuard::acquire();
    iface_mut().csl_decrypt(csl_ctx, inp, out).0
}

#[no_mangle]
#[inline(never)]
pub unsafe extern "C" fn nv_rs_uvm_iface_get_p2p_caps(
    dev_a: u64,
    dev_b: u64,
    out_caps: *mut UvmGpuP2PCapsParams,
) -> u32 {
    if out_caps.is_null() {
        return NvStatus::INVALID_ARGUMENT.0;
    }
    let _guard = LockGuard::acquire();
    let iface = iface_mut();
    let (peer_a, peer_b) = match (iface.device_hw_ids(dev_a), iface.device_hw_ids(dev_b)) {
        (Some((g_a, _)), Some((g_b, _))) if g_a != 0 && g_b != 0 && g_a != g_b => {
            match crate::rmapi_node::p2p_peer_ids(g_a, g_b) {
                Some((pa, pb)) => (u32::from(pa), u32::from(pb)),
                None => (INVALID_PEER_ID, INVALID_PEER_ID),
            }
        }
        _ => (INVALID_PEER_ID, INVALID_PEER_ID),
    };
    let link = PeerLink {
        link_type: UvmLinkType::Pcie,
        peer_id_a_to_b: peer_a,
        peer_id_b_to_a: peer_b,
        egm_peer_id_a_to_b: INVALID_PEER_ID,
        egm_peer_id_b_to_a: INVALID_PEER_ID,
        optimal_write_ce_a: 0,
        optimal_write_ce_b: 0,
        total_line_rate_mbps: 16_000,
        bar1_dma_addr: [0; 2],
        bar1_dma_size: [0; 2],
    };
    match iface.get_p2p_caps(dev_a, dev_b, link) {
        Ok(caps) => {
            *out_caps = caps;
            NvStatus::OK.0
        }
        Err(st) => st.0,
    }
}

#[no_mangle]
#[inline(never)]
pub unsafe extern "C" fn nv_rs_uvm_iface_csl_sign(
    csl_ctx: u64,
    input: *const u8,
    len: usize,
    auth_tag_out: *mut [u8; 16],
) -> u32 {
    if auth_tag_out.is_null() || (input.is_null() && len != 0) {
        return NvStatus::INVALID_ARGUMENT.0;
    }
    let inp = if len == 0 {
        &[]
    } else {
        slice::from_raw_parts(input, len)
    };
    let _guard = LockGuard::acquire();
    iface_mut().csl_sign(csl_ctx, inp, &mut *auth_tag_out).0
}
