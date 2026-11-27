//! GV100 Cold-POST / VBIOS Devinit on PMU (`_nv031121rm`, `_nv037435rm`,
//! `_nv000287rm`, `_nv000288rm`, `_nv000286rm`).
//!
//! When a Tesla V100 is cold-reset (for example via PCIe FLR on VFIO attach),
//! bit 1 of `NV_PGC6_SCI_SW_INTR0_STATUS_CURR` (`0x2240c`) is clear and
//! HBM2/LTC/CE are un-posted (`0x100ce0 == 0`, `0x104028 == 0xbadf3000`).
//! Stock 580.178.04 parses the VBIOS BIT Falcon Data Table (`app_id = 4`,
//! `target_id = 1`, PMU), packs the signed Devinit HS IMEM + DMEM/tables/scripts
//! into two <64 KiB DMA buffers, and runs them on the PMU Falcon via
//! `_nv052043rm` (`acr_unload::launch_hs`, `image_type = 0xb`).
use super::registers::RegisterIo;
use nv_rs_abi::NvStatus;

/// Register polled by `_nv031121rm(gpu, 2)`: bit 1 (`0x2`) = `DEVINIT_COMPLETED`.
pub const REG_DEVINIT_COMPLETED: u32 = 0x2_240c;
pub const DEVINIT_COMPLETED_BIT: u32 = 1 << 1;
/// Image type passed to `_nv052043rm` by `_nv000286rm`.
pub const PMU_IMAGE_TYPE_DEVINIT: u32 = 0xb;
/// Maximum DMA buffer size checked by `_nv000288rm` (`< 0x10000`).
pub const MAX_DEVINIT_DMA_BYTES: usize = 0x10000;
/// Minimum PROM prefix covering image 0 + UEFI image 1 + image 2 Devinit ucode.
pub const GV100_DEVINIT_PROM_BYTES: usize = 0x4_0000;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Error {
    Truncated,
    NoBitHeader,
    NoFalconDataToken,
    NoPmuLookupTable,
    NoDevinitEntry,
    BadUcodeDesc,
    NoAppInterface,
    NoDevinitInterface,
    BufferTooSmall,
    OversizedImage,
}

/// Parsed GV100 VBIOS Devinit HS ucode + tables + scripts (`_nv000287rm`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DevinitImage {
    /// Physical offset in the raw PROM image where `FALCON_UCODE_DESC_V1` payload begins.
    pub ucode_rom_offset: usize,
    pub imem_phys_base: u32,
    pub imem_load_size: u32,
    pub imem_virt_base: u32,
    pub imem_sec_base: u32,
    pub imem_sec_size: u32,
    pub dmem_offset: u32,
    pub dmem_phys_base: u32,
    pub dmem_load_size: u32,
    /// Optional DMEM offset of `DEVINIT_ENGINE_BOOT_STATUS` (`app_id == 3`).
    pub boot_status_dmem_off: Option<u32>,
    /// DMEM destination and physical ROM offset/size of Devinit tables.
    pub tables_dmem_off: u32,
    pub tables_rom_off: usize,
    pub tables_size: u32,
    /// DMEM destination and physical ROM offset/size of Devinit scripts.
    pub scripts_dmem_off: u32,
    pub scripts_rom_off: usize,
    pub scripts_size: u32,
}

/// Sizes and descriptor metadata produced by `_nv000288rm` for `_nv000286rm`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PackedDevinit {
    pub code_buf_size: u32,
    pub data_buf_size: u32,
    pub non_sec_code_off: u32,
    pub non_sec_code_size: u32,
    pub sec_code_off: u32,
    pub sec_code_size: u32,
}

/// `_nv031121rm(gpu, 2)`: returns `true` if Devinit POST has already completed.
pub fn is_gpu_posted<I: RegisterIo>(io: &mut I) -> Result<bool, NvStatus> {
    Ok(io.read32(REG_DEVINIT_COMPLETED)? & DEVINIT_COMPLETED_BIT != 0)
}

fn rd16(b: &[u8], off: usize) -> Result<u16, Error> {
    let s = b.get(off..off + 2).ok_or(Error::Truncated)?;
    Ok(u16::from_le_bytes([s[0], s[1]]))
}

