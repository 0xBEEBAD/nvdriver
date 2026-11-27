//! Robust Channel (RC) Xid error taxonomy and channel/engine recovery state machine
//! matching NVIDIA 580.178.04 (`KernelRc` / `krcErrorSetNotifier` / FIFO+GR recovery).
//!
//! Covers fault classification (MMU fault, PBDMA error, PGRAPH exception, NVLink,
//! ECC contained/uncontained) and deterministic channel isolation order:
//! disable channel -> preempt TSG/runlist -> cancel stalled faults -> record Xid
//! notifier -> re-enable runlist scheduling.

/// Standard NVIDIA Xid / `ROBUST_CHANNEL_*` error codes verified in 580.178.04
/// (`_nv036978rm`, `_nv037111rm`, `_nv041422rm`).
pub mod xid {
    pub const FIFO_METHOD_ERROR: u32 = 1;
    pub const FIFO_SW_METHOD_ERROR: u32 = 2;
    pub const GR_EXCEPTION: u32 = 13;
    pub const FIFO_MMU_FAULT: u32 = 31;
    pub const PBDMA_ERROR: u32 = 32;
    pub const RESET_CHANNEL_VERIF_ERROR: u32 = 43;
    pub const PREEMPTIVE_REMOVAL: u32 = 45;
    pub const DOUBLE_BIT_ECC: u32 = 48;
    /// `_nv036978rm`: `0x3f` ("Row Remapper: New row ... marked for remapping, reset gpu to activate.")
    pub const ROW_REMAPPER_EVENT: u32 = 63;
    /// `_nv037111rm`: `0x40` ("Row Remapper Error: Unable to remap row - No available reserved rows.")
    pub const ROW_REMAPPER_FAILURE: u32 = 64;
    pub const GR_CLASS_ERROR: u32 = 69;
    pub const NVLINK_ERROR: u32 = 74;
    pub const GPU_FALLEN_OFF_BUS: u32 = 79;
    pub const HIGH_SINGLE_BIT_ECC: u32 = 92;
    /// `_nv041422rm`: `0x5e` (Contained ECC / GSP-RISCV fatal containment error).
    pub const CONTAINED_ERROR: u32 = 94;
    pub const UNCONTAINED_ERROR: u32 = 95;
}

/// Decodes `NV2080_CTRL_CMD_RC_GET_WATCHDOG_INFO` (`0x20802209`, `_nv058615rm`) status flags
/// from `KernelRc + 0x148` (`bit 0 = initialized`, `bit 1 = disabled`) and GPU active state.
pub const fn rc_watchdog_status(krc_flags: u32, gpu_active: bool) -> u32 {
    let mut out = 0u32;
    if (krc_flags & 1) != 0 {
        out |= 4; // INITIALIZED
    }
    if (krc_flags & 2) != 0 {
        out |= 1; // DISABLED
    }
    if (krc_flags & 3) == 1 && gpu_active {
        out |= 2; // RUNNING
    }
    out
}

/// Watchdog state-transition operations accepted by `_nv042163rm` (`param_3 = 10..=14`).
pub mod watchdog_op {
    pub const ENABLE: u32 = 10;
    pub const DISABLE: u32 = 11;
    pub const RELEASE: u32 = 12;
    pub const RESET: u32 = 13;
    pub const SOFT_DISABLE: u32 = 14;
}

/// Per-subdevice RC watchdog request state (`subdev + 0x689..0x68b` in `_nv042163rm`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct RcWatchdogClientState {
    pub enable: u8,
    pub disable: u8,
    pub soft_disable: u8,
}

/// Exact `_nv042163rm` (`KernelRc` watchdog refcount & `flags` state machine).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct RcWatchdogState {
    pub enable_count: i32,
    pub disable_count: i32,
    pub soft_disable_count: i32,
    /// `KernelRc + 0x148`: bit 0 = INITIALIZED, bit 1 = DISABLED.
    pub flags: u32,
}

