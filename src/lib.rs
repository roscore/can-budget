//! Passive CAN and ISO CAN FD timing estimates. No I/O or device configuration.
//! Integer arithmetic is rounded conservatively. A load estimate is not a
//! schedulability proof.
use std::{error::Error, fmt};

pub mod canopen;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Format {
    Classic11,
    Classic29,
    Fd11,
    Fd29,
}
impl Format {
    pub const fn is_fd(self) -> bool {
        matches!(self, Self::Fd11 | Self::Fd29)
    }
    pub const fn is_extended(self) -> bool {
        matches!(self, Self::Classic29 | Self::Fd29)
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PayloadPolicy {
    Exact,
    PadUp,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Stuffing {
    None,
    WorstBound,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BudgetError {
    InvalidPayload,
    InvalidRate,
    InvalidCount,
    InvalidTarget,
    Overflow,
    InvalidTimingLimits,
    InvalidTimingTarget,
}
impl fmt::Display for BudgetError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::InvalidPayload => "invalid payload length (use explicit FD padding if needed)",
            Self::InvalidRate => "invalid bit rate or message frequency",
            Self::InvalidCount => "message count must be positive",
            Self::InvalidTarget => "target must be 1..=1,000,000 ppm",
            Self::Overflow => "integer result out of range",
            Self::InvalidTimingLimits => "invalid bit timing search limits",
            Self::InvalidTimingTarget => "invalid clock, requested bit rate or sample point",
        })
    }
}
impl Error for BudgetError {}

pub const FD_LENGTHS: [u8; 16] = [0, 1, 2, 3, 4, 5, 6, 7, 8, 12, 16, 20, 24, 32, 48, 64];

