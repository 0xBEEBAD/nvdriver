//! Multi-GPU P2P topology, NVLink/NVSwitch/C2C fabric routing, and
//! `UvmGpuP2PCapsParams` builder for NVIDIA 580.178.04 (Maxwell–Blackwell).
//!
//! Matches `NV0000_MAX_GPUS = 32`, `UVM_LINK_TYPE`, and `UvmGpuP2PCapsParams`
//! verified against `/usr/src/nvidia-srv-580.178.04/common/inc/nv_uvm_types.h`.
use crate::gpu::chip_arch::ArchFamily;
use crate::gpu::nvlink::{NvlinkProfile, NvlinkVersion};
use crate::uvm::interface_abi::{UvmGpuP2PCapsParams, UvmLinkType};

pub const MAX_GPUS: usize = 32;
pub const MAX_PEER_IDS: usize = 8;
pub const INVALID_PEER_ID: u32 = u32::MAX;

/// Physical interconnect between two GPUs in a multi-GPU system.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PeerLink {
    pub link_type: UvmLinkType,
    pub peer_id_a_to_b: u32,
    pub peer_id_b_to_a: u32,
    pub egm_peer_id_a_to_b: u32,
    pub egm_peer_id_b_to_a: u32,
    pub optimal_write_ce_a: u32,
    pub optimal_write_ce_b: u32,
    pub total_line_rate_mbps: u32,
    pub bar1_dma_addr: [u64; 2],
    pub bar1_dma_size: [u64; 2],
}

impl PeerLink {
    pub const fn none() -> Self {
        Self {
            link_type: UvmLinkType::None,
            peer_id_a_to_b: INVALID_PEER_ID,
            peer_id_b_to_a: INVALID_PEER_ID,
            egm_peer_id_a_to_b: INVALID_PEER_ID,
            egm_peer_id_b_to_a: INVALID_PEER_ID,
            optimal_write_ce_a: 0,
            optimal_write_ce_b: 0,
            total_line_rate_mbps: 0,
            bar1_dma_addr: [0; 2],
            bar1_dma_size: [0; 2],
        }
    }

    /// Encodes this peer link into the exact 580.178.04 `UvmGpuP2PCapsParams` struct.
    pub const fn to_uvm_p2p_caps(&self) -> UvmGpuP2PCapsParams {
        UvmGpuP2PCapsParams {
            peer_ids: [self.peer_id_a_to_b, self.peer_id_b_to_a],
            egm_peer_ids: [self.egm_peer_id_a_to_b, self.egm_peer_id_b_to_a],
            p2p_link: self.link_type as u32,
            optimal_nvlink_write_ces: [self.optimal_write_ce_a, self.optimal_write_ce_b],
            total_link_line_rate_mbps: self.total_line_rate_mbps,
            bar1_dma_address: self.bar1_dma_addr,
            bar1_dma_size: self.bar1_dma_size,
        }
    }
}

/// Maps an architecture's NVLink generation to `UvmLinkType`.
pub const fn arch_nvlink_uvm_type(family: ArchFamily) -> UvmLinkType {
    match NvlinkProfile::for_family(family).version {
        NvlinkVersion::V1_0 => UvmLinkType::NvLink1,
        NvlinkVersion::V2_0 | NvlinkVersion::V2_2 => UvmLinkType::NvLink2,
        NvlinkVersion::V3_0 | NvlinkVersion::V3_1 => UvmLinkType::NvLink3,
        NvlinkVersion::V4_0 => UvmLinkType::NvLink4,
        NvlinkVersion::V5_0 => UvmLinkType::NvLink5,
        NvlinkVersion::None => UvmLinkType::Pcie,
    }
}

/// Computes unidirectional NVLink line rate in MB/s for `active_links` on `family`.
pub const fn nvlink_line_rate_mbps(family: ArchFamily, active_links: u32) -> u32 {
    let per_link_mbps: u32 = match NvlinkProfile::for_family(family).version {
        NvlinkVersion::V1_0 => 20_000, // Pascal NVLink 1.0: 20 GB/s
        NvlinkVersion::V2_0 | NvlinkVersion::V2_2 => 25_000, // Volta/Turing NVLink 2.0/2.2: 25 GB/s
        NvlinkVersion::V3_0 | NvlinkVersion::V3_1 => 25_000, // Ampere NVLink 3.0: 25 GB/s
        NvlinkVersion::V4_0 => 25_000, // Hopper NVLink 4.0: 25 GB/s
        NvlinkVersion::V5_0 => 50_000, // Blackwell NVLink 5.0: 50 GB/s
        NvlinkVersion::None => 0,
    };
    per_link_mbps.saturating_mul(active_links)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn gv100_sxm2_and_blackwell_p2p_caps_match_580_topology() {
        assert_eq!(
            arch_nvlink_uvm_type(ArchFamily::Volta),
            UvmLinkType::NvLink2
        );
        assert_eq!(nvlink_line_rate_mbps(ArchFamily::Volta, 6), 150_000);
        assert_eq!(
            arch_nvlink_uvm_type(ArchFamily::Blackwell1),
            UvmLinkType::NvLink5
        );
        assert_eq!(nvlink_line_rate_mbps(ArchFamily::Blackwell1, 18), 900_000);

        let link = PeerLink {
            link_type: UvmLinkType::NvLink2,
            peer_id_a_to_b: 0,
            peer_id_b_to_a: 1,
            egm_peer_id_a_to_b: INVALID_PEER_ID,
            egm_peer_id_b_to_a: INVALID_PEER_ID,
            optimal_write_ce_a: 2,
            optimal_write_ce_b: 3,
            total_line_rate_mbps: 50_000,
            bar1_dma_addr: [0; 2],
            bar1_dma_size: [0; 2],
        };
        let caps = link.to_uvm_p2p_caps();
        assert_eq!(caps.peer_ids, [0, 1]);
        assert_eq!(caps.p2p_link, UvmLinkType::NvLink2 as u32);
        assert_eq!(caps.total_link_line_rate_mbps, 50_000);
    }
}
