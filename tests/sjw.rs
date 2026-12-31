use can_budget::{bit_timing, TimingLimits};
use std::process::Command;

#[test]
fn early_sample_point_limits_sjw_to_both_segments() {
    for limits in [TimingLimits::GENERIC_NOMINAL, TimingLimits::GENERIC_DATA] {
        let timings = bit_timing(10_000_000, 1_000_000, 200_000, 0, limits).unwrap();
        let first = timings[0];
        assert_eq!(
            (first.prescaler, first.time_quanta, first.tseg1, first.tseg2),
            (1, 10, 1, 8)
        );
        assert_eq!(first.max_sjw, 1);
        for t in timings {
            assert!(t.max_sjw <= t.tseg1);
            assert!(t.max_sjw <= t.tseg2);
            assert!(t.max_sjw <= limits.sjw_max);
        }
    }
}

#[test]
fn configured_sjw_limit_still_applies() {
    let limits = TimingLimits {
        sjw_max: 2,
        ..TimingLimits::GENERIC_NOMINAL
    };
    let first = bit_timing(10_000_000, 1_000_000, 500_000, 0, limits).unwrap()[0];
    assert_eq!((first.tseg1, first.tseg2, first.max_sjw), (4, 5, 2));
}

#[test]
fn cli_reports_the_same_aggregate_upper_bound() {
    let output = Command::new(env!("CARGO_BIN_EXE_can-budget"))
        .args([
            "timing", "nominal", "10000000", "1000000", "200000", "0", "1",
        ])
        .output()
        .unwrap();
    assert!(output.status.success());
    assert!(String::from_utf8(output.stdout)
        .unwrap()
        .contains("1\t1\t8\t1\t10\t0\t200000\t0"));
}
