//! FFI of the RM API control node and the per-GPU device nodes
//! (`kernel-open/nvidia/rmapi_node.c`).
//!
//! The C side owns the character devices, copies user memory and serializes every call
//! below with one mutex, which stands in for the original's RM API lock. No user pointer is
//! dereferenced here. The state is a single `ControlNode` in storage the C side allocates.
//! Memory objects reach the kernel's page allocator through `memory_os::KernelOs`; nothing
//! on these paths touches a device.
/// The operating-system side of memory objects (`rmapi::memory::OsMemory`).
#[path = "rmapi_memory.rs"]
mod memory_os;

use crate::protocol;
use core::{mem, ptr, slice};
use memory_os::KernelOs;
use nv_rs_abi::{CardInfo, PciInfo};
use nv_rs_core::inventory::CardInventory;
use nv_rs_core::rmapi::client::UserWrites;
use nv_rs_core::rmapi::gpu::GpuFacts;
use nv_rs_core::rmapi::node::{self, Call, ControlNode, FileRole, Step, ATTACH_REGISTERS};
use nv_rs_core::rmapi::server::Caller;
use nv_rs_core::rmapi::system::{Gpu, ESC_CHECK_VERSION_STR};

pub const MAX_CLIENTS: usize = 64;
pub const MAX_RESOURCES: usize = 1024;
pub type Node = ControlNode<MAX_CLIENTS, MAX_RESOURCES>;
/// Largest escape block (the 32-entry `NV_ESC_CARD_INFO` reply is 2,304 bytes).
pub const TOP_MAX: usize = 16_384;
const EINVAL: i32 = -22;

static EMPTY: Node = Node::new();

/// PCI facts of a GPU this driver has bound, as the PCI probe saw them.
#[repr(C)]
pub struct RmapiGpu {
    pub domain: u32,
    pub bus: u8,
    pub slot: u8,
    pub function: u8,
    pub reserved: u8,
    pub vendor: u16,
    pub device: u16,
    pub irq: u32,
    pub bar0: u64,
    pub bar0_size: u64,
    pub bar1: u64,
    pub bar1_size: u64,
    pub subsystem_vendor: u16,
    pub subsystem: u16,
    pub revision: u8,
    /// PMC_BOOT_0 as the PCI probe read it.
    pub boot0: u32,
}

/// One buffer the C side writes to user memory after `nv_rs_rmapi_execute`.
#[repr(C)]
pub struct RmapiWrite {
    pub address: u64,
    pub data: *const u8,
    pub length: usize,
}

fn valid(node: *mut Node) -> bool {
    !node.is_null() && (node as usize).is_multiple_of(mem::align_of::<Node>())
}

#[no_mangle]
pub extern "C" fn nv_rs_rmapi_state_size() -> usize {
    mem::size_of::<Node>()
}
#[no_mangle]
pub extern "C" fn nv_rs_rmapi_state_align() -> usize {
    mem::align_of::<Node>()
}

/// # Safety
/// `node` is exclusive writable storage of `nv_rs_rmapi_state_size()` bytes.
#[no_mangle]
pub unsafe extern "C" fn nv_rs_rmapi_init(node: *mut Node) -> i32 {
    if !valid(node) {
        return EINVAL;
    }
    // Byte copy of the constant initial value: no large temporary, no memcpy call.
    let source = ptr::addr_of!(EMPTY).cast::<mem::MaybeUninit<u8>>();
    let target = node.cast::<mem::MaybeUninit<u8>>();
    for index in 0..mem::size_of::<Node>() {
        ptr::write_volatile(target.add(index), ptr::read_volatile(source.add(index)));
    }
    0
}

