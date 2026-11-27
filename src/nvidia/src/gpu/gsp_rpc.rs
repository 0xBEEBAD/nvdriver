//! GSP-RM RPC message header (`_nv054965rm` / `_nv054967rm`) and message queue
//! element framing (`GSP_MSG_QUEUE_ELEMENT`) for Turing/Ampere/Ada/Hopper/Blackwell.
//!
//! Zero-allocation, `no_std`, bounds-checked wire encoding/decoding matching
//! `nv-kernel.o_binary` (580.178.04).
use nv_rs_abi::NvStatus;

/// `rpc_message_header_v` byte size (`0x20`).
pub const RPC_HEADER_BYTES: usize = 0x20;
/// `header_version` written by `_nv054965rm` (`3 << 24`).
pub const RPC_HEADER_VERSION: u32 = 0x0300_0000;
/// `signature` written by `_nv054965rm` (`"VRPC"` little-endian).
pub const RPC_SIGNATURE: u32 = 0x4350_5256;
/// Sentinel stored in `rpc_result` and `rpc_result_private` before dispatch.
pub const RPC_RESULT_SENTINEL: u32 = 0xffff_ffff;

/// `GSP_MSG_QUEUE_ELEMENT` header size (`0x30` bytes: 16B `authTagBuffer`, 16B `aadBuffer`,
/// 4B `checkSum`, 4B `seqNum`, 4B `elemCount`, 4B `reserved`; verified in `_nv000343rm`
/// and `_nv000342rm` `[A]`).
pub const MSG_ELEM_HEADER_BYTES: usize = 0x30;
/// Maximum `rpc_message_header_v.length` accepted by `_nv000343rm` / `_nv000342rm` (`0xffd0`,
/// so `MSG_ELEM_HEADER_BYTES + rpc.length <= 0x10000` = 64 KiB = 16 pages `[A]`).
pub const RPC_MAX_LENGTH: usize = 0xffd0;
/// GSP-RM queue element page stride (`4 KiB`).
pub const MSG_PAGE_BYTES: usize = 0x1000;
/// `NV_PGSP_QUEUE_HEAD(0)` BAR0 doorbell register (`_nv034199rm`/`_nv041429rm`, stride 8, count 8 `[A]`).
pub const NV_PGSP_QUEUE_HEAD_0: u32 = 0x0011_0c00;
/// `NV_PGSP_QUEUE_TAIL(0)` BAR0 command-queue tail register (`_nv034199rm`, stride 8, count 8 `[A]`).
pub const NV_PGSP_CMDQ_TAIL_0: u32 = 0x0011_0c04;
/// `NV_PGSP_MSGQ_HEAD(0)` BAR0 status-queue head register (`_nv034199rm`, stride 8, count 8 `[A]`).
pub const NV_PGSP_QUEUE_TAIL_0: u32 = 0x0011_0c80;
/// `NV_PGSP_MSGQ_TAIL(0)` BAR0 status-queue tail register (`_nv034199rm`, stride 8, count 8 `[A]`).
pub const NV_PGSP_MSGQ_TAIL_0: u32 = 0x0011_0c84;
/// Maximum GSP queue count verified in `_nv041429rm` (`queue_id < 8`).
pub const GSP_QUEUE_COUNT: u32 = 8;

/// Computes `NV_PGSP_QUEUE_HEAD(queue_id)` matching `_nv041429rm` (`0x110c00 + queue_id * 8`).
pub const fn cmdq_head_reg(queue_id: u32) -> Option<u32> {
    if queue_id < GSP_QUEUE_COUNT {
        Some(NV_PGSP_QUEUE_HEAD_0 + queue_id * 8)
    } else {
        None
    }
}

/// Computes `NV_PGSP_MSGQ_HEAD(queue_id)` matching `_nv034199rm` (`0x110c80 + queue_id * 8`).
pub const fn msgq_head_reg(queue_id: u32) -> Option<u32> {
    if queue_id < GSP_QUEUE_COUNT {
        Some(NV_PGSP_QUEUE_TAIL_0 + queue_id * 8)
    } else {
        None
    }
}

