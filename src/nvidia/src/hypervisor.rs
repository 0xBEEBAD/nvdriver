//! Hypervisor type used by the closed 580 x86-64 RM.

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[repr(u32)]
pub enum HypervisorType {
    Xen = 0,
    VMware = 1,
    HyperV = 2,
    Kvm = 3,
    Unknown = 4,
}

/// `MAX_VF_COUNT_PER_GPU` from 580.178.04 `common/inc/nv-hypervisor.h`.
pub const MAX_VF_COUNT_PER_GPU: usize = 64;

/// `VGPU_CMD_PROCESS_VF_INFO` from 580.178.04 `common/inc/nv-hypervisor.h`.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[repr(u32)]
pub enum VgpuCmdProcessVfInfo {
    SaveVfInfo = 0,
    RemoveVfPciInfo = 1,
    RemoveVfMdevInfo = 2,
    GetVfInfo = 3,
}

/// `VGPU_DEVICE_STATE` from 580.178.04 `common/inc/nv-hypervisor.h`.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[repr(u32)]
pub enum VgpuDeviceState {
    Unused = 0,
    Opened = 1,
    InUse = 2,
}

/// Exact 580.178.04 `vgpu_vfio_info` C-ABI layout (`nv-hypervisor.h`, 24 bytes).
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct VgpuVfioInfo {
    pub nv: usize,
    pub domain: u32,
    pub bus: u32,
    pub device: u32,
    pub return_status: u32,
}

/// Exact 580.178.04 `vgpu_vf_pci_info` C-ABI layout (`nv-hypervisor.h`, 12 bytes).
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct VgpuVfPciInfo {
    pub domain: u32,
    pub bus: u8,
    pub slot: u8,
    pub function: u8,
    pub is_nvidia_attached: u8,
    pub is_mdev_attached: u8,
}

const _: () = {
    assert!(core::mem::size_of::<VgpuVfioInfo>() == 24);
    assert!(core::mem::offset_of!(VgpuVfioInfo, domain) == 8);
    assert!(core::mem::offset_of!(VgpuVfioInfo, return_status) == 20);
    assert!(core::mem::size_of::<VgpuVfPciInfo>() == 12);
    assert!(core::mem::offset_of!(VgpuVfPciInfo, is_nvidia_attached) == 7);
    assert!(core::mem::offset_of!(VgpuVfPciInfo, is_mdev_attached) == 8);
};

/// Initial type detection in _nv036615rm. The highest recognized leaf takes
/// precedence when a hypervisor exposes more than one vendor interface.
pub fn detect_x86(vgx_build: bool, mut signature: impl FnMut(u32) -> [u8; 12]) -> HypervisorType {
    if vgx_build {
        return HypervisorType::Unknown;
    }
    let mut detected = HypervisorType::Unknown;
    for leaf in (0x4000_0000..0x4000_1000).step_by(0x100) {
        detected = match &signature(leaf) {
            b"XenVMMXenVMM" => HypervisorType::Xen,
            b"VMwareVMware" => HypervisorType::VMware,
            b"Microsoft Hv" => HypervisorType::HyperV,
            b"KVMKVMKVM\0\0\0" => HypervisorType::Kvm,
            _ => continue,
        };
    }
    detected
}

/// Read the x86-64 CPU signatures at module startup, before PCI registration.
/// Only the initial RM type field is recovered here.
#[cfg(target_arch = "x86_64")]
pub fn detect_current_x86(vgx_build: bool) -> HypervisorType {
    detect_x86(vgx_build, |leaf| {
        let registers = core::arch::x86_64::__cpuid_count(leaf, 0);
        let mut signature = [0; 12];
        signature[..4].copy_from_slice(&registers.ebx.to_le_bytes());
        signature[4..8].copy_from_slice(&registers.ecx.to_le_bytes());
        signature[8..].copy_from_slice(&registers.edx.to_le_bytes());
        signature
    })
}

#[cfg(test)]
mod tests {
    use super::{detect_x86, HypervisorType};

    #[test]
    fn scans_every_slot_and_matches_only_original_signatures() {
        for (signature, expected) in [
            (*b"XenVMMXenVMM", HypervisorType::Xen),
            (*b"VMwareVMware", HypervisorType::VMware),
            (*b"Microsoft Hv", HypervisorType::HyperV),
            (*b"KVMKVMKVM\0\0\0", HypervisorType::Kvm),
            (*b"KVMKVMKVMxxx", HypervisorType::Unknown),
        ] {
            let mut next = 0x4000_0000;
            let result = detect_x86(false, |leaf| {
                assert_eq!(leaf, next);
                next += 0x100;
                if leaf == 0x4000_0f00 {
                    signature
                } else {
                    [0; 12]
                }
            });
            assert_eq!(next, 0x4000_1000);
            assert_eq!(result, expected);
        }
    }

    #[test]
    fn highest_recognized_leaf_wins_and_vgx_leaves_type_at_default() {
        assert_eq!(
            detect_x86(false, |leaf| match leaf {
                0x4000_0000 => *b"Microsoft Hv",
                0x4000_0100 => *b"XenVMMXenVMM",
                _ => [0; 12],
            }),
            HypervisorType::Xen
        );
        assert_eq!(
            detect_x86(true, |_| panic!("VGX must skip CPUID")),
            HypervisorType::Unknown
        );
    }
}
