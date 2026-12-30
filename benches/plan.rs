use can_budget::{analyze, BitRates, Format, Message, PayloadPolicy, Stuffing};
use std::{hint::black_box, time::Instant};
fn main() {
    let messages: Vec<_> = (0..64)
        .map(|i| Message {
            name: format!("row-{i}"),
            format: Format::Fd11,
            payload: 16,
            count: 1,
            hz: 500,
        })
        .collect();
    let n = 20_000;
    let start = Instant::now();
    for _ in 0..n {
        black_box(
            analyze(
                black_box(&messages),
                BitRates {
                    nominal: 1_000_000,
                    data: 5_000_000,
                },
                PayloadPolicy::Exact,
                Stuffing::WorstBound,
                800_000,
            )
            .unwrap(),
        );
    }
    println!(
        "{} plans of {} rows: {:.2} ns/plan",
        n,
        messages.len(),
        start.elapsed().as_nanos() as f64 / n as f64
    );
}
