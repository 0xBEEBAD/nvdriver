//! Userspace RM API of the original driver (580.178.04): escape routing, the resource
//! server's handle database, the client-level controls, and the device, subdevice,
//! BinaryApi and confidential-compute classes with their information controls, and the
//! address-space classes (`vaspace`).
//!
//! Every rule here was taken from the original's instructions. The oracle is
//! `tools/check_rmapi_binary.py`, which executes `_nv000800rm` (RmIoctl) and everything
//! beneath it under instruction emulation; `rmapi::oracle_tests` replays its record
//! (`target/rmapi/original-rmapi.txt`) against this module. Design, evidence classes and
//! the list of what is and is not implemented are in
//! `analysis/closed-driver-580/rmapi-implementation-notes.md`.
//!
//! No userspace pointer is dereferenced here: the OS adapter copies the escape block and
//! the parameter block in and out.
pub mod cache;
pub mod channel;
pub mod channel_image;
pub mod client;
pub mod control_table;
pub mod escape;
pub mod event;
pub mod gpu;
pub mod memory;
pub mod node;
pub mod providers;
pub mod server;
pub mod status;
pub mod system;
pub mod vaspace;

#[cfg(test)]
mod channel_oracle_tests;
#[cfg(test)]
mod channel_tests;
#[cfg(test)]
mod gpu_tests;
#[cfg(test)]
mod memory_tests;
#[cfg(test)]
mod oracle_tests;
#[cfg(test)]
mod replay_tests;
#[cfg(test)]
mod server_tests;