/// Exact 580.178.04 `NV_VGPU_MSG_FUNCTION_*` IDs extracted from `nv-kernel.o_binary`
/// `.rodata` string pointer table at `+0x4cf2be0` (`[A]`).
pub mod func {
    pub const NOP: u32 = 0x00;
    pub const ALLOC_ROOT: u32 = 0x02;
    pub const ALLOC_DEVICE: u32 = 0x03;
    pub const ALLOC_MEMORY: u32 = 0x04;
    pub const FREE: u32 = 0x0a;
    pub const DUP_OBJECT: u32 = 0x15;
    pub const UNLOADING_GUEST_DRIVER: u32 = 0x2f;
    pub const GET_GSP_STATIC_INFO: u32 = 0x41;
    pub const GSP_SET_SYSTEM_INFO: u32 = 0x48;
    pub const SET_REGISTRY: u32 = 0x49;
    pub const GSP_INIT_POST_OBJGPU: u32 = 0x4a;
    pub const GSP_RM_CONTROL: u32 = 0x4c;
    pub const GSP_RM_ALLOC: u32 = 0x67;
}

/// Exact 580.178.04 `NV_VGPU_MSG_EVENT_*` IDs (`FIRST_EVENT = 0x1000`, `.rodata+0x4cf3310` `[A]`).
pub mod event {
    pub const FIRST_EVENT: u32 = 0x1000;
    pub const GSP_INIT_DONE: u32 = 0x1001;
    pub const GSP_RUN_CPU_SEQUENCER: u32 = 0x1002;
    pub const POST_EVENT: u32 = 0x1003;
}

/// GSP-RM boot RPC phase progression (`GSP_SET_SYSTEM_INFO` -> `SET_REGISTRY` ->
/// `GSP_INIT_DONE` -> `GET_GSP_STATIC_INFO` -> `GSP_INIT_POST_OBJGPU` -> `Ready`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BootPhase {
    Reset,
    SystemInfoSent,
    RegistrySent,
    InitDoneReceived,
    StaticInfoReceived,
    Ready,
}

impl BootPhase {
    /// Returns the next outbound RPC function expected in this boot phase, if any.
    pub const fn next_outbound_rpc(self) -> Option<u32> {
        match self {
            Self::Reset => Some(func::GSP_SET_SYSTEM_INFO),
            Self::SystemInfoSent => Some(func::SET_REGISTRY),
            Self::RegistrySent => None, // waiting for GSP_INIT_DONE event
            Self::InitDoneReceived => Some(func::GET_GSP_STATIC_INFO),
            Self::StaticInfoReceived => Some(func::GSP_INIT_POST_OBJGPU),
            Self::Ready => None,
        }
    }