fn rd32(b: &[u8], off: usize) -> Result<u32, Error> {
    let s = b.get(off..off + 4).ok_or(Error::Truncated)?;
    Ok(u32::from_le_bytes([s[0], s[1], s[2], s[3]]))
}

/// Computes `(image0_len, uefi_skip)` from PCI expansion ROM headers (`_nv059989rm`).
/// Logical offsets `< image0_len` live in image 0; logical offsets `>= image0_len`
/// live in the NVIDIA firmware image after any UEFI (`code_type == 3`) image.
fn expansion_rom_map(rom: &[u8]) -> (usize, usize) {
    let mut off = 0usize;
    let mut img0_len = 0usize;
    let mut uefi_skip = 0usize;
    let mut idx = 0usize;
    while off + 0x1a <= rom.len() && rom[off] == 0x55 && rom[off + 1] == 0xaa {
        let pcir_rel = match rd16(rom, off + 0x18) {
            Ok(v) => v as usize,
            Err(_) => break,
        };
        let pcir = off + pcir_rel;
        if pcir + 0x16 > rom.len() || &rom[pcir..pcir + 4] != b"PCIR" {
            break;
        }
        let img_len = match rd16(rom, pcir + 0x10) {
            Ok(v) => (v as usize) * 512,
            Err(_) => break,
        };
        let ctype = rom[pcir + 0x14];
        let ind = rom[pcir + 0x15];
        if idx == 0 {
            img0_len = img_len;
        } else if ctype == 3 {
            uefi_skip += img_len;
        }
        if img_len == 0 || (ind & 0x80) != 0 {
            break;
        }
        off = off.saturating_add(img_len);
        idx += 1;
    }
    (img0_len, uefi_skip)
}

fn logical_to_rom(logical: usize, img0_len: usize, uefi_skip: usize) -> usize {
    if img0_len != 0 && logical >= img0_len {
        logical.saturating_add(uefi_skip)
    } else {
        logical
    }
}

