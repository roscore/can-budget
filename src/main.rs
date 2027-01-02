use can_budget::*;
use std::{env, error::Error, fs, io};

fn invalid(s: impl Into<String>) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidInput, s.into())
}
fn format(s: &str) -> Result<Format, io::Error> {
    match s {
        "classic11" => Ok(Format::Classic11),
        "classic29" => Ok(Format::Classic29),
        "fd11" => Ok(Format::Fd11),
        "fd29" => Ok(Format::Fd29),
        _ => Err(invalid("format must be classic11, classic29, fd11 or fd29")),
    }
}
fn stuffing(s: &str) -> Result<Stuffing, io::Error> {
    match s {
        "worst" => Ok(Stuffing::WorstBound),
        "none" => Ok(Stuffing::None),
        _ => Err(invalid("stuffing must be worst or none")),
    }
}
fn policy(s: &str) -> Result<PayloadPolicy, io::Error> {
    match s {
        "exact" => Ok(PayloadPolicy::Exact),
        "pad" => Ok(PayloadPolicy::PadUp),
        _ => Err(invalid("payload policy must be exact or pad")),
    }
}
fn csv(s: &str) -> Result<Vec<Message>, Box<dyn Error>> {
    let mut lines = s.lines();
    if lines.next().map(str::trim) != Some("name,format,payload,count,hz") {
        return Err(invalid("expected CSV header: name,format,payload,count,hz").into());
    }
    let mut result = Vec::new();
    for (i, line) in lines.enumerate() {
        if line.trim().is_empty() {
            continue;
        }
        let fields: Vec<_> = line.split(',').map(str::trim).collect();
        let row = (|| -> Result<Message, Box<dyn Error>> {
            if fields.len() != 5 || fields[0].is_empty() || fields.iter().any(|s| s.contains('"')) {
                return Err(invalid("expected five unquoted fields").into());
            }
            Ok(Message {
                name: fields[0].into(),
                format: format(fields[1])?,
                payload: fields[2].parse()?,
                count: fields[3].parse()?,
                hz: fields[4].parse()?,
            })
        })()
        .map_err(|e| invalid(format!("line {}: {e}", i + 2)))?;
        result.push(row);
    }
    Ok(result)
}
fn usage() {
    println!(
        "can-budget frame FORMAT BYTES NOMINAL_BPS DATA_BPS worst|none exact|pad\n\
can-budget plan CSV NOMINAL_BPS DATA_BPS TARGET_PPM worst|none exact|pad\n\
can-budget canopen cc|fd CSV NOMINAL_BPS DATA_BPS TARGET_PPM worst|none\n\
can-budget timing nominal|data CLOCK_HZ BITRATE SAMPLE_PPM MAX_ERROR_PPM LIMIT\n\
Formats: classic11 classic29 fd11 fd29. All calculations are offline."
    );
}
fn run() -> Result<(), Box<dyn Error>> {
    let args: Vec<_> = env::args().skip(1).collect();
    match args.first().map(String::as_str) {
        None | Some("--help" | "help") => usage(),
        Some("frame") if args.len() == 7 => {
            let f = frame(
                format(&args[1])?,
                args[2].parse()?,
                policy(&args[6])?,
                stuffing(&args[5])?,
                BitRates {
                    nominal: args[3].parse()?,
                    data: args[4].parse()?,
                },
            )?;
            println!("dlc={} wire_bytes={} nominal_bits={} data_bits={} dynamic_stuff={} fixed_stuff={} duration_ns={}",
                f.dlc,f.wire_payload,f.nominal_bits,f.data_bits,f.dynamic_stuff_bound,f.fixed_stuff_bits,f.duration_ns);
        }
        Some("plan") if args.len() == 7 => {
            let rows = csv(&fs::read_to_string(&args[1])?)?;
            let p = analyze(
                &rows,
                BitRates {
                    nominal: args[2].parse()?,
                    data: args[3].parse()?,
                },
                policy(&args[6])?,
                stuffing(&args[5])?,
                args[4].parse()?,
            )?;
            println!("name\twire_bytes\tframe_ns\tframes/s\tload_ppm");
            for (m, r) in rows.iter().zip(&p.rows) {
                println!(
                    "{}\t{}\t{}\t{}\t{}",
                    m.name,
                    r.frame.wire_payload,
                    r.frame.duration_ns,
                    r.frames_per_second,
                    r.load_ppm
                );
            }
            println!("total_load_ppm={} status={:?}", p.load_ppm, p.status);
            if let Some(c) = p.fastest_cycle {
                println!(
                    "fastest_hz={} group_occupied_ns={} own_group_fits={} max_group_rate_hz={}",
                    c.fastest_hz, c.group_occupied_ns, c.group_fits_period, c.max_group_rate_hz
                );
            }
        }
        Some("canopen") if args.len() == 7 => {
            let network = match args[1].as_str() {
                "cc" => canopen::Network::Cc,
                "fd" => canopen::Network::Fd,
                _ => return Err(invalid("network must be cc or fd").into()),
            };
            let messages = canopen::parse_csv_with_brs(&fs::read_to_string(&args[2])?)?;
            let p = canopen::plan_with_brs(
                network,
                &messages,
                BitRates {
                    nominal: args[3].parse()?,
                    data: args[4].parse()?,
                },
                stuffing(&args[6])?,
                args[5].parse()?,
            )?;
            println!(
                "name\tprofile\tservice\tmapped_bits\tpadding_bits\twire_bytes\tframe_ns\tload_ppm"
            );
            for (m, r) in messages.iter().zip(&p.rows) {
                let m = &m.traffic;
                println!(
                    "{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}",
                    m.name,
                    m.profile.label(),
                    m.service.label(),
                    r.mapped_bits,
                    r.padding_bits,
                    r.frame.wire_payload,
                    r.frame.duration_ns,
                    r.load_ppm
                );
            }
            println!(
                "profile_401_ppm={} profile_402_ppm={} common_ppm={}",
                p.profile_load_ppm[0], p.profile_load_ppm[1], p.profile_load_ppm[2]
            );
            println!(
                "tpdo_ppm={} rpdo_ppm={} heartbeat_ppm={} sync_ppm={}",
                p.service_load_ppm[0],
                p.service_load_ppm[1],
                p.service_load_ppm[2],
                p.service_load_ppm[3]
            );
            println!(
                "total_load_ppm={} status={:?} mapping=caller-supplied-unverified",
                p.total_load_ppm, p.status
            );
        }
        Some("timing") if args.len() == 7 => {
            let lim = match args[1].as_str() {
                "nominal" => TimingLimits::GENERIC_NOMINAL,
                "data" => TimingLimits::GENERIC_DATA,
                _ => return Err(invalid("phase must be nominal or data").into()),
            };
            let limit: usize = args[6].parse()?;
            if limit == 0 {
                return Err(invalid("result limit must be positive").into());
            }
            let t = bit_timing(
                args[2].parse()?,
                args[3].parse()?,
                args[4].parse()?,
                args[5].parse()?,
                lim,
            )?;
            println!("prescaler\ttseg1\ttseg2\tsjw_max\ttq\tbitrate_error_ppm\tsample_point_ppm\tsample_error_ppm");
            for r in t.iter().take(limit) {
                println!(
                    "{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}",
                    r.prescaler,
                    r.tseg1,
                    r.tseg2,
                    r.max_sjw,
                    r.time_quanta,
                    r.bitrate_error_ppm,
                    r.sample_point_ppm,
                    r.sample_error_ppm
                );
            }
            println!("candidates={}", t.len());
        }
        _ => return Err(invalid("invalid command; see --help").into()),
    }
    Ok(())
}
fn main() {
    if let Err(e) = run() {
        eprintln!("error: {e}");
        std::process::exit(2);
    }
}