    /// Advances the boot phase after an outbound RPC completes or an inbound event arrives.
    pub const fn advance(self, msg_id: u32) -> Option<Self> {
        match (self, msg_id) {
            (Self::Reset, func::GSP_SET_SYSTEM_INFO) => Some(Self::SystemInfoSent),
            (Self::SystemInfoSent, func::SET_REGISTRY) => Some(Self::RegistrySent),
            (Self::RegistrySent, event::GSP_INIT_DONE) => Some(Self::InitDoneReceived),
            (Self::InitDoneReceived, func::GET_GSP_STATIC_INFO) => Some(Self::StaticInfoReceived),
            (Self::StaticInfoReceived, func::GSP_INIT_POST_OBJGPU) => Some(Self::Ready),
            _ => None,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Error {
    BufferTooSmall,
    BadVersion,
    BadSignature,
    BadLength,
    BadChecksum,
    QueueFull,
}

/// Exact 32-byte `rpc_message_header_v` initialized by `_nv054965rm` / `_nv054967rm`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RpcHeader {
    pub header_version: u32,
    pub signature: u32,
    pub length: u32,
    pub function: u32,
    pub rpc_result: u32,
    pub rpc_result_private: u32,
    pub sequence: u32,
    pub cpu_rm_gfid: u32,
}

impl RpcHeader {
    /// Constructs a new outbound RPC header matching `_nv054965rm`.
    pub const fn request(function: u32, payload_bytes: u32, sequence: u32, gfid: u32) -> Self {
        Self {
            header_version: RPC_HEADER_VERSION,
            signature: RPC_SIGNATURE,
            length: payload_bytes.saturating_add(RPC_HEADER_BYTES as u32),
            function,
            rpc_result: RPC_RESULT_SENTINEL,
            rpc_result_private: RPC_RESULT_SENTINEL,
            sequence,
            cpu_rm_gfid: gfid,
        }
    }

    pub fn encode(&self, out: &mut [u8]) -> Result<(), Error> {
        if out.len() < RPC_HEADER_BYTES {
            return Err(Error::BufferTooSmall);
        }
        out[0..4].copy_from_slice(&self.header_version.to_le_bytes());
        out[4..8].copy_from_slice(&self.signature.to_le_bytes());
        out[8..12].copy_from_slice(&self.length.to_le_bytes());
        out[12..16].copy_from_slice(&self.function.to_le_bytes());
        out[16..20].copy_from_slice(&self.rpc_result.to_le_bytes());
        out[20..24].copy_from_slice(&self.rpc_result_private.to_le_bytes());
        out[24..28].copy_from_slice(&self.sequence.to_le_bytes());
        out[28..32].copy_from_slice(&self.cpu_rm_gfid.to_le_bytes());
        Ok(())
    }

    pub fn decode(bytes: &[u8]) -> Result<Self, Error> {
        if bytes.len() < RPC_HEADER_BYTES {
            return Err(Error::BufferTooSmall);
        }
        let rd =
            |o: usize| u32::from_le_bytes([bytes[o], bytes[o + 1], bytes[o + 2], bytes[o + 3]]);
        let hdr = Self {
            header_version: rd(0),
            signature: rd(4),
            length: rd(8),
            function: rd(12),
            rpc_result: rd(16),
            rpc_result_private: rd(20),
            sequence: rd(24),
            cpu_rm_gfid: rd(28),
        };
        if hdr.header_version != RPC_HEADER_VERSION {
            return Err(Error::BadVersion);
        }
        if hdr.signature != RPC_SIGNATURE {
            return Err(Error::BadSignature);
        }
        if (hdr.length as usize) < RPC_HEADER_BYTES {
            return Err(Error::BadLength);
        }
        Ok(hdr)
    }

    pub const fn status(&self) -> NvStatus {
        NvStatus(self.rpc_result)
    }
}

/// Computes the 32-bit folded 64-bit XOR checksum used by `GSP_MSG_QUEUE_ELEMENT`.
pub fn message_checksum(bytes: &[u8]) -> u32 {
    let mut acc = 0u64;
    let (chunks, rem) = bytes.as_chunks::<8>();
    for chunk in chunks {
        acc ^= u64::from_le_bytes(*chunk);
    }
    if !rem.is_empty() {
        let mut tail = 0u64;
        for (i, &b) in rem.iter().enumerate() {
            tail |= u64::from(b) << (i * 8);
        }
        acc ^= tail;
    }
    (acc as u32) ^ ((acc >> 32) as u32)
}

/// Writes a `GSP_MSG_QUEUE_ELEMENT` header (`0x30` bytes) + `RpcHeader` (`0x20` bytes) + `payload`
/// into `frame`, returning the total byte length (`0x30 + 0x20 + payload.len()`) and element count.
///
/// Exact layout and 64-bit XOR-fold checksum match `_nv000343rm` (`GspMsgQueueSendCommand` `[A]`).
pub fn pack_message(
    frame: &mut [u8],
    seq_num: u32,
    rpc: &RpcHeader,
    payload: &[u8],
) -> Result<(usize, u32), Error> {
    let rpc_len = rpc.length as usize;
    if !(RPC_HEADER_BYTES..=RPC_MAX_LENGTH).contains(&rpc_len) {
        return Err(Error::BadLength);
    }
    let total = MSG_ELEM_HEADER_BYTES
        .checked_add(RPC_HEADER_BYTES)
        .and_then(|n| n.checked_add(payload.len()))
        .ok_or(Error::BadLength)?;
    if frame.len() < total || rpc_len != RPC_HEADER_BYTES + payload.len() {
        return Err(Error::BufferTooSmall);
    }
    for b in &mut frame[..MSG_ELEM_HEADER_BYTES] {
        *b = core::hint::black_box(0);
    }
    let elem_count = total.div_ceil(MSG_PAGE_BYTES) as u32;
    // Offset +0x24 = seq_num, +0x28 = elem_count; +0x20 = checksum (filled after RPC+payload).
    frame[0x24..0x28].copy_from_slice(&seq_num.to_le_bytes());
    frame[0x28..0x2c].copy_from_slice(&elem_count.to_le_bytes());
    rpc.encode(&mut frame[MSG_ELEM_HEADER_BYTES..MSG_ELEM_HEADER_BYTES + RPC_HEADER_BYTES])?;
    for (dst, &src) in frame[MSG_ELEM_HEADER_BYTES + RPC_HEADER_BYTES..total]
        .iter_mut()
        .zip(payload.iter())
    {
        *dst = core::hint::black_box(src);
    }
    // `_nv000343rm` zero-pads any trailing non-8-byte tail and XOR-folds from +0x00..total.
    let aligned_total = (total + 7) & !7;
    if frame.len() >= aligned_total {
        for b in &mut frame[total..aligned_total] {
            *b = core::hint::black_box(0);
        }
    }
    let csum = message_checksum(&frame[0..total]);
    frame[0x20..0x24].copy_from_slice(&csum.to_le_bytes());
    Ok((total, elem_count))
}

/// Verifies checksum and decodes a `GSP_MSG_QUEUE_ELEMENT` frame into `(seq_num, RpcHeader, payload)`.
///
/// Exact validation order and checksum range match `_nv000342rm` (`GspMsgQueueReceiveStatusMessage` `[A]`).
pub fn unpack_message(frame: &[u8]) -> Result<(u32, RpcHeader, &[u8]), Error> {
    if frame.len() < MSG_ELEM_HEADER_BYTES + RPC_HEADER_BYTES {
        return Err(Error::BufferTooSmall);
    }
    let rpc = RpcHeader::decode(&frame[MSG_ELEM_HEADER_BYTES..])?;
    let rpc_len = rpc.length as usize;
    if !(RPC_HEADER_BYTES..=RPC_MAX_LENGTH).contains(&rpc_len) {
        return Err(Error::BadLength);
    }
    let total = MSG_ELEM_HEADER_BYTES
        .checked_add(rpc_len)
        .ok_or(Error::BadLength)?;
    if total > frame.len() {
        return Err(Error::BadLength);
    }
    // XORing the entire region from +0x00..total including the stored checksum must yield 0.
    if message_checksum(&frame[0..total]) != 0 {
        return Err(Error::BadChecksum);
    }
    let seq_num = u32::from_le_bytes([frame[0x24], frame[0x25], frame[0x26], frame[0x27]]);
    Ok((
        seq_num,
        rpc,
        &frame[MSG_ELEM_HEADER_BYTES + RPC_HEADER_BYTES..total],
    ))
}

/// Ring-buffer page arithmetic for one GSP-RM command or status queue.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct QueueRing {
    pub pages: u32,
    pub read_ptr: u32,
    pub write_ptr: u32,
}

impl QueueRing {
    pub const fn new(pages: u32) -> Self {
        Self {
            pages,
            read_ptr: 0,
            write_ptr: 0,
        }
    }