impl RcWatchdogState {
    /// Applies `_nv042163rm` watchdog state transition `op` (`10..=14`) for `client`.
    /// Returns `Err(0x1f)` (`NV_ERR_INVALID_ARGUMENT`) for out-of-range `op`,
    /// `Err(0x63)` (`NV_ERR_STATE_IN_USE`) for conflicting enable/disable requests.
    pub fn change_state(&mut self, client: &mut RcWatchdogClientState, op: u32) -> Result<(), u32> {
        let idx = op.wrapping_sub(10);
        if idx > 4 {
            return Err(0x1f);
        }
        // Lookup tables at nv-kernel.o_binary 0x5e6dd82 / 0x5e6dd7d / 0x5e6dd78
        const B_ENABLE: [u8; 5] = [1, 0, 0, 0, 0];
        const B_DISABLE: [u8; 5] = [0, 1, 0, 0, 0];
        const B_SOFT_DISABLE: [u8; 5] = [0, 0, 0, 0, 1];
        let b_en = B_ENABLE[idx as usize];
        let b_dis = B_DISABLE[idx as usize];
        let b_soft = B_SOFT_DISABLE[idx as usize];

        let prev_en = self.enable_count;
        let prev_dis = self.disable_count;
        let prev_soft = self.soft_disable_count;

        if (prev_dis != 0 && b_en != 0) || (b_dis != 0 && prev_en != 0) {
            return Err(0x63); // NV_ERR_STATE_IN_USE
        }

        if client.enable == 0 && (b_en & 1) != 0 {
            self.enable_count += 1;
        } else if client.enable != 0 && (b_en & 1) == 0 {
            self.enable_count -= 1;
        }

        if client.disable == 0 && (b_dis & 1) != 0 {
            self.disable_count += 1;
        } else if client.disable != 0 && (b_dis & 1) == 0 {
            self.disable_count -= 1;
        }

        if client.soft_disable == 0 && (b_soft & 1) != 0 {
            self.soft_disable_count += 1;
        } else if client.soft_disable != 0 && (b_soft & 1) == 0 {
            self.soft_disable_count -= 1;
        }

        client.enable = b_en;
        client.disable = b_dis;
        client.soft_disable = b_soft;

        if self.enable_count == 1 && prev_en == 0 && self.disable_count == 0 {
            self.flags &= !2;
            return Ok(());
        }
        if self.disable_count == 1 && prev_dis == 0 && self.enable_count == 0 {
            self.flags |= 2;
            return Ok(());
        }
        if self.enable_count != 0 || self.disable_count != 0 {
            return Ok(());
        }
        if prev_en < 1 && prev_soft != 0 {
            return Ok(());
        }
        if self.soft_disable_count < 1 {
            return Ok(());
        }
        self.flags |= 2;
        Ok(())
    }
}

/// Scope of recovery required for an observed hardware error.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RecoveryScope {
    /// Isolate and reset only the faulting channel / TSG.
    ChannelReset,
    /// Reset the owning engine (e.g. PGRAPH/CE) and all channels bound to it.
    EngineReset,
    /// GPU-wide containment / full-chip reset required (uncontained ECC or bus loss).
    GpuResetRequired,
}

/// Classifies an Xid error into its 580.178.04 recovery scope.
pub const fn recovery_scope(xid_code: u32) -> RecoveryScope {
    match xid_code {
        xid::FIFO_METHOD_ERROR
        | xid::FIFO_SW_METHOD_ERROR
        | xid::GR_EXCEPTION
        | xid::FIFO_MMU_FAULT
        | xid::PBDMA_ERROR
        | xid::RESET_CHANNEL_VERIF_ERROR
        | xid::PREEMPTIVE_REMOVAL
        | xid::GR_CLASS_ERROR
        | xid::CONTAINED_ERROR => RecoveryScope::ChannelReset,
        xid::NVLINK_ERROR => RecoveryScope::EngineReset,
        xid::DOUBLE_BIT_ECC
        | xid::GPU_FALLEN_OFF_BUS
        | xid::UNCONTAINED_ERROR
        | xid::ROW_REMAPPER_FAILURE => RecoveryScope::GpuResetRequired,
        _ => RecoveryScope::ChannelReset,
    }
}

/// Deterministic channel isolation and recovery progression for one faulting channel.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RecoveryPhase {
    Idle,
    ChannelDisabled,
    TsgPreempted,
    FaultsCancelled,
    NotifierWritten,
    Recovered,
    NeedsGpuReset,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ChannelRecovery {
    pub xid_code: u32,
    pub channel_id: u32,
    pub tsg_id: u32,
    pub scope: RecoveryScope,
    pub phase: RecoveryPhase,
}