/// Gives the GPU the lowest minor number no listed GPU has and returns it.
///
/// # Safety
/// `node` was initialized; the caller holds the node mutex; `gpu` is readable.
#[no_mangle]
pub unsafe extern "C" fn nv_rs_rmapi_gpu_add(node: *mut Node, gpu: *const RmapiGpu) -> i32 {
    if !valid(node) || gpu.is_null() {
        return EINVAL;
    }
    let (node, gpu) = (&mut *node, &*gpu);
    if gpu.slot > 31 || gpu.function > 7 || gpu.irq > u32::from(u16::MAX) {
        return EINVAL;
    }
    let mut minor = 0u32;
    while (0..node.gpus.len())
        .filter_map(|index| node.gpus.card(index))
        .any(|card| card.info.minor_number == minor)
    {
        minor += 1;
    }
    let card = CardInfo {
        valid: 0,
        pci_info: PciInfo {
            domain: gpu.domain,
            bus: gpu.bus,
            slot: gpu.slot,
            function: gpu.function,
            vendor_id: gpu.vendor,
            device_id: gpu.device,
        },
        // gpuGenerate32BitId: the function number is not part of the id.
        gpu_id: (gpu.domain & 0xffff) << 16 | u32::from(gpu.bus) << 8 | u32::from(gpu.slot),
        interrupt_line: gpu.irq as u16,
        reg_address: gpu.bar0,
        reg_size: gpu.bar0_size,
        fb_address: gpu.bar1,
        fb_size: gpu.bar1_size,
        minor_number: minor,
        dev_name: [0; 10],
    };
    match node.gpus.add(Gpu {
        card,
        extra: 0,
        excluded: false,
        // Attached while the GPU's device node is open (`GpuTable::open`).
        attached: None,
        facts: Some(GpuFacts::new(
            gpu.boot0,
            u32::from(gpu.device) << 16 | u32::from(gpu.vendor),
            u32::from(gpu.subsystem) << 16 | u32::from(gpu.subsystem_vendor),
            gpu.revision,
        )),
        opens: 0,
    }) {
        Ok(_) => minor as i32,
        Err(error) => error,
    }
}

/// # Safety
/// As for `nv_rs_rmapi_gpu_add`.
#[no_mangle]
pub unsafe extern "C" fn nv_rs_rmapi_gpu_remove(
    node: *mut Node,
    domain: u32,
    bus: u8,
    slot: u8,
) -> i32 {
    if !valid(node) {
        return EINVAL;
    }
    let gpu_id = (domain & 0xffff) << 16 | u32::from(bus) << 8 | u32::from(slot);
    // Devices bound to the GPU go first, whoever owns them.
    (&mut *node).detach_with(&mut KernelOs, gpu_id);
    match (&mut *node).gpus.remove(gpu_id) {
        Ok(()) => 0,
        Err(error) => error,
    }
}

/// Minor number of a listed GPU, or a negative errno.
///
/// # Safety
/// As for `nv_rs_rmapi_gpu_add`.
#[no_mangle]
pub unsafe extern "C" fn nv_rs_rmapi_gpu_minor(
    node: *mut Node,
    domain: u32,
    bus: u8,
    slot: u8,
) -> i32 {
    if !valid(node) {
        return EINVAL;
    }
    let gpu_id = (domain & 0xffff) << 16 | u32::from(bus) << 8 | u32::from(slot);
    (&*node)
        .gpus
        .minor_of(gpu_id)
        .map_or(-2, |minor| minor as i32)
}

unsafe fn block<'a>(data: *mut u8, length: usize) -> &'a mut [u8] {
    if length == 0 {
        &mut []
    } else {
        slice::from_raw_parts_mut(data, length)
    }
}