    /// Number of free 4 KiB pages available (one sentinel page reserved so full != empty).
    pub const fn free_pages(&self) -> u32 {
        if self.pages <= 1 {
            return 0;
        }
        let used = (self.write_ptr.wrapping_add(self.pages) - self.read_ptr) % self.pages;
        self.pages - 1 - used
    }

    /// Advances `write_ptr` by `elem_pages` if space is available, returning the start page index.
    pub fn reserve(&mut self, elem_pages: u32) -> Result<u32, Error> {
        if elem_pages == 0 || elem_pages > self.free_pages() {
            return Err(Error::QueueFull);
        }
        let start = self.write_ptr;
        self.write_ptr = (self.write_ptr + elem_pages) % self.pages;
        Ok(start)
    }

    /// Advances `read_ptr` by `elem_pages` after consuming a message.
    pub fn consume(&mut self, elem_pages: u32) {
        if self.pages != 0 {
            self.read_ptr = (self.read_ptr + elem_pages) % self.pages;
        }
    }
}

/// Fixed header byte size of `GSP_RM_CONTROL` (`func::GSP_RM_CONTROL = 0x4c`, `_nv054869rm`).
pub const RM_CONTROL_HEADER_BYTES: usize = 0x28;
/// Fixed header byte size of `GSP_RM_ALLOC` (`func::GSP_RM_ALLOC = 0x67`, `_nv054866rm`).
pub const RM_ALLOC_HEADER_BYTES: usize = 0x20;
/// Fixed payload byte size of `FREE` (`func::FREE = 0x0a`, `_nv054889rm`).
pub const FREE_PAYLOAD_BYTES: usize = 0x10;
/// Fixed payload byte size of `DUP_OBJECT` (`func::DUP_OBJECT = 0x15`, `_nv054887rm`).
pub const DUP_OBJECT_PAYLOAD_BYTES: usize = 0x1c;

/// Exact 40-byte `rpc_gsp_rm_control_v03_00` header (`_nv054869rm` `[A]`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RmControlHeader {
    pub client: u32,      // +0x00 (RPC +0x20)
    pub object: u32,      // +0x04 (RPC +0x24)
    pub cmd: u32,         // +0x08 (RPC +0x28)
    pub status: u32,      // +0x0c (RPC +0x2c)
    pub params_size: u32, // +0x10 (RPC +0x30)
}

