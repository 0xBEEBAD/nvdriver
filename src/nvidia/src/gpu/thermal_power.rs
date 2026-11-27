//! Thermal & Power telemetry helpers for NVIDIA 580.178.04 (Maxwell–Blackwell).
//!
//! Includes:
//! - Fixed-point `NvTemp` (`SFXP24_8` signed 24.8 °C) conversion used by
//!   `NV2080_CTRL_CMD_THERMAL_*` (`0x208005xx`) and `NV_THERM_I2CS_SENSOR_00`.
//! - Exact `_nv058425rm` (`0x20802069` utilization query) domain mapping and
//!   `0..=100%` clamping.

/// Base BAR0 register for `NV_THERM_TEMP1_SENSOR_TSENSE(i)` (`0x20460 + i * 4`,
/// verified in `_nv059300rm`, `_nv059302rm`, `_nv059303rm`).
pub const NV_THERM_TEMP1_SENSOR_TSENSE_BASE: u32 = 0x0002_0460;

/// Single-sensor BAR0 register `NV_THERM_TEMP1_SENSOR_TSENSE_0` (`0x200f8`,
/// verified in `_nv059301rm`).
pub const NV_THERM_TEMP1_SENSOR_TSENSE_0: u32 = 0x0002_00f8;

/// Fixed-point 24.8 signed Celsius (`NvTemp`, 1/256 °C per LSB).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct NvTemp(pub i32);

impl NvTemp {
    pub const fn from_celsius(c: i32) -> Self {
        Self(c << 8)
    }

    pub const fn whole_celsius(self) -> i32 {
        self.0 >> 8
    }

    /// Decodes a raw `NV_THERM_TEMP1_SENSOR_TSENSE` (`0x20460 + idx*4`) register word matching
    /// 580.178.04 `_nv059300rm` / `_nv059302rm` / `_nv059303rm`:
    /// bits `[16:3]` hold signed 14-bit fixed-point (9.5 °C), sign-extended and scaled to 24.8 (`<< 3`).
    pub const fn from_tsense_raw(raw: u32) -> Self {
        Self((((raw << 15) as i32) >> 18) << 3)
    }

    /// Decodes a Turing/Ampere `0x20460` TSENSE reading matching `_nv059300rm`:
    /// bit 30 (`0x4000_0000`) must be set or the sensor is in `NV_ERR_INVALID_STATE` (`0x40`).
    pub const fn decode_tsense_turing(raw: u32) -> Option<Self> {
        if (raw & 0x4000_0000) == 0 {
            None
        } else {
            Some(Self::from_tsense_raw(raw))
        }
    }

    /// Decodes an Ada/Hopper/Blackwell `0x20460` TSENSE reading matching `_nv059302rm`/`_nv059303rm`:
    /// bits `[30:29]` (`(raw >> 29) & 3`) must be non-zero or the sensor is invalid (`0x40`).
    pub const fn decode_tsense_ada(raw: u32) -> Option<Self> {
        if ((raw >> 29) & 3) == 0 {
            None
        } else {
            Some(Self::from_tsense_raw(raw))
        }
    }

    /// Decodes a `0x200f8` single-sensor TSENSE reading matching `_nv059301rm`:
    /// `sensor_idx != 0` returns `Err(0x56)` (`NV_ERR_NOT_SUPPORTED`),
    /// `(raw >> 29) & 3 == 0` returns `Err(0x40)` (`NV_ERR_INVALID_STATE`),
    /// otherwise returns `Ok(Self::from_tsense_raw(raw))`.
    pub const fn decode_tsense_0x200f8(sensor_idx: u8, raw: u32) -> Result<Self, u32> {
        if sensor_idx != 0 {
            return Err(0x56);
        }
        if ((raw >> 29) & 3) == 0 {
            return Err(0x40);
        }
        Ok(Self::from_tsense_raw(raw))
    }
}

/// Maps `0x20802069` (`_nv058425rm`) public utilization domain (`1` = GPU/GPC, `2` = FB/MCLK)
/// to the internal clock domain bit (`1` or `0x100000`).
pub const fn utilization_internal_domain(public_domain: u32) -> Option<u32> {
    match public_domain {
        1 => Some(0x0000_0001),
        2 => Some(0x0010_0000),
        _ => None,
    }
}

/// Clamps raw utilization percentage to `0..=100` matching `_nv058425rm` (`< 0x65`).
pub const fn clamp_utilization_pct(raw_pct: u32) -> u32 {
    if raw_pct < 0x65 {
        raw_pct
    } else {
        100
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nvtemp_fixed_point_and_tsense_decode() {
        let t = NvTemp::from_celsius(42);
        assert_eq!(t.0, 42 * 256);
        assert_eq!(t.whole_celsius(), 42);
        // 35.5 C in 9.5 fixed point at bits [16:3] = (((35 << 5) | 16) << 3) = 0x2380
        let raw_35_5 = 0x4000_0000 | (((35u32 << 5) | 16) << 3);
        let ts = NvTemp::decode_tsense_turing(raw_35_5).unwrap();
        assert_eq!(ts.0, 35 * 256 + 128);
        assert_eq!(ts.whole_celsius(), 35);
        assert_eq!(NvTemp::decode_tsense_ada(raw_35_5), Some(ts));
        // Negative temperature: -10.25 C = -328 in 9.5 -> 0x3eb8 << 3 = 0x1f5c0
        let raw_neg = 0x2000_0000 | ((0x3eb8u32) << 3);
        assert_eq!(NvTemp::decode_tsense_turing(raw_neg), None);
        assert_eq!(NvTemp::decode_tsense_ada(raw_neg), Some(NvTemp(-2624)));
        assert_eq!(NvTemp::decode_tsense_ada(0x0000_2380), None);
        assert_eq!(NvTemp::decode_tsense_0x200f8(0, raw_35_5), Ok(ts));
        assert_eq!(NvTemp::decode_tsense_0x200f8(0, raw_neg), Ok(NvTemp(-2624)));
        assert_eq!(NvTemp::decode_tsense_0x200f8(0, 0x0000_2380), Err(0x40));
        assert_eq!(NvTemp::decode_tsense_0x200f8(1, raw_35_5), Err(0x56));
    }

    #[test]
    fn utilization_domain_and_clamp_match_nv058425rm() {
        assert_eq!(utilization_internal_domain(1), Some(1));
        assert_eq!(utilization_internal_domain(2), Some(0x10_0000));
        assert_eq!(utilization_internal_domain(3), None);
        assert_eq!(clamp_utilization_pct(0), 0);
        assert_eq!(clamp_utilization_pct(100), 100);
        assert_eq!(clamp_utilization_pct(101), 100);
    }
}