/// Returns 1 when the request is complete (`*result` is the ioctl result, the escape block
/// is to be copied back), 0 when `*length` bytes at user address `*address` are to be
/// copied in before `nv_rs_rmapi_execute`, or a negative errno for invalid arguments.
///
/// # Safety
/// `node` was initialized; the caller holds the node mutex; `top` holds `top_length`
/// copied bytes; the three out pointers are writable.
#[no_mangle]
pub unsafe extern "C" fn nv_rs_rmapi_prepare(
    node: *mut Node,
    owner: u64,
    admin: bool,
    control_node: bool,
    gpu_access: u32,
    escape: u32,
    top: *mut u8,
    top_length: usize,
    address: *mut u64,
    length: *mut usize,
    result: *mut i32,
) -> i32 {
    if !valid(node)
        || (top.is_null() && top_length != 0)
        || top_length > TOP_MAX
        || address.is_null()
        || length.is_null()
        || result.is_null()
    {
        return EINVAL;
    }
    let call = Call {
        caller: Caller {
            owner,
            admin,
            gpu_access,
            pinned: false,
        },
        escape,
        control_node,
    };
    match (&*node).prepare(&call, block(top, top_length)) {
        Step::Finish(value) => {
            ptr::write(result, value);
            1
        }
        Step::Copy { address: user, len } => {
            ptr::write(address, user);
            ptr::write(length, len);
            0
        }
    }
}

/// Runs the escape and returns the ioctl result. `writes` receives up to three buffers to
/// copy to user memory and `write_count` their number.
///
/// # Safety
/// As for `nv_rs_rmapi_prepare`; `params` holds the `params_length` bytes that call asked
/// for; `writes` has room for three entries.
#[no_mangle]
pub unsafe extern "C" fn nv_rs_rmapi_execute(
    node: *mut Node,
    owner: u64,
    admin: bool,
    control_node: bool,
    gpu_access: u32,
    escape: u32,
    top: *mut u8,
    top_length: usize,
    params: *mut u8,
    params_length: usize,
    writes: *mut RmapiWrite,
    write_count: *mut u32,
) -> i32 {
    if !valid(node)
        || (top.is_null() && top_length != 0)
        || top_length > TOP_MAX
        || (params.is_null() && params_length != 0)
        || writes.is_null()
        || write_count.is_null()
    {
        return EINVAL;
    }
    ptr::write(write_count, 0);
    let top = block(top, top_length);
    if escape == ESC_CHECK_VERSION_STR {
        // rm_perform_version_check; nv.c accepts it on the control node only.
        return if control_node {
            protocol::version_check(top)
        } else {
            EINVAL
        };
    }
    let call = Call {
        caller: Caller {
            owner,
            admin,
            gpu_access,
            pinned: false,
        },
        escape,
        control_node,
    };
    let mut pending = UserWrites::default();
    let value = (&mut *node).execute_with(
        &mut KernelOs,
        &call,
        top,
        block(params, params_length),
        &mut pending,
    );
    for (index, write) in pending.writes[..pending.count].iter().enumerate() {
        ptr::write(
            writes.add(index),
            RmapiWrite {
                address: write.address,
                data: write.text.as_ptr(),
                length: write.text.len(),
            },
        );
    }
    ptr::write(write_count, pending.count as u32);
    value
}

/// A parameter or string copy faulted; see `ControlNode::copy_fault`.
///
/// # Safety
/// `top` holds `top_length` bytes.
#[no_mangle]
pub unsafe extern "C" fn nv_rs_rmapi_copy_fault(
    escape: u32,
    top: *mut u8,
    top_length: usize,
    output: bool,
) -> i32 {
    if top.is_null() || top_length > TOP_MAX {
        return EINVAL;
    }
    Node::copy_fault(escape, block(top, top_length), output)
}

/// The file identified by `owner` was released: its clients are freed.
///
/// # Safety
/// `node` was initialized; the caller holds the node mutex.
#[no_mangle]
pub unsafe extern "C" fn nv_rs_rmapi_close(node: *mut Node, owner: u64) -> i32 {
    if !valid(node) {
        return EINVAL;
    }
    (&mut *node).close_with(&mut KernelOs, owner) as i32
}

/// A file of the device node `minor` was opened; the first one attaches the GPU.
///
/// # Safety
/// `node` was initialized; the caller holds the node mutex.
#[no_mangle]
pub unsafe extern "C" fn nv_rs_rmapi_gpu_open(node: *mut Node, minor: u32) -> i32 {
    if !valid(node) {
        return EINVAL;
    }
    match (&mut *node).gpu_open(minor) {
        Ok(()) => 0,
        Err(error) => error,
    }
}