impl ChannelRecovery {
    pub const fn begin(xid_code: u32, channel_id: u32, tsg_id: u32) -> Self {
        let scope = recovery_scope(xid_code);
        let phase = match scope {
            RecoveryScope::GpuResetRequired => RecoveryPhase::NeedsGpuReset,
            RecoveryScope::ChannelReset | RecoveryScope::EngineReset => RecoveryPhase::Idle,
        };
        Self {
            xid_code,
            channel_id,
            tsg_id,
            scope,
            phase,
        }
    }

    /// Advances the channel recovery state machine one deterministic step.
    pub fn advance(&mut self) -> RecoveryPhase {
        self.phase = match self.phase {
            RecoveryPhase::Idle => RecoveryPhase::ChannelDisabled,
            RecoveryPhase::ChannelDisabled => RecoveryPhase::TsgPreempted,
            RecoveryPhase::TsgPreempted => RecoveryPhase::FaultsCancelled,
            RecoveryPhase::FaultsCancelled => RecoveryPhase::NotifierWritten,
            RecoveryPhase::NotifierWritten => RecoveryPhase::Recovered,
            RecoveryPhase::Recovered => RecoveryPhase::Recovered,
            RecoveryPhase::NeedsGpuReset => RecoveryPhase::NeedsGpuReset,
        };
        self.phase
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mmu_fault_follows_channel_reset_sequence() {
        let mut r = ChannelRecovery::begin(xid::FIFO_MMU_FAULT, 12, 3);
        assert_eq!(r.scope, RecoveryScope::ChannelReset);
        assert_eq!(r.advance(), RecoveryPhase::ChannelDisabled);
        assert_eq!(r.advance(), RecoveryPhase::TsgPreempted);
        assert_eq!(r.advance(), RecoveryPhase::FaultsCancelled);
        assert_eq!(r.advance(), RecoveryPhase::NotifierWritten);
        assert_eq!(r.advance(), RecoveryPhase::Recovered);
    }

    #[test]
    fn uncontained_ecc_escalates_immediately_to_gpu_reset() {
        let mut r = ChannelRecovery::begin(xid::UNCONTAINED_ERROR, 0, 0);
        assert_eq!(xid::ROW_REMAPPER_EVENT, 63);
        assert_eq!(xid::ROW_REMAPPER_FAILURE, 64);
        assert_eq!(xid::CONTAINED_ERROR, 94);
        assert_eq!(xid::UNCONTAINED_ERROR, 95);
        assert_eq!(r.scope, RecoveryScope::GpuResetRequired);
        assert_eq!(r.phase, RecoveryPhase::NeedsGpuReset);
        assert_eq!(r.advance(), RecoveryPhase::NeedsGpuReset);
        assert_eq!(
            recovery_scope(xid::ROW_REMAPPER_FAILURE),
            RecoveryScope::GpuResetRequired
        );
    }

    #[test]
    fn rc_watchdog_status_matches_nv058615rm() {
        assert_eq!(rc_watchdog_status(0, false), 0);
        assert_eq!(rc_watchdog_status(1, false), 4);
        assert_eq!(rc_watchdog_status(1, true), 6);
        assert_eq!(rc_watchdog_status(2, true), 1);
        assert_eq!(rc_watchdog_status(3, true), 5);

        let mut st = RcWatchdogState {
            flags: 3, // INITIALIZED | DISABLED
            ..Default::default()
        };
        let mut c1 = RcWatchdogClientState::default();
        let mut c2 = RcWatchdogClientState::default();
        assert_eq!(st.change_state(&mut c1, 9), Err(0x1f));
        assert_eq!(st.change_state(&mut c1, 15), Err(0x1f));
        assert_eq!(st.change_state(&mut c1, watchdog_op::ENABLE), Ok(()));
        assert_eq!((st.enable_count, st.flags), (1, 1));
        assert_eq!(st.change_state(&mut c2, watchdog_op::DISABLE), Err(0x63));
        assert_eq!(st.change_state(&mut c1, watchdog_op::RELEASE), Ok(()));
        assert_eq!(st.enable_count, 0);
        assert_eq!(st.change_state(&mut c2, watchdog_op::DISABLE), Ok(()));
        assert_eq!((st.disable_count, st.flags), (1, 3));
        assert_eq!(st.change_state(&mut c1, watchdog_op::ENABLE), Err(0x63));
        assert_eq!(st.change_state(&mut c2, watchdog_op::RELEASE), Ok(()));
        st.flags = 1;
        assert_eq!(st.change_state(&mut c1, watchdog_op::SOFT_DISABLE), Ok(()));
        assert_eq!((st.soft_disable_count, st.flags), (1, 3));
    }
}
