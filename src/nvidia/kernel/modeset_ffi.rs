//! Kernel C-ABI FFI bridge for `nvidia-modeset` (`nv-modeset-interface.h`, 580.178.04).
//!
//! Exposes `nv_rs_modeset_*` entry points backed by `nv_rs_core::gpu::display::ModesetRegistry`,
//! synchronized via `nv_rs_rm_api_lock`/`unlock`. Prefixed `nv_rs_modeset_*` so `nvidia_rs.ko`
//! can coexist with stock `nvidia.ko` during side-by-side Dual-GPU Parity runs without
//! colliding on Linux's global `EXPORT_SYMBOL(nvidia_get_rm_ops)` namespace.

use core::{ptr, slice};
use nv_rs_abi::NvStatus;
use nv_rs_core::gpu::display::{
    ModesetRegistry, NvGpuInfo, NvGpuPciInfo, NvModesetCallbacks, NvModesetRmOps,
    NvModesetSystemInfo, NV_MAX_GPUS, NV_MODESET_VERSION_STRING,
};

extern "C" {
    fn nv_rs_rm_api_lock();
    fn nv_rs_rm_api_unlock();
    fn nv_rs_rmapi_kernel_open_gpu(gpu_id: u32) -> i32;
    fn nv_rs_rmapi_kernel_close_gpu(gpu_id: u32);
}

static mut MODESET_REG: ModesetRegistry = ModesetRegistry::new();
static VERSION_CSTR: &[u8] = b"580.178.04\0";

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
unsafe fn reg_mut() -> &'static mut ModesetRegistry {
    &mut *ptr::addr_of_mut!(MODESET_REG)
}

/// Registers a live probed GPU in the `nvidia-modeset` RM registry.
///
/// # Safety
/// Must be called while `nv_rs_rm_api_lock` is already held (e.g., from `activate_runtime`
/// on `nvidia_rs_rt` while the opener thread holds `nv_rs_rm_api_lock`). Re-acquiring the
/// lock here would self-deadlock.
#[inline(never)]
pub(crate) unsafe fn register_live_gpu(gpu_id: u32) {
    let info = NvGpuInfo {
        gpu_id,
        pci_info: NvGpuPciInfo {
            domain: (gpu_id >> 16) & 0xffff,
            bus: ((gpu_id >> 8) & 0xff) as u8,
            slot: (gpu_id & 0xff) as u8,
            function: 0,
        },
        needs_numa_setup: 0,
        os_device_ptr: 0,
    };
    let _ = reg_mut().register_gpu(info);
}

#[no_mangle]
pub unsafe extern "C" fn nv_rs_modeset_register_gpu(
    gpu_id: u32,
    domain: u32,
    bus: u8,
    slot: u8,
    function: u8,
    os_device_ptr: *mut core::ffi::c_void,
) -> bool {
    let info = NvGpuInfo {
        gpu_id,
        pci_info: NvGpuPciInfo {
            domain,
            bus,
            slot,
            function,
        },
        needs_numa_setup: 0,
        os_device_ptr: os_device_ptr as usize,
    };
    let (ok, probe_fn) = {
        let _guard = LockGuard::acquire();
        let existed = reg_mut().gpu_info(gpu_id).is_some();
        let ok = reg_mut().register_gpu(info);
        let probe_fn = if ok && !existed {
            reg_mut().callbacks().map_or(0, |cb| cb.probe)
        } else {
            0
        };
        (ok, probe_fn)
    };
    if probe_fn != 0 {
        let cb: extern "C" fn(*const NvGpuInfo) = core::mem::transmute(probe_fn);
        cb(&info);
    }
    ok
}

#[no_mangle]
pub unsafe extern "C" fn nv_rs_modeset_unregister_gpu(gpu_id: u32) -> bool {
    let (removed, remove_fn) = {
        let _guard = LockGuard::acquire();
        let removed = reg_mut().unregister_gpu(gpu_id);
        let remove_fn = if removed {
            reg_mut().callbacks().map_or(0, |cb| cb.remove)
        } else {
            0
        };
        (removed, remove_fn)
    };
    if remove_fn != 0 {
        let cb: extern "C" fn(u32) = core::mem::transmute(remove_fn);
        cb(gpu_id);
    }
    removed
}

/// Dispatches `nvidia_modeset_callbacks_t::suspend` matching `nv-modeset-interface.c`.
#[no_mangle]
pub unsafe extern "C" fn nv_rs_modeset_notify_suspend(gpu_id: u32) {
    let suspend_fn = {
        let _guard = LockGuard::acquire();
        reg_mut().callbacks().map_or(0, |cb| cb.suspend)
    };
    if suspend_fn != 0 {
        let cb: extern "C" fn(u32) = core::mem::transmute(suspend_fn);
        cb(gpu_id);
    }
}

