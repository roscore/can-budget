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
