use can_budget::{canopen::*, BitRates, Stuffing};
use std::process::Command;

const FD: BitRates = BitRates {
    nominal: 1_000_000,
    data: 5_000_000,
};
const CC: BitRates = BitRates {
    nominal: 1_000_000,
    data: 1_000_000,
};
const MIXED: &str = include_str!("../examples/canopen-fd-mixed.csv");

fn p(network: Network, rows: &[TrafficWithBrs], rates: BitRates) -> Result<Plan, PlanError> {
    plan_with_brs(network, rows, rates, Stuffing::WorstBound, 800_000)
}

#[test]
fn mixed_fd_total_and_unswitched_frame_bits() {
    let mut rows = parse_csv_with_brs(MIXED).unwrap();
    let mixed = p(Network::Fd, &rows, FD).unwrap();
    assert_eq!(
        mixed
            .rows
            .iter()
            .map(|r| r.frame.duration_ns)
            .collect::<Vec<_>>(),
        [73_800, 95_800, 77_000]
    );
    assert_eq!(mixed.rows[2].frame.nominal_bits, 77);
    assert_eq!(mixed.rows[2].frame.data_bits, 0);
    assert_eq!(mixed.total_load_ppm, 246_600);
    assert_eq!(mixed.profile_load_ppm, [73_800, 95_800, 77_000]);
    assert_eq!(mixed.service_load_ppm, [73_800, 95_800, 77_000, 0]);
    rows[2].brs = Brs::On;
    assert_eq!(p(Network::Fd, &rows, FD).unwrap().total_load_ppm, 212_200);
}

#[test]
fn legacy_homogeneous_and_equal_rate_compatibility() {
    for (network, csv, rates) in [
        (Network::Cc, include_str!("../examples/canopen-cc.csv"), CC),
        (Network::Fd, include_str!("../examples/canopen-fd.csv"), FD),
    ] {
        let old = parse_csv(csv).unwrap();
        let new = parse_csv_with_brs(csv).unwrap();
        assert!(new.iter().all(|row| row.brs == Brs::Inherit));
        assert_eq!(
            p(network, &new, rates).unwrap(),
            plan(network, &old, rates, Stuffing::WorstBound, 800_000).unwrap()
        );
    }
    let mut rows = parse_csv_with_brs(MIXED).unwrap();
    let equal = p(Network::Fd, &rows, CC).unwrap();
    for mode in [Brs::Inherit, Brs::Off, Brs::On] {
        rows.iter_mut().for_each(|r| r.brs = mode);
        assert_eq!(p(Network::Fd, &rows, CC).unwrap(), equal);
    }
    rows.iter_mut().for_each(|r| r.brs = Brs::Off);
    assert_eq!(p(Network::Fd, &rows, FD).unwrap(), equal);
}

#[test]
fn strict_extended_csv_and_classical_brs_rejection() {
    assert!(parse_csv(MIXED).is_err());
    for value in ["", "auto", "ON", "on,off"] {
        let csv = format!("{CSV_HEADER_BRS}\na,401,tpdo,11,8,1,1000,{value}");
        assert!(parse_csv_with_brs(&csv).is_err());
    }
    for mode in ["on", "off"] {
        let csv = format!("{CSV_HEADER_BRS}\na,401,tpdo,11,8,1,1000,{mode}");
        let rows = parse_csv_with_brs(&csv).unwrap();
        assert!(matches!(
            p(Network::Cc, &rows, CC),
            Err(PlanError::InvalidRow { row: 0, .. })
        ));
    }
    let csv = format!("{CSV_HEADER_BRS}\na,401,tpdo,11,8,1,1000,inherit");
    assert!(p(Network::Cc, &parse_csv_with_brs(&csv).unwrap(), CC).is_ok());
}

#[test]
fn independent_field_count_oracle_all_wire_payloads() {
    let lengths = [1u16, 2, 3, 4, 5, 6, 7, 8, 12, 16, 20, 24, 32, 48, 64];
    let mut rows = Vec::new();
    for (id_width, header) in [(IdWidth::Base11, 17u128), (IdWidth::Extended29, 36)] {
        for bytes in lengths {
            for brs in [Brs::Inherit, Brs::On, Brs::Off] {
                let traffic = Traffic {
                    name: format!("{header}-{bytes}-{brs:?}"),
                    profile: Profile::Cia401,
                    service: Service::Tpdo,
                    id_width,
                    mapping_bits: vec![8 * bytes],
                    count: 3,
                    interval_us: 3333,
                };
                rows.push(TrafficWithBrs { traffic, brs });
            }
        }
    }
    for stuffing in [Stuffing::None, Stuffing::WorstBound] {
        let rates = BitRates {
            nominal: 833_333,
            data: 4_000_003,
        };
        let result = plan_with_brs(Network::Fd, &rows, rates, stuffing, 800_000).unwrap();
        let mut total = 0u128;
        for (row, actual) in rows.iter().zip(&result.rows) {
            let bytes = u128::from(row.traffic.mapping_bits[0] / 8);
            let header = if row.traffic.id_width == IdWidth::Base11 {
                17u128
            } else {
                36
            };
            let body = 5 + 8 * bytes;
            let crc = if bytes <= 16 { 17 + 6 } else { 21 + 7 };
            let (all_stuff, head_stuff) = if stuffing == Stuffing::WorstBound {
                ((header + body - 1) / 4, (header - 1) / 4)
            } else {
                (0, 0)
            };
            let nominal = header + 13 + head_stuff;
            let data = body + crc + 4 + all_stuff - head_stuff;
            let n = u128::from(rates.nominal);
            let d = if row.brs == Brs::Off {
                n
            } else {
                u128::from(rates.data)
            };
            let exact_ns = ((nominal * d + data * n) * 1_000_000_000).div_ceil(n * d);
            let occupied = (exact_ns * 3 * 1_000_000).div_ceil(3333);
            assert_eq!(u128::from(actual.frame.duration_ns), exact_ns);
            assert_eq!(u128::from(actual.occupied_ns_per_second), occupied);
            total += occupied;
        }
        assert_eq!(u128::from(result.total_load_ppm), total.div_ceil(1000));
    }
}

#[test]
fn cli_accepts_mixed_brs_example() {
    let result = Command::new(env!("CARGO_BIN_EXE_can-budget"))
        .args([
            "canopen",
            "fd",
            "examples/canopen-fd-mixed.csv",
            "1000000",
            "5000000",
            "800000",
            "worst",
        ])
        .output()
        .unwrap();
    assert!(result.status.success());
    assert!(String::from_utf8(result.stdout)
        .unwrap()
        .contains("total_load_ppm=246600"));
}