/// Dispatches `nvidia_modeset_callbacks_t::resume` matching `nv-modeset-interface.c`.
#[no_mangle]
pub unsafe extern "C" fn nv_rs_modeset_notify_resume(gpu_id: u32) {
    let resume_fn = {
        let _guard = LockGuard::acquire();
        reg_mut().callbacks().map_or(0, |cb| cb.resume)
    };
    if resume_fn != 0 {
        let cb: extern "C" fn(u32) = core::mem::transmute(resume_fn);
        cb(gpu_id);
    }
}

#[no_mangle]
pub unsafe extern "C" fn nv_rs_modeset_alloc_stack(sp: *mut *mut core::ffi::c_void) -> i32 {
    if !sp.is_null() {
        *sp = ptr::null_mut();
    }
    0
}

#[no_mangle]
pub unsafe extern "C" fn nv_rs_modeset_free_stack(_sp: *mut core::ffi::c_void) {}

#[no_mangle]
pub unsafe extern "C" fn nv_rs_modeset_enumerate_gpus(gpu_info: *mut NvGpuInfo) -> u32 {
    if gpu_info.is_null() {
        return 0;
    }
    let _guard = LockGuard::acquire();
    let out = slice::from_raw_parts_mut(gpu_info, NV_MAX_GPUS);
    reg_mut().enumerate_gpus(out)
}

#[no_mangle]
pub unsafe extern "C" fn nv_rs_modeset_open_gpu(gpu_id: u32, _sp: *mut core::ffi::c_void) -> i32 {
    let rc = nv_rs_rmapi_kernel_open_gpu(gpu_id);
    if rc != 0 {
        return rc;
    }
    let _guard = LockGuard::acquire();
    match reg_mut().open_gpu(gpu_id) {
        Ok(_) => 0,
        Err(errno) => errno,
    }
}

#[no_mangle]
pub unsafe extern "C" fn nv_rs_modeset_close_gpu(gpu_id: u32, _sp: *mut core::ffi::c_void) {
    {
        let _guard = LockGuard::acquire();
        let _ = reg_mut().close_gpu(gpu_id);
    }
    nv_rs_rmapi_kernel_close_gpu(gpu_id);
}

#[no_mangle]
pub unsafe extern "C" fn nv_rs_modeset_op(
    _sp: *mut core::ffi::c_void,
    ops_cmd: *mut core::ffi::c_void,
) {
    let _guard = LockGuard::acquire();
    crate::rmapi_node::execute_kernel_rmapi_op(ops_cmd);
}

#[no_mangle]
pub unsafe extern "C" fn nv_rs_modeset_set_callbacks(cb: *const NvModesetCallbacks) -> i32 {
    let _guard = LockGuard::acquire();
    let val = if cb.is_null() { None } else { Some(*cb) };
    reg_mut().set_callbacks(val)
}

/// Fills `nvidia_modeset_rm_ops_t` after validating `version_string == "580.178.04"`.
#[no_mangle]
pub unsafe extern "C" fn nv_rs_modeset_get_rm_ops(rm_ops: *mut NvModesetRmOps) -> u32 {
    if rm_ops.is_null() {
        return NvStatus(0x1f).0; // NV_ERR_INVALID_ARGUMENT
    }
    let ver_ptr = (*rm_ops).version_string as *const u8;
    if ver_ptr.is_null() {
        return NvStatus(0x1f).0;
    }
    let expected = NV_MODESET_VERSION_STRING.as_bytes();
    let mut i = 0;
    while i < expected.len() {
        if *ver_ptr.add(i) != expected[i] {
            (*rm_ops).version_string = VERSION_CSTR.as_ptr() as usize;
            return NvStatus(0xffff).0; // NV_ERR_GENERIC (matches nv-modeset-interface.c)
        }
        i += 1;
    }
    if *ver_ptr.add(expected.len()) != 0 {
        (*rm_ops).version_string = VERSION_CSTR.as_ptr() as usize;
        return NvStatus(0xffff).0;
    }
    (*rm_ops).version_string = VERSION_CSTR.as_ptr() as usize;
    (*rm_ops).system_info = NvModesetSystemInfo {
        allow_write_combining: 1,
    };
    (*rm_ops).alloc_stack = nv_rs_modeset_alloc_stack as *const () as usize;
    (*rm_ops).free_stack = nv_rs_modeset_free_stack as *const () as usize;
    (*rm_ops).enumerate_gpus = nv_rs_modeset_enumerate_gpus as *const () as usize;
    (*rm_ops).open_gpu = nv_rs_modeset_open_gpu as *const () as usize;
    (*rm_ops).close_gpu = nv_rs_modeset_close_gpu as *const () as usize;
    (*rm_ops).op = nv_rs_modeset_op as *const () as usize;
    (*rm_ops).set_callbacks = nv_rs_modeset_set_callbacks as *const () as usize;
    0
}
