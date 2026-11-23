//! Further verified GV100 stage bodies behind the engine set, on top of
//! `engine_bodies::FirstEngines`. Each is an existing function called
//! unchanged, or a constant leaf read at instruction level.
//!
//! | class | slot | original | Rust |
//! |---|---|---|---|
//! | OBJTMR | PreInitLocked | `_nv059666rm` | `timer_pre_init_locked`: 0 when OBJTMR+24e is clear |
//! | OBJTMR | InitUnlocked | `_nv059664rm` | `timer_init_unlocked`: one callee, its status |
//! | OBJTMR | Load | `_nv059665rm` | `timer::load::state_load` over the constructed (empty) event lists |
//! | OBJHSHUBMANAGER | InitLocked | `_nv035792rm` | constant 0 |
//! | VirtMemAllocator | PostLoad | `_nv026119rm` | constant 0 |
//! | OBJSEC2 | PostLoad | `_nv055934rm` | constant 0 |
//! | KernelFifo | Load | `_nv040425rm` (HAL +100) | constant 0 |
//! | OBJDPAUX | Load | `_nv026431rm` (HAL +328) | constant 0 |
//!
//! The five constants are `xor eax, eax; ret` (REA Ghidra listings,
//! evidence `ev_cb1798b4…`, `ev_d3b6afc7…`, `ev_efd37ea5…`, `ev_1f61d305…`,
//! `ev_771bea75…`). `_nv059665rm` reads OBJTMR+250 and +258 first and
//! returns 0 without a call when both are null (REA listing, evidence
//! `ev_7f701d46…`: `cmp qword [rsi+250], 0`, `mov rbx, [rsi+258]`, `jz` to
//! the `test rbx, rbx` that ends the walk).
//!
//! `_nv059666rm` (REA listing, evidence `ev_6218dec7…`) returns 0 at once
//! when byte OBJTMR+24e is zero, which it is on a GV100. With the byte set
//! it does what InitLocked does behind its own gate (busy word, the time
//! programming at OBJTMR+190 unless GPU+998 with GPU+69e4 = 4 or GPU+e01);
//! no oracle case reaches that branch, so it is answered with an outer
//! `Err`. `_nv059664rm` (evidence `ev_fb2533d4…`) is one call,
//! `_nv006684rm(OBJTMR+2520, OBJTMR, 0, OBJTMR, 0, _nv016382rm, 0)`, whose
//! result it returns: the creation of the timer's own event, a service of
//! the platform (`TimerServices`).
//!
//! OBJTMR Load is connected for that state only. With an event queued it
//! re-arms the alarm, enables the callback interrupt and restarts the OS
//! timers; the owner of those events (the scheduling callers and the OS
//! timer handles) is not behind the engine set, so a non-empty list is
//! answered with an outer `Err` like any other missing body. On a physical
//! first open an alarm is queued by then (transcript lines 139250-139259).
//!
//! Oracle: tools/check_gpu_engine_live_binary.py runs these eight and the
//! fifteen bodies of `engine_bodies` as original code inside the original
//! passes over the constructed GPU; `tests` replays every register access,
//! callee, state change and status against the Rust dispatcher.
use super::{
    bringup::ExecutedStatus,
    engine_bodies::{FirstEngines, Platform, Presence, OBJTMR},
    engine_construct::TimerLists,
    engine_set::{Bodies, Callback, Slot},
    timer::{interrupt::Kind, load},
};
use core::num::{NonZeroU32, NonZeroU64};
use nv_rs_abi::NvStatus;

pub const KERNEL_FIFO: u32 = 0xf3_e155;
pub const OBJDPAUX: u32 = 0xfd_2ab9;
pub const OBJHSHUBMANAGER: u32 = 0xbb_32b9;
pub const VIRT_MEM_ALLOCATOR: u32 = 0x89_9e48;
pub const OBJSEC2: u32 = 0x28_c408;

