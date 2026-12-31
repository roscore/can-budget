use can_budget::{canopen::*, BitRates, Status, Stuffing};
const CC: BitRates = BitRates {
    nominal: 1_000_000,
    data: 1_000_000,
};
const FD: BitRates = BitRates {
    nominal: 1_000_000,
    data: 5_000_000,
};
fn row(service: Service, profile: Profile, bits: &[u16], count: u32, interval_us: u64) -> Traffic {
    Traffic {
        name: format!("{}-{}", profile.label(), service.label()),
        profile,
        service,
        id_width: IdWidth::Base11,
        mapping_bits: bits.to_vec(),
        count,
        interval_us,
    }
}
fn p(net: Network, rows: &[Traffic]) -> Result<Plan, PlanError> {
    plan(
        net,
        rows,
        if net == Network::Cc { CC } else { FD },
        Stuffing::WorstBound,
        800_000,
    )
}
#[test]
fn cc_example_independent_totals() {
    let rows = parse_csv(include_str!("../examples/canopen-cc.csv")).unwrap();
    let p = p(Network::Cc, &rows).unwrap();
    // CC raw 47+8*n plus floor((34+8*n-1)/4). Hand-derived
    // frame counts for 3,6,6,1,1,0 bytes: 85/115/115/65/65/55 bits.
    assert_eq!(
        p.rows
            .iter()
            .map(|r| r.frame.duration_ns)
            .collect::<Vec<_>>(),
        vec![85000, 115000, 115000, 65000, 65000, 55000]
    );
    assert_eq!(p.profile_load_ppm, [36600, 231300, 27500]);
    assert_eq!(p.service_load_ppm, [149000, 115000, 3900, 27500]);
    assert_eq!(p.total_load_ppm, 295400);
    assert_eq!(p.status, Status::WithinTarget);
}
#[test]
fn fd_example_independent_totals_and_padding() {
    let rows = parse_csv(include_str!("../examples/canopen-fd.csv")).unwrap();
    let p = p(Network::Fd, &rows).unwrap();
    // FD header 17 + nominal footer13 + nominal stuff4 =34;
    // 12 bytes: data32+96+floor((17+5+96-1)/4)-4=153,
    // 16 bytes: data32+128+37-4=193, 1 byte: data32+8+7-4=43.
    assert_eq!(
        p.rows
            .iter()
            .map(|r| r.frame.duration_ns)
            .collect::<Vec<_>>(),
        vec![64600, 72600, 64600, 42600, 42600, 42600]
    );
    assert_eq!(
        p.rows.iter().map(|r| r.padding_bits).collect::<Vec<_>>(),
        vec![16, 16, 16, 0, 0, 0]
    );
    assert_eq!(p.profile_load_ppm, [27544, 138052, 21300]);
    assert_eq!(p.service_load_ppm, [98440, 64600, 2556, 21300]);
    assert_eq!(p.total_load_ppm, 186896);
}
#[test]
fn mapping_boundaries_and_bit_granularity() {
    let cc = row(Service::Tpdo, Profile::Cia401, &[1, 7, 9], 1, 1000);
    let r = p(Network::Cc, std::slice::from_ref(&cc))
        .unwrap()
        .rows
        .remove(0);
    assert_eq!(
        (r.mapped_bits, r.padding_bits, r.frame.wire_payload),
        (17, 7, 3)
    );
    assert!(p(Network::Fd, &[cc]).is_err());
    for (net, bits, expected) in [(Network::Cc, 64, 8), (Network::Fd, 512, 64)] {
        let a = row(Service::Tpdo, Profile::Cia402, &[bits], 1, 1000);
        assert_eq!(p(net, &[a]).unwrap().rows[0].frame.wire_payload, expected);
        let b = row(Service::Tpdo, Profile::Cia402, &[bits + 8], 1, 1000);
        assert!(p(net, &[b]).is_err());
    }
    assert!(p(
        Network::Cc,
        &[row(Service::Tpdo, Profile::Cia401, &[], 1, 1)]
    )
    .is_err());
    assert!(p(
        Network::Cc,
        &[row(Service::Tpdo, Profile::Cia401, &[0], 1, 1)]
    )
    .is_err());
    assert!(p(
        Network::Fd,
        &[row(Service::Tpdo, Profile::Cia401, &[65528, 8], 1, 1)]
    )
    .is_err());
}
#[test]
fn fractional_frequency_and_count_rounding() {
    let row = row(Service::Heartbeat, Profile::Cia402, &[8], 1, 3333);
    // 65 us * 1,000,000 / 3333 = 19,501,950.195... ns per second.
    let p = p(Network::Cc, &[row]).unwrap();
    assert_eq!(p.rows[0].occupied_ns_per_second, 19501951);
    assert_eq!(p.total_load_ppm, 19502);
}
#[test]
fn service_semantics_and_single_sync() {
    for invalid in [
        row(Service::Heartbeat, Profile::Cia401, &[16], 1, 1000),
        row(Service::Sync, Profile::Common, &[0], 2, 1000),
        row(Service::Sync, Profile::Cia402, &[0], 1, 1000),
        row(Service::Tpdo, Profile::Common, &[8], 1, 1000),
        row(Service::Rpdo, Profile::Cia401, &[8], 0, 1000),
        row(Service::Rpdo, Profile::Cia401, &[8], 1, 0),
    ] {
        assert!(p(Network::Cc, &[invalid]).is_err());
    }
    let a = row(Service::Sync, Profile::Common, &[0], 1, 1000);
    assert!(p(Network::Fd, std::slice::from_ref(&a)).is_err());
    assert!(p(Network::Cc, std::slice::from_ref(&a)).is_ok());
    let mut b = a.clone();
    b.name = "sync2".into();
    assert!(p(Network::Cc, &[a, b]).is_err());
    assert!(p(
        Network::Fd,
        &[row(Service::Sync, Profile::Common, &[8], 1, 1000)]
    )
    .is_ok());
}
#[test]
fn rates_targets_and_saturation() {
    let m = row(Service::Rpdo, Profile::Cia402, &[64], 10, 1000);
    assert_eq!(p(Network::Cc, &[m]).unwrap().status, Status::Saturated);
    assert!(plan(Network::Cc, &[], FD, Stuffing::WorstBound, 800_000).is_err());
    assert!(plan(
        Network::Fd,
        &[],
        BitRates {
            nominal: 2_000_000,
            data: 5_000_000
        },
        Stuffing::WorstBound,
        800_000
    )
    .is_err());
    assert!(plan(Network::Cc, &[], CC, Stuffing::WorstBound, 0).is_err());
    assert!(p(
        Network::Cc,
        &[row(Service::Rpdo, Profile::Cia402, &[64], u32::MAX, 1)]
    )
    .is_err());
}
#[test]
fn rejects_bad_csv_and_duplicate_names() {
    for bad in [
        "no-header\n",
        "name,profile,service,id_bits,mapping_bits,count,interval_us\na,403,tpdo,11,8,1,1000",
        "name,profile,service,id_bits,mapping_bits,count,interval_us\na,401,tpdo,12,8,1,1000",
        "name,profile,service,id_bits,mapping_bits,count,interval_us\na,401,tpdo,11,8+,1,1000",
        "name,profile,service,id_bits,mapping_bits,count,interval_us\na,401,tpdo,11,8,1,1.5",
        "name,profile,service,id_bits,mapping_bits,count,interval_us\na,401,mystery,11,8,1,1000",
    ] {
        assert!(parse_csv(bad).is_err());
    }
    let m = row(Service::Tpdo, Profile::Cia401, &[8], 1, 1000);
    assert!(p(Network::Cc, &[m.clone(), m]).is_err());
}
