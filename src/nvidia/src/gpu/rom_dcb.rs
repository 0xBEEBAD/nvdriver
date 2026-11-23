//! Original DCB header decoder `_nv000066rm` and signature gate `_nv000071rm`.
use super::rom_validate::SafetyError;
use nv_rs_abi::NvStatus;
fn put(output: &mut [u8; 60], index: usize, value: u32) {
    output[index..index + 4].copy_from_slice(&value.to_le_bytes());
}
/// CPU-image subset. The original initial raw version-byte read is unchecked;
/// an out-of-backing pointer is an explicit safety error here.
pub fn parse_header(
    data: &[u8],
    offset: u32,
    output: &mut [u8; 60],
) -> Result<NvStatus, SafetyError> {
    let offset = offset as usize;
    let version = *data.get(offset).ok_or(SafetyError::Bounds)?;
    if !(0x40..=0x43).contains(&version) {
        return Ok(NvStatus(0x40));
    }
    output.fill(0);
    let base_bytes = if version == 0x43 { 53 } else { 23 };
    let Some(base) = data.get(offset..offset.saturating_add(base_bytes)) else {
        return Ok(NvStatus(0x37));
    };
    let length = base[1] as usize;
    if (version == 0x43 && length < 53) || (version != 0x43 && length < 23) {
        return Ok(NvStatus(0x40));
    }
    let needed = if version == 0x43 {
        53
    } else if length >= 35 {
        35
    } else if length >= 27 {
        27
    } else if length >= 25 {
        25
    } else {
        23
    };
    let Some(input) = data.get(offset..offset.saturating_add(needed)) else {
        return Ok(NvStatus(0x37));
    };
    let mut values = [0u32; 17];
    for index in 0..4 {
        values[index] = u32::from(input[index]);
    }
    let mut position = 4;
    for (index, value) in values.iter_mut().enumerate().skip(4) {
        let bytes = if version == 0x43 {
            if index == 12 {
                1
            } else {
                4
            }
        } else if index == 5 || index >= 15 {
            4
        } else if index == 12 {
            1
        } else {
            2
        };
        if position + bytes > needed {
            break;
        }
        let mut scalar = [0; 4];
        scalar[..bytes].copy_from_slice(&input[position..position + bytes]);
        *value = u32::from_le_bytes(scalar);
        position += bytes;
    }
    put(output, 0, values[1]);
    output[4] = values[2] as u8;
    output[5] = values[3] as u8;
    for (index, value) in values.iter().enumerate().take(12).skip(4) {
        put(output, 8 + (index - 4) * 4, *value);
    }
    output[40] = ((values[12] >> 6) & 1) as u8;
    output[41] = (values[12] >> 7) as u8;
    if version == 0x43 || length >= 25 {
        put(output, 44, values[13]);
    }
    if version == 0x43 || length >= 27 {
        put(output, 48, values[14]);
    }
    if version == 0x43 || length >= 35 {
        put(output, 52, values[15]);
        put(output, 56, values[16]);
    }
    Ok(NvStatus::OK)
}
/// Both owned image/DCB metadata objects are present in this subset. On parser
/// failure clear their respective +510/+17c fields; a parsed wrong signature
/// fails without those mutations. Caller retains the actual image owner.
pub fn check_signature(
    data: &[u8],
    offset: u32,
    primary_510: &mut u32,
    dcb_17c: &mut u32,
) -> Result<NvStatus, SafetyError> {
    let mut header = [0; 60];
    let status = parse_header(data, offset, &mut header)?;
    if status != NvStatus::OK {
        *primary_510 = 0;
        *dcb_17c = 0;
        return Ok(NvStatus(0xffff));
    }
    Ok(
        if u32::from_le_bytes(header[12..16].try_into().unwrap()) == 0x4edcbdcb {
            NvStatus::OK
        } else {
            NvStatus(0xffff)
        },
    )
}
#[cfg(test)]
mod tests {
    use super::*;
    struct Case {
        spec: [u32; 6],
        status: u32,
        output: [u8; 60],
        gate: u32,
        primary: u32,
        dcb: u32,
    }
    include!("rom_dcb_vectors.rs");
    #[test]
    fn original_header_bytes_status_and_gate_mutations_match() {
        for (index, case) in DCB_CASES.iter().enumerate() {
            let [declared, offset, version, length, flags, magic] = case.spec;
            let mut data = [0u8; 256];
            for (i, value) in data.iter_mut().enumerate() {
                *value = (i * 7 + 3) as u8;
            }
            let off = offset as usize;
            data[off..off + 4].copy_from_slice(&[version as u8, length as u8, 5, 8]);
            let magic_offset = off + if version == 0x43 { 8 } else { 6 };
            data[magic_offset..magic_offset + 4].copy_from_slice(&magic.to_le_bytes());
            data[off + if version == 0x43 { 36 } else { 22 }] = flags as u8;
            let data = &data[..declared as usize];
            let mut output = [0xa5; 60];
            assert_eq!(
                parse_header(data, offset, &mut output).unwrap().0,
                case.status,
                "case {index}"
            );
            assert_eq!(output, case.output, "case {index}");
            let mut primary = 0xaabbccdd;
            let mut dcb = 0x11223344;
            assert_eq!(
                check_signature(data, offset, &mut primary, &mut dcb)
                    .unwrap()
                    .0,
                case.gate,
                "case {index}"
            );
            assert_eq!((primary, dcb), (case.primary, case.dcb), "case {index}");
        }
    }
    #[test]
    fn unchecked_original_pointer_does_not_escape_backing() {
        let mut out = [0xa5; 60];
        assert_eq!(parse_header(&[], 0, &mut out), Err(SafetyError::Bounds));
        assert_eq!(out, [0xa5; 60]);
    }
}