/// What the OBJTMR bodies of this module call.
pub trait TimerServices {
    /// `_nv006684rm(OBJTMR+2520, OBJTMR, 0, OBJTMR, 0, _nv016382rm, 0)`: the
    /// executed status.
    fn nv006684_event_2520(&mut self) -> Result<ExecutedStatus, NvStatus>;
}

/// `_nv059666rm` with OBJTMR+24e clear. The branch behind a set byte has no
/// oracle case and is not answered.
pub fn timer_pre_init_locked(timer_24e: bool) -> Result<ExecutedStatus, NvStatus> {
    if timer_24e {
        return Err(NvStatus::NOT_SUPPORTED);
    }
    Ok(ExecutedStatus::completed(NvStatus::OK))
}

/// `_nv059664rm`: the status of its one callee.
pub fn timer_init_unlocked<S: TimerServices>(services: &mut S) -> Result<ExecutedStatus, NvStatus> {
    services.nv006684_event_2520()
}

/// A token of a list that has no entry: it has no value.
#[derive(Clone, Copy, Debug)]
pub enum Never {}

/// OBJTMR with both event lists empty. Only the two head reads can be
/// reached; everything else would need an event.
struct EmptyTimerLists;

const NO_EVENT: NvStatus = NvStatus::NOT_SUPPORTED;

impl load::OsRelative for EmptyTimerLists {
    type Event = Never;
    type Gpu = Never;
    type Handle = Never;
    fn resolve_timer_gpu(&mut self) -> Result<Never, NvStatus> {
        Err(NO_EVENT)
    }
    fn os_handle(&mut self, event: &Never) -> Result<Option<Never>, NvStatus> {
        match *event {}
    }
    fn start_nano_timer(
        &mut self,
        gpu: &Never,
        _handle: &Never,
        _nanoseconds: NonZeroU64,
    ) -> Result<ExecutedStatus, NvStatus> {
        match *gpu {}
    }
    fn event_flags(&mut self, event: &Never) -> Result<u32, NvStatus> {
        match *event {}
    }
    fn set_event_flags(&mut self, event: &Never, _flags: u32) -> Result<(), NvStatus> {
        match *event {}
    }
    fn diagnostic(&mut self, _event: load::Diagnostic) -> Result<(), NvStatus> {
        Err(NO_EVENT)
    }
}

impl load::StateLoad for EmptyTimerLists {
    type Alarm = Never;
    fn os_active_head(&mut self) -> Result<Option<Never>, NvStatus> {
        Ok(None)
    }
    fn alarm_active_head(&mut self) -> Result<Option<Never>, NvStatus> {
        Ok(None)
    }
    fn callback_kind(&mut self) -> Result<Kind, NvStatus> {
        Err(NO_EVENT)
    }
    fn callback_pending(&mut self, _kind: Kind) -> Result<u32, NvStatus> {
        Err(NO_EVENT)
    }
    fn alarm_deadline_ns(&mut self, event: &Never) -> Result<u64, NvStatus> {
        match *event {}
    }
    fn rearm_alarm(&mut self, _deadline_ns: u64) -> Result<(), NvStatus> {
        Err(NO_EVENT)
    }
    fn enable_callback(&mut self, _kind: Kind) -> Result<ExecutedStatus, NvStatus> {
        Err(NO_EVENT)
    }
    fn monotonic_ns(&mut self) -> Result<u64, NvStatus> {
        Err(NO_EVENT)
    }
    fn set_os_start_ns(&mut self, event: &Never, _start_ns: u64) -> Result<(), NvStatus> {
        match *event {}
    }
    fn os_period_ns(&mut self, event: &Never) -> Result<u64, NvStatus> {
        match *event {}
    }
    fn next_os_event(&mut self, event: &Never) -> Result<Option<Never>, NvStatus> {
        match *event {}
    }
}

/// `_nv059665rm` for the lists as given. Queued events have no owner here.
pub fn timer_state_load(lists: &TimerLists, flags: u32) -> Result<ExecutedStatus, NvStatus> {
    if lists.alarm_250 || lists.os_258 {
        return Err(NvStatus::NOT_SUPPORTED);
    }
    match load::state_load(&mut EmptyTimerLists, flags, NonZeroU32::MIN) {
        Ok(_receipt) => Ok(ExecutedStatus::completed(NvStatus::OK)),
        Err(failure) => Err(match failure.reason {
            load::FailureReason::Unavailable(status) => status,
            load::FailureReason::SafetyLimit => NvStatus::NOT_SUPPORTED,
        }),
    }
}

