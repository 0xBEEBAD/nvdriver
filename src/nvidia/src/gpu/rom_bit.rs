//! BIT discovery `_nv000892rm` and header checksum `_nv000890rm`.
use super::rom_validate::SafetyError;
use nv_rs_abi::NvStatus;
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BitLocation {
    pub status: NvStatus,
    pub offset: u32,
}
fn read<const N: usize>(data: &[u8], offset: usize) -> [u8; N] {
    // Original formatted reader zeros an entire scalar on an out-of-image read.
    data.get(offset..offset + N)
        .and_then(|s| s.try_into().ok())
        .unwrap_or([0; N])
}
/// Preserve original preexisting offset behavior, including offset0 as the
/// sentinel. Bounds failed scalar reads return0 exactly as the original reader.
/// Lengths below3 would underflow the original loop bound and are rejected.
pub fn locate(data: &[u8], existing: u32) -> Result<BitLocation, SafetyError> {
    if data.len() < 3 || data.len() > u32::MAX as usize {
        return Err(SafetyError::Bounds);
    }
    let mut offset = existing;
    if data.len() != 3 {
        for index in 0..data.len() - 3 {
            if u16::from_le_bytes(read(data, index)) == 0xb8ff
                && u32::from_le_bytes(read(data, index + 2)) == 0x00544942
            {
                offset = index as u32;
                let bytes = read::<1>(data, index + 8)[0] as usize;
                let checksum = (0..bytes).fold(0u8, |sum, n| {
                    sum.wrapping_add(read::<1>(data, index + n)[0])
                });
                if checksum != 0 {
                    offset = 0;
                }
            }
            if offset != 0 {
                break;
            }
        }
    }
    Ok(BitLocation {
        status: if offset != 0 {
            NvStatus::OK
        } else {
            NvStatus(0xffff)
        },
        offset,
    })
}

/// `_nv000891rm`: BIT B/i version cross-check before the DCB patch decision.
/// The caller supplies the actual current image offset and object+50 gate.
/// Initial formatted-read failure propagates; later record failures become
/// NV_ERR_GENERIC just as the original wrapper specifies.
pub fn check_versions(data: &[u8], offset: u32, read_disabled: bool) -> NvStatus {
    if read_disabled {
        return NvStatus(0x6d);
    }
    let offset = offset as usize;
    let Some(header) = data.get(offset..offset.saturating_add(12)) else {
        return NvStatus(0x37);
    };
    let header_bytes = header[8] as usize;
    let entry_bytes = header[9] as usize;
    let entries = header[10] as usize;
    if entry_bytes < 6 {
        return NvStatus(0x40);
    }
    let format_bytes = if entry_bytes < 8 { 6 } else { 8 };
    let mut bios = None;
    let mut info = None;
    for index in 0..entries {
        let position = offset
            .saturating_add(header_bytes)
            .saturating_add(entry_bytes * index);
        let Some(entry) = data.get(position..position.saturating_add(format_bytes)) else {
            return NvStatus(0xffff);
        };
        if entry[1] < 3 {
            let record_offset = if format_bytes == 6 {
                u16::from_le_bytes([entry[4], entry[5]]) as usize
            } else {
                u32::from_le_bytes(entry[4..8].try_into().unwrap()) as usize
            };
            let needed = match entry[0] {
                b'B' => 22,
                b'i' => 11,
                _ => 0,
            };
            if needed != 0 {
                let Some(record) = data.get(record_offset..record_offset.saturating_add(needed))
                else {
                    return NvStatus(0xffff);
                };
                let version = u32::from_le_bytes(record[..4].try_into().unwrap());
                if entry[0] == b'B' {
                    bios = Some(version);
                } else {
                    info = Some(version);
                }
            }
        }
        if let (Some(bios), Some(info)) = (bios, info) {
            return if (bios ^ info) & 0xffff0000 == 0 {
                NvStatus::OK
            } else {
                NvStatus(0xffff)
            };
        }
    }
    NvStatus(0xffff)
}
#[cfg(test)]
mod tests {
    use super::*;
    struct Case {
        spec: [u32; 6],
        status: u32,
        offset: u32,
    }
    include!("rom_bit_vectors.rs");
    struct VersionCase {
        spec: [u32; 13],
        status: u32,
    }
    include!("rom_bit_version_vectors.rs");
    #[test]
    fn original_scan_checksum_and_existing_offset_match() {
        for (index, case) in BIT_CASES.iter().enumerate() {
            let [size, pos, good, length, existing, second] = case.spec;
            let mut data = [0x11u8; 512];
            for (position, valid) in [(pos, good), (second, 1)] {
                if position == u32::MAX {
                    continue;
                }
                let p = position as usize;
                data[p..p + 6].copy_from_slice(&[0xff, 0xb8, 0x42, 0x49, 0x54, 0]);
                data[p + 8] = length as u8;
                if length >= 7 {
                    data[p + 6] = 0;
                    let sum = data[p..p + length as usize]
                        .iter()
                        .fold(0u8, |sum, b| sum.wrapping_add(*b));
                    data[p + 6] = 0u8.wrapping_sub(sum).wrapping_add(u8::from(valid == 0));
                }
            }
            let actual = locate(&data[..size as usize], existing).unwrap();
            assert_eq!(
                actual,
                BitLocation {
                    status: NvStatus(case.status),
                    offset: case.offset
                },
                "case {index} {:?}",
                case.spec
            );
        }
    }
    #[test]
    fn original_underflow_lengths_are_explicitly_rejected() {
        for bytes in 0..3 {
            assert_eq!(locate(&[0; 3][..bytes], 1), Err(SafetyError::Bounds));
        }
    }
    #[test]
    fn original_b_and_i_gate_statuses_match() {
        for (index, case) in VERSION_CASES.iter().enumerate() {
            let [declared, table, header_bytes, entry_bytes, count, order, bversion, iversion, btoken, itoken, boff, ioff, disabled] =
                case.spec;
            let mut data = [0u8; 1024];
            let table = table as usize;
            data[table + 8..table + 11].copy_from_slice(&[
                header_bytes as u8,
                entry_bytes as u8,
                count as u8,
            ]);
            let ids = match order {
                0 => *b"BiB",
                1 => *b"iBi",
                2 => *b"xyB",
                3 => [b'B'; 3],
                _ => *b"BiB",
            };
            for (entry, id) in ids.iter().copied().enumerate().take(count as usize) {
                let position = table + header_bytes as usize + entry_bytes as usize * entry;
                let version = if id == b'B' { btoken } else { itoken };
                let pointer = if id == b'B' { boff } else { ioff };
                data[position..position + 4].copy_from_slice(&[
                    id,
                    version as u8,
                    if id == b'B' { 22 } else { 11 },
                    0,
                ]);
                if entry_bytes < 8 {
                    data[position + 4..position + 6]
                        .copy_from_slice(&(pointer as u16).to_le_bytes());
                } else {
                    data[position + 4..position + 8].copy_from_slice(&pointer.to_le_bytes());
                }
            }
            if boff as usize + 22 <= data.len() {
                data[boff as usize..boff as usize + 4].copy_from_slice(&bversion.to_le_bytes());
            }
            if ioff as usize + 11 <= data.len() {
                data[ioff as usize..ioff as usize + 4].copy_from_slice(&iversion.to_le_bytes());
            }
            assert_eq!(
                check_versions(&data[..declared as usize], table as u32, disabled != 0).0,
                case.status,
                "case {index} {:?}",
                case.spec
            );
        }
    }
}
