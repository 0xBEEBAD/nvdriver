//! User channels registered with UVM (580.178.04).
//!
//! Implemented and compared with the original (`tools/check_uvm_gpu_ops2_binary.py`,
//! cases `chan-*`): the two entry points that work on the retained state alone.
//!
//! | entry point | inner function | public name |
//! |---|---|---|
//! | `rm_gpu_ops_get_channel_resource_ptes` | `_nv046811rm` (-> `_nv046777rm`) | nvGpuOpsGetChannelResourcePtes |
//! | `rm_gpu_ops_release_channel` | `_nv046853rm` -> `_nv014215rm` | nvGpuOpsReleaseChannel |
//!
//! Not implemented: `retain_channel` (`_nv046857rm`), `bind_channel_resources`
//! (`_nv046776rm`) and `stop_channel` (`_nv046863rm`). They read a kernel channel object
//! (channel id, runlist, instance block, channel group, context share), which no Rust
//! component produces yet, and no fixture of them was built, so nothing here was compared
//! with the original for them. What they need is listed on `RetainedChannel` and in
//! `analysis/closed-driver-580/uvm.md` (slice 2).
use super::address_space::AddressSpace;
use super::device::Device;
use super::external_ptes::{build_ptes, Memory, MemorySpace, PteRequest, PteResult};
use super::gpu_ops::{Interface, RmApi, Unavailable};
use super::objects::{LockSet, Locks, Objects};
use super::status;
use nv_rs_abi::NvStatus;

/// UVM_GPU_CHANNEL_MAX_RESOURCES.
pub const MAX_RESOURCES: usize = 13;

/// `gpuRetainedChannel` (0xb8 bytes in the closed object) as far as these two entry
/// points use it. `retain_channel` fills it: the duplicates of the user's channel group
/// (+0xac) and context share (+0xb0) under the session's client, the retainer object of
/// class 0xc574 that pins channel id and instance memory (+0xb4), and one shadow memory
/// descriptor per context buffer the control `0x20801219` reported (+0x30.., count +0x9c).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RetainedChannel {
    pub tsg_duplicate: u32,
    pub context_share_duplicate: u32,
    pub retainer: u32,
    /// Names of the shadow descriptors (`resourceDescriptor` towards UVM).
    pub resources: [u64; MAX_RESOURCES],
    pub resource_count: u32,
}

/// `rm_gpu_ops_get_channel_resource_ptes` -> `_nv046811rm`: the PTEs of a context buffer
/// (a resource descriptor `retain_channel` returned) for the channel's VA space.
#[allow(clippy::too_many_arguments)]
pub fn get_channel_resource_ptes(
    objects: &mut impl Objects,
    memory: &mut impl Memory,
    locks: &mut impl Locks,
    device: &Device,
    space: &AddressSpace,
    descriptor: u64,
    offset: u64,
    size: u64,
    request: &PteRequest,
    out: &mut [u8],
) -> Result<Result<PteResult, NvStatus>, Unavailable> {
    if descriptor == 0 {
        return Ok(Err(status::INVALID_ARGUMENT));
    }
    if request.mapping_page_size != 0 {
        return Ok(Err(status::NOT_SUPPORTED));
    }
    let client = device.session.handle;
    let result = locks.acquire(LockSet::ReadAll, client)?;
    if result != status::OK {
        return Ok(Err(result));
    }
    let mut body = || {
        let gpu = match objects.gpu_of_device(client, device.handle)? {
            Ok(gpu) => gpu,
            Err(result) => return Ok(Err(result)),
        };
        let view = memory.descriptor(descriptor)?;
        // Only buffers of this GPU in system or video memory.
        if view.gpu_id != Some(gpu.gpu_id)
            || !matches!(view.space, MemorySpace::System | MemorySpace::Video)
        {
            return Ok(Err(status::NOT_SUPPORTED));
        }
        if let Err(result) = objects.va_space(client, device.handle, space.handle)? {
            return Ok(Err(result));
        }
        build_ptes(memory, &view, false, offset, size, request, out)
    };
    let result = body();
    locks.release()?;
    result
}

/// `rm_gpu_ops_release_channel` -> `_nv046853rm`: drops the shadow descriptors, then the
/// retainer, the context-share duplicate and the group duplicate, in that order. The
/// original returns nothing; when the locks cannot be taken it does nothing at all.
pub fn release_channel(
    api: &mut impl RmApi,
    memory: &mut impl Memory,
    locks: &mut impl Locks,
    device: &Device,
    channel: RetainedChannel,
) -> Result<(), Unavailable> {
    let client = device.session.handle;
    if locks.acquire(LockSet::ReadAll, client)? != status::OK {
        return Ok(());
    }
    api.interface(Interface::GpuLockInternal)?;
    let mut body = || {
        for descriptor in &channel.resources[..channel.resource_count as usize] {
            memory.release_descriptor(*descriptor)?;
        }
        for handle in [
            channel.retainer,
            channel.context_share_duplicate,
            channel.tsg_duplicate,
        ] {
            if handle != 0 {
                api.free(client, handle)?;
            }
        }
        Ok(())
    };
    let result = body();
    locks.release()?;
    result
}