/// Number of BAR0 registers the first open of a GV100's device node reads
/// (`node::ATTACH_REGISTERS`: the Jtag word 0x1373a0 and the display fuse word 0x21c04 of
/// the original's attach-time presence check of the display engines, then the eleven
/// PCE-LCE words 0x104040..0x104060, 0x104034 and 0x104038 the copy-engine class update of
/// the original's KernelCE StateLoad reads). All are read, none is written.
#[no_mangle]
pub extern "C" fn nv_rs_rmapi_attach_register_count() -> u32 {
    ATTACH_REGISTERS.len() as u32
}
/// BAR0 offset of attach register `index`, or `u32::MAX`.
#[no_mangle]
pub extern "C" fn nv_rs_rmapi_attach_register(index: u32) -> u32 {
    ATTACH_REGISTERS
        .get(index as usize)
        .copied()
        .unwrap_or(u32::MAX)
}

/// Whether the attach registers of the GPU behind `minor` are still to be read.
///
/// # Safety
/// As for `nv_rs_rmapi_gpu_open`.
#[no_mangle]
pub unsafe extern "C" fn nv_rs_rmapi_gpu_needs_registers(node: *mut Node, minor: u32) -> bool {
    valid(node) && (&mut *node).gpu_needs_attach_registers(minor)
}

/// Hands over the `nv_rs_rmapi_attach_register_count()` values read from the GPU.
///
/// # Safety
/// As for `nv_rs_rmapi_gpu_open`; `values` holds `count` readable words.
#[no_mangle]
pub unsafe extern "C" fn nv_rs_rmapi_gpu_attach_registers(
    node: *mut Node,
    minor: u32,
    values: *const u32,
    count: u32,
) -> i32 {
    if !valid(node) || values.is_null() || count as usize != ATTACH_REGISTERS.len() {
        return EINVAL;
    }
    let mut words = [0u32; ATTACH_REGISTERS.len()];
    for (index, word) in words.iter_mut().enumerate() {
        *word = values.add(index).read();
    }
    match (&mut *node).gpu_attach_registers(minor, &words) {
        Ok(()) => 0,
        Err(error) => error,
    }
}

/// PCI vendor and device id of the machine's first host bridge: the chipset inputs of the
/// host capabilities (0x801402).
///
/// # Safety
/// `node` was initialized; the caller holds the node mutex.
#[no_mangle]
pub unsafe extern "C" fn nv_rs_rmapi_set_host_bridge(
    node: *mut Node,
    vendor: u16,
    device: u16,
) -> i32 {
    if !valid(node) {
        return EINVAL;
    }
    let chipset = &mut (&mut *node).gpus.props.chipset;
    chipset.bridge_vendor = vendor;
    chipset.bridge_device = device;
    0
}

/// A file of the device node `minor` was released; with the last one the GPU is detached
/// and the devices bound to it are freed. Returns the number of devices freed.
///
/// # Safety
/// As for `nv_rs_rmapi_gpu_open`.
#[no_mangle]
pub unsafe extern "C" fn nv_rs_rmapi_gpu_release(node: *mut Node, minor: u32) -> i32 {
    if !valid(node) {
        return EINVAL;
    }
    (&mut *node).gpu_release_with(&mut KernelOs, minor) as i32
}

/// The NV status of `NV_ESC_REGISTER_FD` for a calling file and the file its descriptor
/// names (`target_control`: it is a control file of this driver).
#[no_mangle]
pub extern "C" fn nv_rs_rmapi_register_fd(
    caller_registered: bool,
    target_control: bool,
    target_registered: bool,
    same_file: bool,
) -> u32 {
    let caller = FileRole {
        registered: caller_registered,
        referenced: false,
    };
    let target = FileRole {
        registered: target_registered,
        referenced: false,
    };
    node::register_fd(&caller, target_control.then_some(&target), same_file).0
}