/// Returns (DLC, wire payload bytes). Classical CAN never silently clamps.
pub fn payload(
    format: Format,
    requested: u8,
    policy: PayloadPolicy,
) -> Result<(u8, u8), BudgetError> {
    if !format.is_fd() {
        return if requested <= 8 {
            Ok((requested, requested))
        } else {
            Err(BudgetError::InvalidPayload)
        };
    }
    FD_LENGTHS
        .iter()
        .enumerate()
        .find(|(_, n)| match policy {
            PayloadPolicy::Exact => **n == requested,
            PayloadPolicy::PadUp => **n >= requested,
        })
        .map(|(dlc, n)| (dlc as u8, *n))
        .ok_or(BudgetError::InvalidPayload)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BitRates {
    pub nominal: u32,
    pub data: u32,
}
impl BitRates {
    pub fn validate(self, format: Format) -> Result<(), BudgetError> {
        if self.nominal == 0
            || self.data == 0
            || self.nominal > self.data
            || (!format.is_fd() && self.nominal != self.data)
        {
            return Err(BudgetError::InvalidRate);
        }
        Ok(())
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FrameBudget {
    pub dlc: u8,
    pub wire_payload: u8,
    /// Bits assigned nominal rate, including intermission and both mixed bits.
    pub nominal_bits: u16,
    pub data_bits: u16,
    pub dynamic_stuff_bound: u16,
    pub fixed_stuff_bits: u16,
    /// Ceiling of the summed bit times, in nanoseconds.
    pub duration_ns: u64,
}
pub const fn worst_dynamic_stuff(raw: u16) -> u16 {
    raw.saturating_sub(1) / 4
}
fn ceil(n: u128, d: u128) -> u128 {
    n.div_ceil(d)
}
fn as_u64(n: u128) -> Result<u64, BudgetError> {
    u64::try_from(n).map_err(|_| BudgetError::Overflow)
}

/// Counts one data frame and three-bit intermission. In ISO CAN FD, BRS and
/// CRC delimiter are mixed-rate bits; assigning both wholly to nominal is
/// conservative when data >= nominal. Dynamic stuff count is a content-agnostic
/// upper bound (not a claim that a particular CRC/identifier can attain it).
pub fn frame(
    format: Format,
    requested: u8,
    policy: PayloadPolicy,
    stuffing: Stuffing,
    rates: BitRates,
) -> Result<FrameBudget, BudgetError> {
    rates.validate(format)?;
    let (dlc, wire_payload) = payload(format, requested, policy)?;
    let payload_bits = u16::from(wire_payload) * 8;
    let (mut nominal_bits, mut data_bits, dynamic_stuff_bound, fixed_stuff_bits) =
        if !format.is_fd() {
            let raw = if format.is_extended() { 39 } else { 19 } + payload_bits + 15;
            let dyn_bits = if stuffing == Stuffing::WorstBound {
                worst_dynamic_stuff(raw)
            } else {
                0
            };
            (raw + dyn_bits + 13, 0, dyn_bits, 0)
        } else {
            let arbitration = if format.is_extended() { 36 } else { 17 };
            let raw_data = 5 + payload_bits;
            let (crc, fixed) = if wire_payload <= 16 { (17, 6) } else { (21, 7) };
            let dynamic = if stuffing == Stuffing::WorstBound {
                worst_dynamic_stuff(arbitration + raw_data)
            } else {
                0
            };
            let slow = if stuffing == Stuffing::WorstBound {
                worst_dynamic_stuff(arbitration)
            } else {
                0
            };
            // BRS is included in arbitration; CRC delimiter joins nominal tail.
            (
                arbitration + slow + 13,
                raw_data + dynamic - slow + 4 + crc + fixed,
                dynamic,
                fixed,
            )
        };
    if rates.nominal == rates.data {
        nominal_bits += data_bits;
        data_bits = 0;
    }
    // A common denominator rounds once, not once per phase.
    let numerator = (u128::from(nominal_bits) * u128::from(rates.data)
        + u128::from(data_bits) * u128::from(rates.nominal))
        * 1_000_000_000;
    let denominator = u128::from(rates.nominal) * u128::from(rates.data);
    Ok(FrameBudget {
        dlc,
        wire_payload,
        nominal_bits,
        data_bits,
        dynamic_stuff_bound,
        fixed_stuff_bits,
        duration_ns: as_u64(ceil(numerator, denominator))?,
    })
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Message {
    pub name: String,
    pub format: Format,
    pub payload: u8,
    pub count: u32,
    pub hz: u32,
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Row {
    pub frame: FrameBudget,
    pub frames_per_second: u64,
    pub occupied_ns_per_second: u64,
    pub load_ppm: u64,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Status {
    WithinTarget,
    AboveTarget,
    Saturated,
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CycleBudget {
    /// All rows tied for the largest requested rate.
    pub fastest_hz: u32,
    pub group_occupied_ns: u64,
    /// Necessary own-group capacity condition, not a response-time guarantee.
    pub group_fits_period: bool,
    /// Maximum shared group rate under the target, keeping slower rows fixed.
    pub max_group_rate_hz: u64,
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Plan {
    pub fastest_cycle: Option<CycleBudget>,
    pub rows: Vec<Row>,
    pub occupied_ns_per_second: u64,
    pub load_ppm: u64,
    pub status: Status,
}
/// Independent periodic frames assuming error-free successful transmissions.
/// For Classic rows on an FD network, the nominal rate is used for both phases.
pub fn analyze(
    messages: &[Message],
    rates: BitRates,
    policy: PayloadPolicy,
    stuffing: Stuffing,
    target_ppm: u32,
) -> Result<Plan, BudgetError> {
    if target_ppm == 0 || target_ppm > 1_000_000 {
        return Err(BudgetError::InvalidTarget);
    }
    rates.validate(Format::Fd11)?;
    let mut total = 0u128;
    let mut rows = Vec::with_capacity(messages.len());
    for m in messages {
        if m.count == 0 {
            return Err(BudgetError::InvalidCount);
        }
        if m.hz == 0 {
            return Err(BudgetError::InvalidRate);
        }
        let row_rates = if m.format.is_fd() {
            rates
        } else {
            BitRates {
                nominal: rates.nominal,
                data: rates.nominal,
            }
        };
        let f = frame(m.format, m.payload, policy, stuffing, row_rates)?;
        let count = u128::from(m.count) * u128::from(m.hz);
        let duration = count * u128::from(f.duration_ns);
        total = total.checked_add(duration).ok_or(BudgetError::Overflow)?;
        rows.push(Row {
            frame: f,
            frames_per_second: as_u64(count)?,
            occupied_ns_per_second: as_u64(duration)?,
            load_ppm: as_u64(ceil(duration, 1000))?,
        });
    }
    let load_ppm = as_u64(ceil(total, 1000))?;
    let status = if load_ppm >= 1_000_000 {
        Status::Saturated
    } else if load_ppm > u64::from(target_ppm) {
        Status::AboveTarget
    } else {
        Status::WithinTarget
    };
    let fastest_cycle = if let Some(fastest_hz) = messages.iter().map(|m| m.hz).max() {
        let mut group = 0u128;
        let mut background = 0u128;
        for (m, row) in messages.iter().zip(&rows) {
            if m.hz == fastest_hz {
                group = group
                    .checked_add(u128::from(m.count) * u128::from(row.frame.duration_ns))
                    .ok_or(BudgetError::Overflow)?;
            } else {
                background = background
                    .checked_add(u128::from(row.occupied_ns_per_second))
                    .ok_or(BudgetError::Overflow)?;
            }
        }
        let target_ns = u128::from(target_ppm) * 1000;
        Some(CycleBudget {
            fastest_hz,
            group_occupied_ns: as_u64(group)?,
            group_fits_period: group * u128::from(fastest_hz) <= 1_000_000_000,
            max_group_rate_hz: as_u64(target_ns.saturating_sub(background) / group)?,
        })
    } else {
        None
    };
    Ok(Plan {
        fastest_cycle,
        rows,
        occupied_ns_per_second: as_u64(total)?,
        load_ppm,
        status,
    })
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TimingLimits {
    pub prescaler_max: u16,
    pub tseg1_max: u16,
    pub tseg2_max: u16,
    pub sjw_max: u16,
}
impl TimingLimits {
    pub const GENERIC_NOMINAL: Self = Self {
        prescaler_max: 512,
        tseg1_max: 256,
        tseg2_max: 128,
        sjw_max: 128,
    };
    pub const GENERIC_DATA: Self = Self {
        prescaler_max: 32,
        tseg1_max: 32,
        tseg2_max: 16,
        sjw_max: 16,
    };
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Timing {
    pub prescaler: u16,
    pub tseg1: u16,
    pub tseg2: u16,
    /// Aggregate upper bound; allocating TSEG1 to propagation may reduce it.
    pub max_sjw: u16,
    pub time_quanta: u16,
    pub bitrate_error_ppm: u64,
    pub sample_point_ppm: u32,
    pub sample_error_ppm: u32,
}
/// Enumerates feasible prescaler/total-TQ pairs, choosing the nearest valid
/// sample position for each. All tolerances are inclusive and integer ppm.
pub fn bit_timing(
    clock: u32,
    bitrate: u32,
    sample_point_ppm: u32,
    max_error_ppm: u32,
    limits: TimingLimits,
) -> Result<Vec<Timing>, BudgetError> {
    if clock == 0
        || bitrate == 0
        || sample_point_ppm == 0
        || sample_point_ppm >= 1_000_000
        || max_error_ppm > 1_000_000
    {
        return Err(BudgetError::InvalidTimingTarget);
    }
    if limits.prescaler_max == 0
        || limits.tseg1_max == 0
        || limits.tseg2_max == 0
        || limits.sjw_max == 0
        || limits.prescaler_max > 1024
        || limits.tseg1_max > 256
        || limits.tseg2_max > 128
    {
        return Err(BudgetError::InvalidTimingLimits);
    }
    let mut out = Vec::new();
    for prescaler in 1..=limits.prescaler_max {
        for tq in 3..=1 + limits.tseg1_max + limits.tseg2_max {
            let denom = u128::from(prescaler) * u128::from(tq) * u128::from(bitrate);
            let error = ceil(u128::from(clock).abs_diff(denom) * 1_000_000, denom);
            if error > u128::from(max_error_ppm) {
                continue;
            }
            let min_t1 = 1.max(tq.saturating_sub(1 + limits.tseg2_max));
            let max_t1 = limits.tseg1_max.min(tq - 2);
            if min_t1 > max_t1 {
                continue;
            }
            // sample point = (1+TSEG1)/total TQ. Compare floor and ceil exactly.
            let desired = u64::from(sample_point_ppm) * u64::from(tq);
            let floor = ((desired / 1_000_000).saturating_sub(1) as u16).clamp(min_t1, max_t1);
            let higher = floor.saturating_add(1).min(max_t1);
            let mut best = floor;
            if (u64::from(higher + 1) * 1_000_000).abs_diff(desired)
                < (u64::from(floor + 1) * 1_000_000).abs_diff(desired)
            {
                best = higher;
            }
            let sample = (u64::from(best + 1) * 1_000_000 / u64::from(tq)) as u32;
            let sample_err = ceil(
                u128::from((u64::from(best + 1) * 1_000_000).abs_diff(desired)),
                u128::from(tq),
            ) as u32;
            let tseg2 = tq - 1 - best;
            out.push(Timing {
                prescaler,
                tseg1: best,
                tseg2,
                max_sjw: limits.sjw_max.min(tseg2).min(best),
                time_quanta: tq,
                bitrate_error_ppm: error as u64,
                sample_point_ppm: sample,
                sample_error_ppm: sample_err,
            });
        }
    }
    out.sort_by_key(|x| {
        (
            x.bitrate_error_ppm,
            x.sample_error_ppm,
            std::cmp::Reverse(x.time_quanta),
            x.prescaler,
        )
    });
    Ok(out)
}