impl RmControlHeader {
    pub fn encode(&self, params: &[u8], out: &mut [u8]) -> Result<usize, Error> {
        let total = RM_CONTROL_HEADER_BYTES
            .checked_add(params.len())
            .ok_or(Error::BadLength)?;
        if out.len() < total || self.params_size as usize != params.len() {
            return Err(Error::BufferTooSmall);
        }
        for b in &mut out[..RM_CONTROL_HEADER_BYTES] {
            *b = core::hint::black_box(0);
        }
        out[0x00..0x04].copy_from_slice(&self.client.to_le_bytes());
        out[0x04..0x08].copy_from_slice(&self.object.to_le_bytes());
        out[0x08..0x0c].copy_from_slice(&self.cmd.to_le_bytes());
        out[0x0c..0x10].copy_from_slice(&self.status.to_le_bytes());
        out[0x10..0x14].copy_from_slice(&self.params_size.to_le_bytes());
        out[RM_CONTROL_HEADER_BYTES..total].copy_from_slice(params);
        Ok(total)
    }

    pub fn decode(bytes: &[u8]) -> Result<(Self, &[u8]), Error> {
        if bytes.len() < RM_CONTROL_HEADER_BYTES {
            return Err(Error::BufferTooSmall);
        }
        let rd =
            |o: usize| u32::from_le_bytes([bytes[o], bytes[o + 1], bytes[o + 2], bytes[o + 3]]);
        let hdr = Self {
            client: rd(0x00),
            object: rd(0x04),
            cmd: rd(0x08),
            status: rd(0x0c),
            params_size: rd(0x10),
        };
        let total = RM_CONTROL_HEADER_BYTES
            .checked_add(hdr.params_size as usize)
            .ok_or(Error::BadLength)?;
        if total > bytes.len() {
            return Err(Error::BadLength);
        }
        Ok((hdr, &bytes[RM_CONTROL_HEADER_BYTES..total]))
    }
}

