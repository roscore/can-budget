use std::process::Command;
fn run(args: &[&str]) -> std::process::Output {
    Command::new(env!("CARGO_BIN_EXE_can-budget"))
        .args(args)
        .output()
        .unwrap()
}
#[test]
fn exact_frame_output() {
    let x = run(&["frame", "fd11", "64", "1000000", "5000000", "none", "exact"]);
    assert!(x.status.success());
    assert!(String::from_utf8(x.stdout)
        .unwrap()
        .contains("duration_ns=139800"));
}
#[test]
fn csv_cli_and_invalid_inputs() {
    let p = run(&[
        "plan",
        "examples/synthetic.csv",
        "1000000",
        "5000000",
        "800000",
        "worst",
        "exact",
    ]);
    assert!(p.status.success());
    assert!(String::from_utf8(p.stdout)
        .unwrap()
        .contains("total_load_ppm="));
    let bad = run(&["frame", "fd11", "9", "1000000", "5000000", "none", "exact"]);
    assert_eq!(bad.status.code(), Some(2));
    let missing = run(&[
        "plan",
        "no-such-file.csv",
        "1000000",
        "5000000",
        "800000",
        "worst",
        "exact",
    ]);
    assert_eq!(missing.status.code(), Some(2));
}
#[test]
fn timing_cli() {
    let p = run(&[
        "timing", "nominal", "80000000", "1000000", "800000", "0", "1",
    ]);
    assert!(p.status.success());
    assert!(String::from_utf8(p.stdout)
        .unwrap()
        .contains("1\t63\t16\t16\t80\t0\t800000\t0"));
}

#[test]
fn canopen_profile_cli_examples_and_validation() {
    for (mode, file, data, total) in [
        ("cc", "examples/canopen-cc.csv", "1000000", "295400"),
        ("fd", "examples/canopen-fd.csv", "5000000", "186896"),
    ] {
        let x = run(&["canopen", mode, file, "1000000", data, "800000", "worst"]);
        assert!(x.status.success());
        let s = String::from_utf8(x.stdout).unwrap();
        assert!(s.contains(&format!("total_load_ppm={total}")));
        assert!(s.contains("mapping=caller-supplied-unverified"));
        assert!(s.contains("profile_401_ppm=") && s.contains("profile_402_ppm="));
    }
    assert_eq!(
        run(&[
            "canopen",
            "cc",
            "examples/canopen-fd.csv",
            "1000000",
            "1000000",
            "800000",
            "worst"
        ])
        .status
        .code(),
        Some(2)
    );
    assert_eq!(
        run(&[
            "canopen",
            "fd",
            "examples/canopen-cc.csv",
            "1000000",
            "5000000",
            "800000",
            "worst"
        ])
        .status
        .code(),
        Some(2)
    );
}
