//! Synthetic order construction timings, excluding metadata generation.
//! The rows mirror catalog/collections/tests.rs in luma-ui.
use luma_queue::QueueOrder;
use serde_json::{Value, json};
use std::hint::black_box;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Instant;

fn main() {
    let count = 100_000;
    let rows: Vec<_> = (0..count)
        .map(|i| {
            json!({
                "id":i.to_string(),"file":"unopened","title":format!("Title {i}"),"artist":"Artist"
            })
        })
        .collect();
    println!("sync");
    probe(&rows, false);
    println!("cancellable");
    probe(&rows, true);
}

fn probe(rows: &[Value], cancellable: bool) {
    let active = AtomicBool::new(true);
    let count = rows.len();
    let mut builds = Vec::new();
    let mut snapshots = Vec::new();
    let mut totals = Vec::new();
    for _ in 0..21 {
        let start = Instant::now();
        let order = if cancellable {
            QueueOrder::new_cancellable(black_box(rows), count - 1, false, &Value::Null, || {
                black_box(&active).load(Ordering::Acquire)
            })
            .unwrap()
        } else {
            black_box(QueueOrder::new(
                black_box(rows),
                count - 1,
                false,
                &Value::Null,
            ))
        };
        let built = start.elapsed();
        let snapshot = black_box(order.snapshot(false));
        let total = start.elapsed();
        assert_eq!(snapshot["slot"], count - 1);
        assert_eq!(snapshot["length"], count);
        builds.push(built);
        snapshots.push(total - built);
        totals.push(total);
    }
    for (stage, mut samples) in [
        ("order", builds),
        ("snapshot", snapshots),
        ("total", totals),
    ] {
        let first = samples[0];
        samples.sort_unstable();
        println!(
            "{stage} first {first:?}, median {:?}, p95 {:?}, worst {:?}",
            samples[10], samples[19], samples[20]
        );
    }
}