/// Parses the GV100 PMU Devinit HS ucode, tables, and scripts from raw PROM bytes
/// (`_nv037435rm` + `_nv000287rm`).
pub fn parse_devinit_from_rom(rom: &[u8]) -> Result<DevinitImage, Error> {
    let bit_pos = rom
        .windows(6)
        .position(|w| w == b"\xff\xb8BIT\x00")
        .ok_or(Error::NoBitHeader)?;
    let hdr_sz = *rom.get(bit_pos + 8).ok_or(Error::Truncated)? as usize;
    let tok_sz = *rom.get(bit_pos + 9).ok_or(Error::Truncated)? as usize;
    let tok_cnt = *rom.get(bit_pos + 10).ok_or(Error::Truncated)? as usize;
    if tok_sz < 6 {
        return Err(Error::NoBitHeader);
    }
    let mut ucode_tbl_logical = None;
    for i in 0..tok_cnt {
        let toff = bit_pos + hdr_sz + i * tok_sz;
        let tid = *rom.get(toff).ok_or(Error::Truncated)?;
        let dver = *rom.get(toff + 1).ok_or(Error::Truncated)?;
        let dsz = rd16(rom, toff + 2)?;
        let dptr = rd16(rom, toff + 4)? as usize;
        if tid == 0x70 && dver == 2 && dsz >= 4 {
            ucode_tbl_logical = Some(rd32(rom, dptr)? as usize);
            break;
        }
    }
    let ucode_tbl_logical = ucode_tbl_logical.ok_or(Error::NoFalconDataToken)?;
    let (img0_len, uefi_skip) = expansion_rom_map(rom);
    let tbl_off = logical_to_rom(ucode_tbl_logical, img0_len, uefi_skip);
    if tbl_off + 6 > rom.len() {
        return Err(Error::NoPmuLookupTable);
    }
    let tbl_ver = rom[tbl_off];
    let tbl_hs = rom[tbl_off + 1] as usize;
    let tbl_es = rom[tbl_off + 2] as usize;
    let tbl_ec = rom[tbl_off + 3] as usize;
    if tbl_ver != 1 || tbl_hs < 6 || tbl_es < 6 || tbl_ec == 0 {
        return Err(Error::NoPmuLookupTable);
    }
    let mut devinit_desc_off = None;
    for i in 0..tbl_ec {
        let eoff = tbl_off + tbl_hs + i * tbl_es;
        let app_id = *rom.get(eoff).ok_or(Error::Truncated)?;
        let tgt_id = *rom.get(eoff + 1).ok_or(Error::Truncated)?;
        let data_off = rd32(rom, eoff + 2)? as usize;
        if app_id == 4 && tgt_id == 1 {
            devinit_desc_off = Some(logical_to_rom(data_off, img0_len, uefi_skip));
            break;
        }
    }
    let desc_off = devinit_desc_off.ok_or(Error::NoDevinitEntry)?;
    let stored_sz = rd32(rom, desc_off)?;
    if stored_sz == 0 || (stored_sz & 1) != 0 {
        return Err(Error::BadUcodeDesc);
    }
    let interface_off = rd32(rom, desc_off + 0x0c)?;
    let imem_phys_base = rd32(rom, desc_off + 0x10)?;
    let imem_load_size = rd32(rom, desc_off + 0x14)?;
    let imem_virt_base = rd32(rom, desc_off + 0x18)?;
    let imem_sec_base = rd32(rom, desc_off + 0x1c)?;
    let imem_sec_size = rd32(rom, desc_off + 0x20)?;
    let dmem_offset = rd32(rom, desc_off + 0x24)?;
    let dmem_phys_base = rd32(rom, desc_off + 0x28)?;
    let dmem_load_size = rd32(rom, desc_off + 0x2c)?;
    let ucode_rom_offset = desc_off + 0x30;
    if ucode_rom_offset + (stored_sz as usize) > rom.len() {
        return Err(Error::Truncated);
    }
    let iface_delta = interface_off
        .checked_sub(dmem_phys_base)
        .ok_or(Error::NoAppInterface)?;
    let iface_rom = ucode_rom_offset + (dmem_offset as usize) + (iface_delta as usize);
    let iface_ver = *rom.get(iface_rom).ok_or(Error::NoAppInterface)?;
    let iface_hdr_sz = *rom.get(iface_rom + 1).ok_or(Error::NoAppInterface)? as usize;
    let iface_ent_sz = *rom.get(iface_rom + 2).ok_or(Error::NoAppInterface)? as usize;
    let iface_cnt = *rom.get(iface_rom + 3).ok_or(Error::NoAppInterface)? as usize;
    if iface_ver != 1 || iface_hdr_sz < 4 || iface_ent_sz < 8 || iface_cnt == 0 {
        return Err(Error::NoAppInterface);
    }

    let mut devinit_iface_rom = None;
    let mut boot_status_dmem_off = None;
    for i in 0..iface_cnt {
        let eoff = iface_rom + iface_hdr_sz + i * iface_ent_sz;
        let aid = rd32(rom, eoff)?;
        let aoff = rd32(rom, eoff + 4)?;
        if aid == 1 && devinit_iface_rom.is_none() {
            let delta = aoff
                .checked_sub(dmem_phys_base)
                .ok_or(Error::NoDevinitInterface)?;
            let abs = ucode_rom_offset + (dmem_offset as usize) + (delta as usize);
            if rd16(rom, abs)? == 1 {
                devinit_iface_rom = Some(abs);
            }
        } else if aid == 3 {
            boot_status_dmem_off = Some(aoff);
        }
    }
    let di_rom = devinit_iface_rom.ok_or(Error::NoDevinitInterface)?;
    let tables_dmem_off = rd32(rom, di_rom + 0x08)?;
    let tables_rom_logical = rd32(rom, di_rom + 0x0c)? as usize;
    let scripts_dmem_off = rd32(rom, di_rom + 0x10)?;
    let scripts_rom_logical = rd32(rom, di_rom + 0x14)? as usize;
    let scripts_size = u32::from(rd16(rom, di_rom + 0x1c)?);
    let tables_size = scripts_dmem_off
        .checked_sub(tables_dmem_off)
        .ok_or(Error::NoDevinitInterface)?;
    let tables_rom_off = logical_to_rom(tables_rom_logical, img0_len, uefi_skip);
    let scripts_rom_off = logical_to_rom(scripts_rom_logical, img0_len, uefi_skip);
    if tables_rom_off + (tables_size as usize) > rom.len()
        || scripts_rom_off + (scripts_size as usize) > rom.len()
    {
        return Err(Error::Truncated);
    }
    Ok(DevinitImage {
        ucode_rom_offset,
        imem_phys_base,
        imem_load_size,
        imem_virt_base,
        imem_sec_base,
        imem_sec_size,
        dmem_offset,
        dmem_phys_base,
        dmem_load_size,
        boot_status_dmem_off,
        tables_dmem_off,
        tables_rom_off,
        tables_size,
        scripts_dmem_off,
        scripts_rom_off,
        scripts_size,
    })
}

