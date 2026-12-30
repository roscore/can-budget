use can_budget::*;

const ONE: BitRates = BitRates {
    nominal: 1_000_000,
    data: 1_000_000,
};
const FIVE: BitRates = BitRates {
    nominal: 1_000_000,
    data: 5_000_000,
};
fn f(format: Format, n: u8, s: Stuffing, rate: BitRates) -> FrameBudget {
    frame(format, n, PayloadPolicy::Exact, s, rate).unwrap()
}
#[test]
fn independent_classic_field_counts() {
    // 19/39 header + payload +15 CRC + 13 footer per CiA data-frame description.
    for (id, n, none, worst) in [
        (Format::Classic11, 0, 47, 55),
        (Format::Classic29, 0, 67, 80),
        (Format::Classic11, 8, 111, 135),
        (Format::Classic29, 8, 131, 160),
    ] {
        assert_eq!(f(id, n, Stuffing::None, ONE).nominal_bits, none);
        let b = f(id, n, Stuffing::WorstBound, ONE);
        assert_eq!(b.nominal_bits, worst);
        assert_eq!(b.duration_ns, u64::from(worst) * 1_000);
    }
}
#[test]
fn independent_fd_field_counts_and_crc_transition() {
    // Nominal: 17/36 prefix +13 trailer; data: ESI/DLC 5 + payload +
    // stuff count 4 + CRC17/21 + fixed 6/7, mixed bits assigned nominal.
    for (id, n, nom, dat, fixed) in [
        (Format::Fd11, 0, 30, 32, 6),
        (Format::Fd29, 0, 49, 32, 6),
        (Format::Fd11, 16, 30, 160, 6),
        (Format::Fd11, 20, 30, 197, 7),
        (Format::Fd29, 64, 49, 549, 7),
        (Format::Fd11, 64, 30, 549, 7),
    ] {
        let b = f(id, n, Stuffing::None, FIVE);
        assert_eq!(
            (b.nominal_bits, b.data_bits, b.fixed_stuff_bits),
            (nom, dat, fixed)
        );
        assert_eq!(b.duration_ns, u64::from(nom) * 1000 + u64::from(dat) * 200);
    }
    // 64-byte frame, conservative phase assignment: 139.8 us vs old 139 us.
    assert_eq!(
        f(Format::Fd11, 64, Stuffing::None, FIVE).duration_ns,
        139_800
    );
}
#[test]
fn independent_fd_worst_counts() {
    // 17+5+512 dynamic-stuffable raw bits -> floor(533/4)=133,
    // four assigned to nominal, 129 to data.
    let b = f(Format::Fd11, 64, Stuffing::WorstBound, FIVE);
    assert_eq!(
        (
            b.nominal_bits,
            b.data_bits,
            b.dynamic_stuff_bound,
            b.fixed_stuff_bits
        ),
        (34, 678, 133, 7)
    );
    assert_eq!(b.duration_ns, 169_600);
    let one = f(Format::Fd11, 64, Stuffing::WorstBound, ONE);
    assert_eq!(
        (one.nominal_bits, one.data_bits, one.duration_ns),
        (712, 0, 712_000)
    );
}
#[test]
fn dlc_is_explicit() {
    for (i, n) in FD_LENGTHS.iter().enumerate() {
        assert_eq!(
            payload(Format::Fd29, *n, PayloadPolicy::Exact),
            Ok((i as u8, *n))
        );
    }
    for n in 0..=64 {
        let p = payload(Format::Fd11, n, PayloadPolicy::PadUp).unwrap();
        assert!(p.1 >= n);
        assert!(p.0 == 0 || FD_LENGTHS[p.0 as usize - 1] < n);
        assert_eq!(
            payload(Format::Fd11, n, PayloadPolicy::Exact).is_ok(),
            FD_LENGTHS.contains(&n)
        );
    }
    assert_eq!(
        payload(Format::Classic11, 9, PayloadPolicy::PadUp),
        Err(BudgetError::InvalidPayload)
    );
    assert_eq!(
        payload(Format::Fd11, 65, PayloadPolicy::PadUp),
        Err(BudgetError::InvalidPayload)
    );
}
#[test]
fn rates_fail_closed_and_round_once() {
    assert!(frame(
        Format::Fd11,
        8,
        PayloadPolicy::Exact,
        Stuffing::None,
        BitRates {
            nominal: 0,
            data: 1
        }
    )
    .is_err());
    assert!(frame(
        Format::Fd11,
        8,
        PayloadPolicy::Exact,
        Stuffing::None,
        BitRates {
            nominal: 2,
            data: 1
        }
    )
    .is_err());
    assert!(frame(
        Format::Classic11,
        8,
        PayloadPolicy::Exact,
        Stuffing::None,
        FIVE
    )
    .is_err());
    assert_eq!(
        f(
            Format::Classic11,
            0,
            Stuffing::None,
            BitRates {
                nominal: 3,
                data: 3
            }
        )
        .duration_ns,
        15_666_666_667
    );
    let b = f(
        Format::Fd11,
        0,
        Stuffing::None,
        BitRates {
            nominal: 3,
            data: 7,
        },
    );
    // 30/3+32/7 seconds = 102/7 seconds.
    assert_eq!(b.duration_ns, 14_571_428_572);
}
fn msg(count: u32, hz: u32) -> Message {
    Message {
        name: "test".into(),
        format: Format::Classic11,
        payload: 8,
        count,
        hz,
    }
}
#[test]
fn load_and_saturation() {
    let p = analyze(
        &[msg(2, 1000)],
        FIVE,
        PayloadPolicy::Exact,
        Stuffing::None,
        500_000,
    )
    .unwrap();
    assert_eq!(p.load_ppm, 222_000);
    assert_eq!(p.rows[0].frames_per_second, 2000);
    assert_eq!(p.status, Status::WithinTarget);
    let p = analyze(
        &[msg(9, 1000)],
        ONE,
        PayloadPolicy::Exact,
        Stuffing::None,
        800_000,
    )
    .unwrap();
    assert_eq!(p.status, Status::AboveTarget);
    let p = analyze(
        &[msg(10, 1000)],
        ONE,
        PayloadPolicy::Exact,
        Stuffing::None,
        800_000,
    )
    .unwrap();
    assert_eq!(p.status, Status::Saturated);
    assert!(analyze(
        &[msg(0, 1)],
        ONE,
        PayloadPolicy::Exact,
        Stuffing::None,
        800_000
    )
    .is_err());
    assert!(analyze(
        &[msg(1, 0)],
        ONE,
        PayloadPolicy::Exact,
        Stuffing::None,
        800_000
    )
    .is_err());
    assert!(analyze(&[msg(1, 1)], ONE, PayloadPolicy::Exact, Stuffing::None, 0).is_err());
    assert!(analyze(
        &[msg(u32::MAX, u32::MAX)],
        ONE,
        PayloadPolicy::Exact,
        Stuffing::None,
        800_000
    )
    .is_err());
}
#[test]
fn stuffing_upper_bound_exhaustive_small_sequences() {
    // Independent explicit bit stuffing counter; insert opposite after
    // each run of five. Exhaust all source streams of lengths 1..=15.
    for len in 1..=15 {
        let mut max = 0u16;
        for pattern in 0..(1u32 << len) {
            let mut prev = 2;
            let mut run = 0;
            let mut inserted = 0;
            for i in 0..len {
                let bit = (pattern >> i) & 1;
                if bit == prev {
                    run += 1;
                } else {
                    prev = bit;
                    run = 1;
                }
                if run == 5 {
                    inserted += 1;
                    prev = 1 - prev;
                    run = 1;
                }
            }
            max = max.max(inserted);
        }
        assert_eq!(max, worst_dynamic_stuff(len));
    }
}
#[test]
fn timing_exact_solution_and_limits() {
    let all = bit_timing(
        80_000_000,
        1_000_000,
        800_000,
        0,
        TimingLimits::GENERIC_NOMINAL,
    )
    .unwrap();
    let first = all[0];
    assert_eq!(
        (first.prescaler, first.time_quanta, first.tseg1, first.tseg2),
        (1, 80, 63, 16)
    );
    assert_eq!(
        (
            first.bitrate_error_ppm,
            first.sample_point_ppm,
            first.sample_error_ppm
        ),
        (0, 800_000, 0)
    );
    for t in all {
        assert_eq!(
            u32::from(t.prescaler) * u32::from(t.time_quanta) * 1_000_000,
            80_000_000
        );
        assert!(t.max_sjw <= t.tseg2);
    }
    assert!(bit_timing(1, 99, 800_000, 0, TimingLimits::GENERIC_DATA)
        .unwrap()
        .is_empty());
    assert!(bit_timing(0, 1, 800_000, 0, TimingLimits::GENERIC_DATA).is_err());
}
#[test]
fn sample_point_nearest_matches_small_brute_force() {
    let limits = TimingLimits {
        prescaler_max: 8,
        tseg1_max: 8,
        tseg2_max: 4,
        sjw_max: 4,
    };
    for sample in [500_000, 625_000, 800_000, 875_000, 999_999] {
        let all = bit_timing(1_000_000, 100_000, sample, 0, limits).unwrap();
        for t in all {
            let independent = (1..=limits.tseg1_max)
                .filter(|&s| t.time_quanta > 1 + s && t.time_quanta - 1 - s <= limits.tseg2_max)
                .map(|s| {
                    (u64::from(s + 1) * 1_000_000)
                        .abs_diff(u64::from(sample) * u64::from(t.time_quanta))
                })
                .min()
                .unwrap();
            assert_eq!(
                (u64::from(t.tseg1 + 1) * 1_000_000)
                    .abs_diff(u64::from(sample) * u64::from(t.time_quanta)),
                independent
            );
        }
    }
}

#[test]
fn fastest_cycle_budget_is_only_own_group_capacity() {
    let p = analyze(
        &[msg(2, 1000), msg(1, 100)],
        ONE,
        PayloadPolicy::Exact,
        Stuffing::None,
        500_000,
    )
    .unwrap();
    let c = p.fastest_cycle.unwrap();
    assert_eq!(c.fastest_hz, 1000);
    assert_eq!(c.group_occupied_ns, 222_000);
    assert!(c.group_fits_period);
    assert_eq!(c.max_group_rate_hz, 2202);
    let p = analyze(
        &[msg(10, 1000)],
        ONE,
        PayloadPolicy::Exact,
        Stuffing::None,
        800_000,
    )
    .unwrap();
    assert!(!p.fastest_cycle.unwrap().group_fits_period);
    assert!(
        analyze(&[], ONE, PayloadPolicy::Exact, Stuffing::None, 800_000)
            .unwrap()
            .fastest_cycle
            .is_none()
    );
}