/// Exact 32-byte `rpc_gsp_rm_alloc_v03_00` header (`_nv054866rm` `[A]`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RmAllocHeader {
    pub client: u32,      // +0x00 (RPC +0x20)
    pub parent: u32,      // +0x04 (RPC +0x24)
    pub object: u32,      // +0x08 (RPC +0x28)
    pub class: u32,       // +0x0c (RPC +0x2c)
    pub status: u32,      // +0x10 (RPC +0x30)
    pub params_size: u32, // +0x14 (RPC +0x34)
}

impl RmAllocHeader {
    pub fn encode(&self, params: &[u8], out: &mut [u8]) -> Result<usize, Error> {
        let total = RM_ALLOC_HEADER_BYTES
            .checked_add(params.len())
            .ok_or(Error::BadLength)?;
        if out.len() < total || self.params_size as usize != params.len() {
            return Err(Error::BufferTooSmall);
        }
        for b in &mut out[..RM_ALLOC_HEADER_BYTES] {
            *b = core::hint::black_box(0);
        }
        out[0x00..0x04].copy_from_slice(&self.client.to_le_bytes());
        out[0x04..0x08].copy_from_slice(&self.parent.to_le_bytes());
        out[0x08..0x0c].copy_from_slice(&self.object.to_le_bytes());
        out[0x0c..0x10].copy_from_slice(&self.class.to_le_bytes());
        out[0x10..0x14].copy_from_slice(&self.status.to_le_bytes());
        out[0x14..0x18].copy_from_slice(&self.params_size.to_le_bytes());
        out[RM_ALLOC_HEADER_BYTES..total].copy_from_slice(params);
        Ok(total)
    }

    pub fn decode(bytes: &[u8]) -> Result<(Self, &[u8]), Error> {
        if bytes.len() < RM_ALLOC_HEADER_BYTES {
            return Err(Error::BufferTooSmall);
        }
        let rd =
            |o: usize| u32::from_le_bytes([bytes[o], bytes[o + 1], bytes[o + 2], bytes[o + 3]]);
        let hdr = Self {
            client: rd(0x00),
            parent: rd(0x04),
            object: rd(0x08),
            class: rd(0x0c),
            status: rd(0x10),
            params_size: rd(0x14),
        };
        let total = RM_ALLOC_HEADER_BYTES
            .checked_add(hdr.params_size as usize)
            .ok_or(Error::BadLength)?;
        if total > bytes.len() {
            return Err(Error::BadLength);
        }
        Ok((hdr, &bytes[RM_ALLOC_HEADER_BYTES..total]))
    }
}

/// Exact 16-byte `FREE` payload (`_nv054889rm` `[A]`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FreePayload {
    pub client: u32, // +0x00
    pub parent: u32, // +0x04 (always 0 in _nv054889rm)
    pub object: u32, // +0x08
    pub status: u32, // +0x0c
}

impl FreePayload {
    pub fn encode(&self, out: &mut [u8]) -> Result<usize, Error> {
        if out.len() < FREE_PAYLOAD_BYTES {
            return Err(Error::BufferTooSmall);
        }
        out[0x00..0x04].copy_from_slice(&self.client.to_le_bytes());
        out[0x04..0x08].copy_from_slice(&self.parent.to_le_bytes());
        out[0x08..0x0c].copy_from_slice(&self.object.to_le_bytes());
        out[0x0c..0x10].copy_from_slice(&self.status.to_le_bytes());
        Ok(FREE_PAYLOAD_BYTES)
    }
}

/// Exact 28-byte `DUP_OBJECT` payload (`_nv054887rm` `[A]`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DupObjectPayload {
    pub client: u32,     // +0x00
    pub parent: u32,     // +0x04
    pub object: u32,     // +0x08
    pub client_src: u32, // +0x0c
    pub object_src: u32, // +0x10
    pub flags: u32,      // +0x14
    pub status: u32,     // +0x18
}

