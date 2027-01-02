//! Offline CANopen profile-aware traffic budget. A profile label is not
//! an EDS/DCF claim, a device configuration, or a conformance result.
use crate::{frame, BitRates, BudgetError, Format, FrameBudget, PayloadPolicy, Status, Stuffing};
use std::{collections::HashSet, error::Error, fmt};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Network {
    Cc,
    Fd,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Profile {
    Cia401,
    Cia402,
    Common,
}
impl Profile {
    pub const fn label(self) -> &'static str {
        match self {
            Self::Cia401 => "401",
            Self::Cia402 => "402",
            Self::Common => "common",
        }
    }
    const fn index(self) -> usize {
        match self {
            Self::Cia401 => 0,
            Self::Cia402 => 1,
            Self::Common => 2,
        }
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Service {
    Tpdo,
    Rpdo,
    Heartbeat,
    Sync,
}
impl Service {
    pub const fn label(self) -> &'static str {
        match self {
            Self::Tpdo => "tpdo",
            Self::Rpdo => "rpdo",
            Self::Heartbeat => "heartbeat",
            Self::Sync => "sync",
        }
    }
    const fn index(self) -> usize {
        match self {
            Self::Tpdo => 0,
            Self::Rpdo => 1,
            Self::Heartbeat => 2,
            Self::Sync => 3,
        }
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum IdWidth {
    Base11,
    Extended29,
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Traffic {
    pub name: String,
    pub profile: Profile,
    pub service: Service,
    pub id_width: IdWidth,
    /// User-specified field widths in bits. Not an object dictionary or a
    /// default PDO map. For heartbeat/SYNC, supply service payload width.
    pub mapping_bits: Vec<u16>,
    /// Actual transmitted frames per event, not the number of subscribers.
    pub count: u32,
    /// Period between releases, microseconds, not rounded to integer hertz.
    pub interval_us: u64,
}
/// Per-frame rate selection. Inherit preserves the original plan-wide
/// behavior; Off keeps every FD bit at the nominal rate.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Brs {
    #[default]
    Inherit,
    On,
    Off,
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TrafficWithBrs {
    pub traffic: Traffic,
    pub brs: Brs,
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Row {
    pub mapped_bits: u16,
    pub padding_bits: u16,
    pub frame: FrameBudget,
    pub occupied_ns_per_second: u64,
    pub load_ppm: u64,
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Plan {
    pub rows: Vec<Row>,
    /// Profile totals in order 401, 402, common. Rounded separately.
    pub profile_load_ppm: [u64; 3],
    /// Object totals in order TPDO, RPDO, heartbeat, SYNC. Rounded separately.
    pub service_load_ppm: [u64; 4],
    pub total_load_ppm: u64,
    pub status: Status,
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PlanError {
    InvalidRow { row: usize, reason: &'static str },
    Csv { line: usize, reason: &'static str },
    Frame(BudgetError),
    Overflow,
}
impl fmt::Display for PlanError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidRow { row, reason } => write!(f, "row {}: {reason}", row + 1),
            Self::Csv { line, reason } => write!(f, "CSV line {line}: {reason}"),
            Self::Frame(e) => write!(f, "{e}"),
            Self::Overflow => write!(f, "integer result out of range"),
        }
    }
}
impl Error for PlanError {}
impl From<BudgetError> for PlanError {
    fn from(value: BudgetError) -> Self {
        Self::Frame(value)
    }
}
fn u64_checked(v: u128) -> Result<u64, PlanError> {
    v.try_into().map_err(|_| PlanError::Overflow)
}
fn format(network: Network, id: IdWidth) -> Format {
    match (network, id) {
        (Network::Cc, IdWidth::Base11) => Format::Classic11,
        (Network::Cc, IdWidth::Extended29) => Format::Classic29,
        (Network::Fd, IdWidth::Base11) => Format::Fd11,
        (Network::Fd, IdWidth::Extended29) => Format::Fd29,
    }
}
fn payload_bits(network: Network, row: &Traffic, idx: usize) -> Result<u16, PlanError> {
    let bad = |reason| PlanError::InvalidRow { row: idx, reason };
    if row.count == 0 || row.interval_us == 0 {
        return Err(bad("count and interval_us must be positive"));
    }
    match row.service {
        Service::Tpdo | Service::Rpdo => {
            if row.profile == Profile::Common {
                return Err(bad("PDO requires an explicit 401 or 402 profile"));
            }
            if row.mapping_bits.is_empty() || row.mapping_bits.contains(&0) {
                return Err(bad("PDO requires positive explicit mapping widths"));
            }
            if network == Network::Fd && row.mapping_bits.iter().any(|v| v % 8 != 0) {
                return Err(bad("FD planner requires byte-granularity mapping widths"));
            }
            let sum = row
                .mapping_bits
                .iter()
                .try_fold(0u16, |a, &b| a.checked_add(b))
                .ok_or_else(|| bad("mapping sum overflow"))?;
            if sum > if network == Network::Cc { 64 } else { 512 } {
                return Err(bad("PDO mapping exceeds network payload capacity"));
            }
            Ok(sum)
        }
        Service::Heartbeat => {
            if row.mapping_bits.as_slice() != [8] {
                return Err(bad("heartbeat requires a single 8-bit payload width"));
            }
            Ok(8)
        }
        Service::Sync => {
            if row.profile != Profile::Common || row.count != 1 {
                return Err(bad("SYNC requires common profile and one broadcast frame"));
            }
            if (network == Network::Cc && row.mapping_bits.as_slice() == [0])
                || row.mapping_bits.as_slice() == [8]
            {
                Ok(row.mapping_bits[0])
            } else {
                Err(bad(
                    "CC SYNC width is 0 or 8 bits; FD SYNC uses an 8-bit counter",
                ))
            }
        }
    }
}
/// Builds a periodic traffic budget with explicit per-row mappings.
/// One network mode per plan; no implicit CC/FD conversion or hidden traffic.
pub fn plan(
    network: Network,
    traffic: &[Traffic],
    rates: BitRates,
    stuffing: Stuffing,
    target_ppm: u32,
) -> Result<Plan, PlanError> {
    plan_rows(
        network,
        traffic.iter().map(|row| (row, Brs::Inherit)),
        rates,
        stuffing,
        target_ppm,
    )
}
/// Builds a plan with per-row BRS selection, without changing the legacy
/// Traffic structure or plan API. On and Off are FD-only.
pub fn plan_with_brs(
    network: Network,
    traffic: &[TrafficWithBrs],
    rates: BitRates,
    stuffing: Stuffing,
    target_ppm: u32,
) -> Result<Plan, PlanError> {
    plan_rows(
        network,
        traffic.iter().map(|row| (&row.traffic, row.brs)),
        rates,
        stuffing,
        target_ppm,
    )
}
fn plan_rows<'a>(
    network: Network,
    traffic: impl ExactSizeIterator<Item = (&'a Traffic, Brs)>,
    rates: BitRates,
    stuffing: Stuffing,
    target_ppm: u32,
) -> Result<Plan, PlanError> {
    rates.validate(format(network, IdWidth::Base11))?;
    if rates.nominal > 1_000_000 {
        return Err(BudgetError::InvalidRate.into());
    }
    if !(1..=1_000_000).contains(&target_ppm) {
        return Err(BudgetError::InvalidTarget.into());
    }
    let mut names = HashSet::new();
    let mut saw_sync = false;
    let mut rows = Vec::with_capacity(traffic.len());
    let mut profile_ns = [0u128; 3];
    let mut service_ns = [0u128; 4];
    let mut total_ns = 0u128;
    for (idx, (row, brs)) in traffic.enumerate() {
        if network == Network::Cc && brs != Brs::Inherit {
            return Err(PlanError::InvalidRow {
                row: idx,
                reason: "explicit BRS mode is FD-only",
            });
        }
        let row_rates = if brs == Brs::Off {
            BitRates {
                nominal: rates.nominal,
                data: rates.nominal,
            }
        } else {
            rates
        };
        if row.name.trim().is_empty() || !names.insert(row.name.as_str()) {
            return Err(PlanError::InvalidRow {
                row: idx,
                reason: "row name must be nonempty and unique",
            });
        }
        if row.service == Service::Sync {
            if saw_sync {
                return Err(PlanError::InvalidRow {
                    row: idx,
                    reason: "one periodic SYNC producer per network plan",
                });
            }
            saw_sync = true;
        }
        let bits = payload_bits(network, row, idx)?;
        let bytes = bits.div_ceil(8) as u8;
        let f = frame(
            format(network, row.id_width),
            bytes,
            PayloadPolicy::PadUp,
            stuffing,
            row_rates,
        )?;
        // For microsecond intervals, duration*count*1e6/interval is ns/s.
        // Round each row conservatively once; round profile totals in ppm.
        let ns = (u128::from(f.duration_ns) * u128::from(row.count) * 1_000_000)
            .div_ceil(u128::from(row.interval_us));
        profile_ns[row.profile.index()] = profile_ns[row.profile.index()]
            .checked_add(ns)
            .ok_or(PlanError::Overflow)?;
        service_ns[row.service.index()] = service_ns[row.service.index()]
            .checked_add(ns)
            .ok_or(PlanError::Overflow)?;
        total_ns = total_ns.checked_add(ns).ok_or(PlanError::Overflow)?;
        rows.push(Row {
            mapped_bits: bits,
            padding_bits: u16::from(f.wire_payload) * 8 - bits,
            frame: f,
            occupied_ns_per_second: u64_checked(ns)?,
            load_ppm: u64_checked(ns.div_ceil(1000))?,
        });
    }
    let mut profiles = [0u64; 3];
    let mut services = [0u64; 4];
    for (out, ns) in profiles.iter_mut().zip(profile_ns) {
        *out = u64_checked(ns.div_ceil(1000))?;
    }
    for (out, ns) in services.iter_mut().zip(service_ns) {
        *out = u64_checked(ns.div_ceil(1000))?;
    }
    let total_load_ppm = u64_checked(total_ns.div_ceil(1000))?;
    let status = if total_load_ppm >= 1_000_000 {
        Status::Saturated
    } else if total_load_ppm > u64::from(target_ppm) {
        Status::AboveTarget
    } else {
        Status::WithinTarget
    };
    Ok(Plan {
        rows,
        profile_load_ppm: profiles,
        service_load_ppm: services,
        total_load_ppm,
        status,
    })
}

pub const CSV_HEADER: &str = "name,profile,service,id_bits,mapping_bits,count,interval_us";
pub const CSV_HEADER_BRS: &str = "name,profile,service,id_bits,mapping_bits,count,interval_us,brs";
/// Strict seven-column legacy CSV. Use parse_csv_with_brs for explicit BRS;
/// this function rejects the extended header rather than dropping BRS data.
pub fn parse_csv(text: &str) -> Result<Vec<Traffic>, PlanError> {
    parse_rows(text, false).map(|rows| rows.into_iter().map(|row| row.traffic).collect())
}
/// Strict unquoted CSV, accepting legacy seven columns or an eighth BRS
/// column with inherit, on or off. No configuration file is executed.
pub fn parse_csv_with_brs(text: &str) -> Result<Vec<TrafficWithBrs>, PlanError> {
    parse_rows(text, true)
}
fn parse_rows(text: &str, allow_brs: bool) -> Result<Vec<TrafficWithBrs>, PlanError> {
    let mut lines = text.lines();
    let extended = match lines.next().map(str::trim) {
        Some(CSV_HEADER) => false,
        Some(CSV_HEADER_BRS) if allow_brs => true,
        _ => {
            return Err(PlanError::Csv {
                line: 1,
                reason: "expected CANopen CSV header",
            });
        }
    };
    let mut result = Vec::new();
    for (i, line) in lines.enumerate() {
        if line.trim().is_empty() {
            continue;
        }
        let bad = |reason| PlanError::Csv {
            line: i + 2,
            reason,
        };
        let f: Vec<_> = line.split(',').map(str::trim).collect();
        if f.len() != if extended { 8 } else { 7 }
            || f.iter()
                .any(|s| s.is_empty() || s.contains('"') || s.contains('\t'))
        {
            return Err(bad("field count or unquoted field does not match header"));
        }
        let brs = if extended {
            match f[7] {
                "inherit" => Brs::Inherit,
                "on" => Brs::On,
                "off" => Brs::Off,
                _ => return Err(bad("BRS must be inherit, on or off")),
            }
        } else {
            Brs::Inherit
        };
        let profile = match f[1] {
            "401" => Profile::Cia401,
            "402" => Profile::Cia402,
            "common" => Profile::Common,
            _ => return Err(bad("unknown profile")),
        };
        let service = match f[2] {
            "tpdo" => Service::Tpdo,
            "rpdo" => Service::Rpdo,
            "heartbeat" => Service::Heartbeat,
            "sync" => Service::Sync,
            _ => return Err(bad("unknown service")),
        };
        let id_width = match f[3] {
            "11" => IdWidth::Base11,
            "29" => IdWidth::Extended29,
            _ => return Err(bad("id_bits must be 11 or 29")),
        };
        let mapping_bits = f[4]
            .split('+')
            .map(|x| x.parse::<u16>().map_err(|_| bad("invalid mapping width")))
            .collect::<Result<Vec<_>, _>>()?;
        let count = f[5].parse().map_err(|_| bad("invalid frame count"))?;
        let interval_us = f[6].parse().map_err(|_| bad("invalid interval_us"))?;
        result.push(TrafficWithBrs {
            traffic: Traffic {
                name: f[0].into(),
                profile,
                service,
                id_width,
                mapping_bits,
                count,
                interval_us,
            },
            brs,
        });
    }
    Ok(result)
}