/// `FirstEngines` and the bodies of this module.
pub struct MoreEngines<'a, P: Platform + Presence + TimerServices> {
    pub first: FirstEngines<'a, P>,
    pub timer_lists: &'a TimerLists,
}

impl<P: Platform + Presence + TimerServices> Bodies for MoreEngines<'_, P> {
    fn call(&mut self, callback: &Callback, flags: u32) -> Result<ExecutedStatus, NvStatus> {
        match (
            callback.descriptor >> 8,
            callback.slot,
            callback.binding.body,
        ) {
            (OBJTMR, Slot::PreInitLocked, 59666) => {
                let selection = self.first.platform.timer_selection()?;
                timer_pre_init_locked(selection.timer_24e)
            }
            (OBJTMR, Slot::InitUnlocked, 59664) => timer_init_unlocked(self.first.platform),
            (OBJTMR, Slot::Load, 59665) => timer_state_load(self.timer_lists, flags),
            (OBJHSHUBMANAGER, Slot::InitLocked, 35792)
            | (VIRT_MEM_ALLOCATOR, Slot::PostLoad, 26119)
            | (OBJSEC2, Slot::PostLoad, 55934)
            | (KERNEL_FIFO, Slot::Load, 40425)
            | (OBJDPAUX, Slot::Load, 26431) => Ok(ExecutedStatus::completed(NvStatus::OK)),
            _ => self.first.call(callback, flags),
        }
    }
    fn is_present(&mut self, callback: &Callback) -> Result<bool, NvStatus> {
        self.first.is_present(callback)
    }
    fn gpu_slot_128(&mut self, descriptor: u32) -> Result<bool, NvStatus> {
        self.first.gpu_slot_128(descriptor)
    }
}

/// The callbacks `MoreEngines` answers: (class id, slot, body symbol).
pub const CONNECTED: [(u32, Slot, u32); 23] = [
    (super::engine_bodies::OBJMC, Slot::PreInitUnlocked, 43631),
    (super::engine_bodies::OBJMC, Slot::InitUnlocked, 43629),
    (super::engine_bodies::OBJMC, Slot::InitLocked, 43628),
    (super::engine_bodies::OBJMC, Slot::Load, 43630),
    (super::engine_bodies::KERNEL_MC, Slot::InitLocked, 41564),
    (super::engine_bodies::KERNEL_MC, Slot::Load, 41565),
    (super::engine_bodies::INTR, Slot::PreInitLocked, 37777),
    (super::engine_bodies::INTR, Slot::InitUnlocked, 37773),
    (super::engine_bodies::INTR, Slot::InitLocked, 37772),
    (super::engine_bodies::INTR, Slot::Load, 37775),
    (OBJTMR, Slot::PreInitLocked, 59666),
    (OBJTMR, Slot::InitUnlocked, 59664),
    (OBJTMR, Slot::InitLocked, 59663),
    (OBJTMR, Slot::Load, 59665),
    (super::engine_bodies::OBJBUS, Slot::PreInitLocked, 18656),
    (super::engine_bodies::OBJBUS, Slot::InitLocked, 18653),
    (super::engine_bodies::OBJBUS, Slot::Load, 18654),
    (super::engine_bodies::OBJBUS, Slot::PostLoad, 18655),
    (OBJHSHUBMANAGER, Slot::InitLocked, 35792),
    (VIRT_MEM_ALLOCATOR, Slot::PostLoad, 26119),
    (OBJSEC2, Slot::PostLoad, 55934),
    (KERNEL_FIFO, Slot::Load, 40425),
    (OBJDPAUX, Slot::Load, 26431),
];

#[cfg(test)]
#[path = "engine_bodies_more_tests.rs"]
mod tests;