fn zero_bytes(dst: &mut [u8]) {
    for b in dst.iter_mut() {
        *b = core::hint::black_box(0);
    }
}

fn copy_bytes(dst: &mut [u8], src: &[u8]) {
    for (d, &s) in dst.iter_mut().zip(src.iter()) {
        *d = core::hint::black_box(s);
    }
}

/// Exact `_nv000288rm` DMA buffer packer for `buf_code` (`vbios+0x1670`) and
/// `buf_data` (`vbios+0x1678`).
pub fn pack_devinit_buffers(
    rom: &[u8],
    img: &DevinitImage,
    code_buf: &mut [u8],
    data_buf: &mut [u8],
) -> Result<PackedDevinit, Error> {
    let code_sz = ((img.imem_load_size as usize).wrapping_add(0xff)) & !0xff;
    let data_raw = (img.dmem_load_size as usize)
        .saturating_add(img.tables_size as usize)
        .saturating_add(img.scripts_size as usize);
    let data_sz = data_raw.wrapping_add(0xff) & !0xff;
    if code_sz >= MAX_DEVINIT_DMA_BYTES || data_sz >= MAX_DEVINIT_DMA_BYTES {
        return Err(Error::OversizedImage);
    }
    let code_dst_start = img.imem_phys_base as usize;
    let code_dst_end = code_dst_start + (img.imem_load_size as usize);
    if code_buf.len() < code_sz || code_dst_end > code_buf.len() {
        return Err(Error::BufferTooSmall);
    }
    let dmem_end = (img.dmem_phys_base as usize) + (img.dmem_load_size as usize);
    let tbl_end = (img.tables_dmem_off as usize) + (img.tables_size as usize);
    let scr_end = (img.scripts_dmem_off as usize) + (img.scripts_size as usize);
    if data_buf.len() < data_sz
        || dmem_end > data_buf.len()
        || tbl_end > data_buf.len()
        || scr_end > data_buf.len()
    {
        return Err(Error::BufferTooSmall);
    }

    zero_bytes(&mut code_buf[..code_sz]);
    copy_bytes(
        &mut code_buf[code_dst_start..code_dst_end],
        &rom[img.ucode_rom_offset..img.ucode_rom_offset + img.imem_load_size as usize],
    );

    zero_bytes(&mut data_buf[..data_sz]);
    let dmem_rom = img.ucode_rom_offset + (img.dmem_offset as usize);
    copy_bytes(
        &mut data_buf[img.dmem_phys_base as usize..dmem_end],
        &rom[dmem_rom..dmem_rom + img.dmem_load_size as usize],
    );
    if let Some(bs_off) = img.boot_status_dmem_off {
        let z = (bs_off as usize) + 8;
        if z + 4 <= data_buf.len() {
            copy_bytes(&mut data_buf[z..z + 4], &0u32.to_le_bytes());
        }
    }
    copy_bytes(
        &mut data_buf[img.tables_dmem_off as usize..tbl_end],
        &rom[img.tables_rom_off..img.tables_rom_off + img.tables_size as usize],
    );
    copy_bytes(
        &mut data_buf[img.scripts_dmem_off as usize..scr_end],
        &rom[img.scripts_rom_off..img.scripts_rom_off + img.scripts_size as usize],
    );

    Ok(PackedDevinit {
        code_buf_size: code_sz as u32,
        data_buf_size: data_sz as u32,
        non_sec_code_off: img.imem_phys_base,
        non_sec_code_size: img.imem_load_size.wrapping_sub(img.imem_sec_size),
        sec_code_off: img
            .imem_phys_base
            .wrapping_add(img.imem_sec_base)
            .wrapping_sub(img.imem_virt_base),
        sec_code_size: img.imem_sec_size.wrapping_add(0xff) & !0xff,
    })
}

