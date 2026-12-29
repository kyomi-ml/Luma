//! Synthetic insertion costs, excluding original metadata creation and cleanup.
use luma_queue::{QueueOrder, insert_batch, insert_owned_batch};
use serde_json::{Value, json};
use std::hint::black_box;
use std::time::Instant;

fn main() {
    const COUNT: usize = 100_000;
    let tracks: Vec<_> = (0..COUNT)
        .map(|i| {
            json!({
                "id":i.to_string(),"file":"unopened","title":format!("Title {i}"),"artist":"Artist"
            })
        })
        .collect();
    for owned in [false, true] {
        let mut samples = Vec::new();
        for _ in 0..11 {
            let mut rows = vec![json!({"id":"active"}), json!({"id":"other"})];
            let mut order = QueueOrder::new(&rows, 0, false, &Value::Null);
            let borrowed = if owned { None } else { Some(&tracks) };
            let prepared = owned.then(|| tracks.clone());
            let start = Instant::now();
            let edit = if let Some(batch) = prepared {
                insert_owned_batch(&mut rows, 0, black_box(batch), false, false)
            } else {
                insert_batch(&mut rows, 0, black_box(borrowed.unwrap()), false, false)
            }
            .unwrap();
            let insert = start.elapsed();
            edit.rebase(&mut order, &rows);
            let rebase = start.elapsed();
            for i in edit.start..edit.end {
                order.prioritize(i, true);
            }
            let priority = start.elapsed();
            let snapshot = black_box(order.snapshot(false));
            let total = start.elapsed();
            assert_eq!(snapshot["length"], COUNT + 2);
            assert_eq!(order.next(0, true, |_| true), Some(1));
            samples.push([
                insert,
                rebase - insert,
                priority - rebase,
                total - priority,
                total,
            ]);
        }
        println!("owned {owned}, rows {COUNT}");
        for (i, key) in ["insert", "rebase", "priority", "snapshot", "total"]
            .iter()
            .enumerate()
        {
            samples.sort_unstable_by_key(|row| row[i]);
            println!(
                "{key} median {:?}, p90 {:?}, worst {:?}",
                samples[5][i], samples[9][i], samples[10][i]
            );
        }
    }
}