impl DupObjectPayload {
    pub fn encode(&self, out: &mut [u8]) -> Result<usize, Error> {
        if out.len() < DUP_OBJECT_PAYLOAD_BYTES {
            return Err(Error::BufferTooSmall);
        }
        out[0x00..0x04].copy_from_slice(&self.client.to_le_bytes());
        out[0x04..0x08].copy_from_slice(&self.parent.to_le_bytes());
        out[0x08..0x0c].copy_from_slice(&self.object.to_le_bytes());
        out[0x0c..0x10].copy_from_slice(&self.client_src.to_le_bytes());
        out[0x10..0x14].copy_from_slice(&self.object_src.to_le_bytes());
        out[0x14..0x18].copy_from_slice(&self.flags.to_le_bytes());
        out[0x18..0x1c].copy_from_slice(&self.status.to_le_bytes());
        Ok(DUP_OBJECT_PAYLOAD_BYTES)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rpc_header_matches_nv054965rm_layout() {
        let hdr = RpcHeader::request(0xcc, 0x40, 7, 0);
        let mut buf = [0u8; RPC_HEADER_BYTES];
        hdr.encode(&mut buf).unwrap();
        assert_eq!(
            u32::from_le_bytes(buf[0..4].try_into().unwrap()),
            0x0300_0000
        );
        assert_eq!(
            u32::from_le_bytes(buf[4..8].try_into().unwrap()),
            0x4350_5256
        );
        assert_eq!(u32::from_le_bytes(buf[8..12].try_into().unwrap()), 0x60);
        assert_eq!(u32::from_le_bytes(buf[12..16].try_into().unwrap()), 0xcc);
        assert_eq!(
            u32::from_le_bytes(buf[16..20].try_into().unwrap()),
            0xffff_ffff
        );
        assert_eq!(
            u32::from_le_bytes(buf[20..24].try_into().unwrap()),
            0xffff_ffff
        );
        assert_eq!(RpcHeader::decode(&buf).unwrap(), hdr);
    }

    #[test]
    fn pack_and_unpack_roundtrip_and_checksum_detects_corruption() {
        let payload = [0x11, 0x22, 0x33, 0x44, 0x55, 0x66, 0x77, 0x88, 0x99];
        let rpc = RpcHeader::request(0x16, payload.len() as u32, 42, 0);
        let mut frame = [0u8; 256];
        let (total, elems) = pack_message(&mut frame, 9, &rpc, &payload).unwrap();
        assert_eq!(
            total,
            MSG_ELEM_HEADER_BYTES + RPC_HEADER_BYTES + payload.len()
        );
        assert_eq!(elems, 1);

        let (seq, decoded, body) = unpack_message(&frame[..total]).unwrap();
        assert_eq!(seq, 9);
        assert_eq!(decoded, rpc);
        assert_eq!(body, &payload);

        // Corrupt 1 bit in payload -> BadChecksum.
        frame[MSG_ELEM_HEADER_BYTES + RPC_HEADER_BYTES] ^= 1;
        assert_eq!(
            unpack_message(&frame[..total]).unwrap_err(),
            Error::BadChecksum
        );
        // Restore payload and corrupt 1 bit in authTagBuffer (+0x00) -> BadChecksum (`_nv000342rm` XORs from +0x00).
        frame[MSG_ELEM_HEADER_BYTES + RPC_HEADER_BYTES] ^= 1;
        frame[0] ^= 1;
        assert_eq!(
            unpack_message(&frame[..total]).unwrap_err(),
            Error::BadChecksum
        );
        assert_eq!(MSG_ELEM_HEADER_BYTES, 0x30);
        // Oversized RPC (> 0xffd0) rejected matching `_nv000343rm`.
        let big_rpc = RpcHeader::request(0x16, RPC_MAX_LENGTH as u32, 1, 0);
        assert_eq!(
            pack_message(&mut frame, 1, &big_rpc, &[]).unwrap_err(),
            Error::BadLength
        );
    }

    #[test]
    fn queue_ring_wraparound_and_full_detection() {
        let mut q = QueueRing::new(8);
        assert_eq!(q.free_pages(), 7);
        assert_eq!(q.reserve(5).unwrap(), 0);
        assert_eq!(q.free_pages(), 2);
        assert_eq!(q.reserve(3).unwrap_err(), Error::QueueFull);
        q.consume(4);
        assert_eq!(q.free_pages(), 6);
        assert_eq!(q.reserve(5).unwrap(), 5); // wraps past 8 to write_ptr = 2
        assert_eq!(q.write_ptr, 2);
        assert_eq!(q.free_pages(), 1);
    }

    #[test]
    fn gsp_boot_rpc_state_machine_follows_580_sequence() {
        let mut phase = BootPhase::Reset;
        assert_eq!(phase.next_outbound_rpc(), Some(func::GSP_SET_SYSTEM_INFO));
        phase = phase.advance(func::GSP_SET_SYSTEM_INFO).unwrap();
        assert_eq!(phase, BootPhase::SystemInfoSent);
        assert_eq!(phase.next_outbound_rpc(), Some(func::SET_REGISTRY));
        phase = phase.advance(func::SET_REGISTRY).unwrap();
        assert_eq!(phase, BootPhase::RegistrySent);
        assert_eq!(phase.next_outbound_rpc(), None);
        // Out-of-order RPC rejected
        assert_eq!(phase.advance(func::GSP_RM_CONTROL), None);
        // GSP_INIT_DONE event arrives
        phase = phase.advance(event::GSP_INIT_DONE).unwrap();
        assert_eq!(phase, BootPhase::InitDoneReceived);
        phase = phase.advance(func::GET_GSP_STATIC_INFO).unwrap();
        assert_eq!(phase, BootPhase::StaticInfoReceived);
        phase = phase.advance(func::GSP_INIT_POST_OBJGPU).unwrap();
        assert_eq!(phase, BootPhase::Ready);
        assert_eq!(phase.next_outbound_rpc(), None);
    }

    #[test]
    fn gsp_rm_control_and_alloc_payload_codecs_match_580_offsets() {
        let ctrl = RmControlHeader {
            client: 0xc1d0_0001,
            object: 0x0002_0001,
            cmd: 0x2080_1701,
            status: 0,
            params_size: 4,
        };
        let mut buf = [0u8; 64];
        let n = ctrl.encode(&[0xaa, 0xbb, 0xcc, 0xdd], &mut buf).unwrap();
        assert_eq!(n, RM_CONTROL_HEADER_BYTES + 4);
        let (dec, body) = RmControlHeader::decode(&buf[..n]).unwrap();
        assert_eq!(dec, ctrl);
        assert_eq!(body, &[0xaa, 0xbb, 0xcc, 0xdd]);

        let alloc = RmAllocHeader {
            client: 0xc1d0_0001,
            parent: 0x0001_0001,
            object: 0x0002_0001,
            class: 0x2080,
            status: 0,
            params_size: 4,
        };
        let n2 = alloc.encode(&[1, 2, 3, 4], &mut buf).unwrap();
        assert_eq!(n2, RM_ALLOC_HEADER_BYTES + 4);
        let (dec2, body2) = RmAllocHeader::decode(&buf[..n2]).unwrap();
        assert_eq!(dec2, alloc);
        assert_eq!(body2, &[1, 2, 3, 4]);

        let free = FreePayload {
            client: 0xc1d0_0001,
            parent: 0,
            object: 0x0002_0001,
            status: 0,
        };
        assert_eq!(free.encode(&mut buf).unwrap(), FREE_PAYLOAD_BYTES);

        let dup = DupObjectPayload {
            client: 0xc1d0_0002,
            parent: 0x0001_0002,
            object: 0x0003_0001,
            client_src: 0xc1d0_0001,
            object_src: 0x0002_0001,
            flags: 0,
            status: 0,
        };
        assert_eq!(dup.encode(&mut buf).unwrap(), DUP_OBJECT_PAYLOAD_BYTES);
    }
}