/// Exact `_nv000286rm` 0x54-byte `RM_FLCN_BL_DMEM_DESC` for PMU HS Devinit.
pub fn build_pmu_bl_desc(packed: &PackedDevinit, code_dma: u64, data_dma: u64) -> [u8; 0x54] {
    let mut desc = [0u8; 0x54];
    desc[0x20..0x24].copy_from_slice(&4u32.to_le_bytes());
    desc[0x24..0x2c].copy_from_slice(&code_dma.to_le_bytes());
    desc[0x2c..0x30].copy_from_slice(&packed.non_sec_code_off.to_le_bytes());
    desc[0x30..0x34].copy_from_slice(&packed.non_sec_code_size.to_le_bytes());
    desc[0x34..0x38].copy_from_slice(&packed.sec_code_off.to_le_bytes());
    desc[0x38..0x3c].copy_from_slice(&packed.sec_code_size.to_le_bytes());
    desc[0x3c..0x40].copy_from_slice(&0u32.to_le_bytes());
    desc[0x40..0x48].copy_from_slice(&data_dma.to_le_bytes());
    desc[0x48..0x4c].copy_from_slice(&packed.data_buf_size.to_le_bytes());
    desc
}

#[cfg(test)]
mod tests {
    extern crate std;
    use super::*;
    use std::path::Path;
    use std::vec;

    #[test]
    fn parses_real_gv100_prom_and_packs_devinit_buffers() {
        let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target/physical/prom-b3.bin");
        if !path.exists() {
            return;
        }
        let rom = std::fs::read(&path).unwrap();
        let img = parse_devinit_from_rom(&rom).expect("real GV100 PROM must parse");
        assert_eq!(img.ucode_rom_offset, 0x2ad98);
        assert_eq!(img.imem_load_size, 0x54a0);
        assert_eq!(img.imem_sec_base, 0x200);
        assert_eq!(img.imem_sec_size, 0x52a0);
        assert_eq!(img.dmem_load_size, 0x5f0);
        assert_eq!(img.tables_dmem_off, 0x5f0);
        assert_eq!(img.tables_size, 0x810);
        assert_eq!(img.scripts_dmem_off, 0xe00);
        assert_eq!(img.scripts_size, 0x46b4);
        assert_eq!(img.boot_status_dmem_off, Some(0x3a8));

        let mut code = vec![0u8; 0x8000];
        let mut data = vec![0u8; 0x8000];
        let packed = pack_devinit_buffers(&rom, &img, &mut code, &mut data).unwrap();
        assert_eq!(packed.code_buf_size, 0x5500);
        assert_eq!(packed.data_buf_size, 0x5500);
        assert_eq!(packed.non_sec_code_off, 0);
        assert_eq!(packed.non_sec_code_size, 0x200);
        assert_eq!(packed.sec_code_off, 0x200);
        assert_eq!(packed.sec_code_size, 0x5300);

        let desc = build_pmu_bl_desc(&packed, 0x1_2345_6000, 0x2_3456_7000);
        assert_eq!(u32::from_le_bytes(desc[0x20..0x24].try_into().unwrap()), 4);
        assert_eq!(
            u64::from_le_bytes(desc[0x24..0x2c].try_into().unwrap()),
            0x1_2345_6000
        );
        assert_eq!(u32::from_le_bytes(desc[0x2c..0x30].try_into().unwrap()), 0);
        assert_eq!(
            u32::from_le_bytes(desc[0x30..0x34].try_into().unwrap()),
            0x200
        );
        assert_eq!(
            u32::from_le_bytes(desc[0x34..0x38].try_into().unwrap()),
            0x200
        );
        assert_eq!(
            u32::from_le_bytes(desc[0x38..0x3c].try_into().unwrap()),
            0x5300
        );
        assert_eq!(
            u64::from_le_bytes(desc[0x40..0x48].try_into().unwrap()),
            0x2_3456_7000
        );
        assert_eq!(
            u32::from_le_bytes(desc[0x48..0x4c].try_into().unwrap()),
            0x5500
        );
    }
}
