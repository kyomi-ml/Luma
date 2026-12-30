use luma_queue::{QueueOrder, continue_queue, insert_batch, move_queue};
use serde_json::{Value, json};
use std::collections::HashSet;

fn song(i: usize) -> Value {
    json!({"id":i.to_string(),"title":format!("Test {i}"),"artist":"Example"})
}

fn restore(order: &QueueOrder, rows: &[Value]) -> QueueOrder {
    let snapshot = order.snapshot(true);
    QueueOrder::new(
        rows,
        order.slot().unwrap_or_default(),
        order.is_shuffle(),
        &snapshot,
    )
}

#[test]
fn direct_selection_only_retires_skipped_priorities_in_sequential_order() {
    let rows = vec![song(0), song(1), song(2), song(1), song(3)];
    for shuffle in [false, true] {
        let mut order = QueueOrder::new(&rows, 0, shuffle, &Value::Null);
        order.prioritize(1, true);
        order.prioritize(4, true);
        assert_eq!(order.next(0, true, |_| true), Some(1));
        order.select(2, "select", true);
        order.prioritize(3, true);
        let next = if shuffle { 1 } else { 3 };
        for mut order in [order.clone(), restore(&order, &rows)] {
            assert_eq!(order.next(0, true, |_| true), Some(next));
            assert_eq!(order.next(0, false, |_| true), Some(next));
            let after = if shuffle { 3 } else { 4 };
            assert_eq!(order.after_next(next, 0, |_| true), Some(after));
            order.select(next, "next", false);
            assert_eq!(order.next(0, true, |_| true), Some(after));
        }
    }
}

#[test]
fn lookahead_matches_committed_navigation_without_consuming_history() {
    let rows: Vec<_> = (0..21).map(|i| song(i % 6)).collect();
    for shuffle in [true, false] {
        for repeat in 0..=2 {
            let mut order = QueueOrder::new(&rows, 3, shuffle, &Value::Null);
            for step in 0..80 {
                if step == 0 || step == 23 {
                    order.prioritize(9, true);
                    order.prioritize(11, true);
                }
                if step == 16 && shuffle {
                    for _ in 0..3 {
                        if let Some(i) = order.previous() {
                            order.select(i, "back", false);
                        }
                    }
                }
                let eligible = |i: usize| i % 4 != 2;
                let Some(first) = order.next(repeat, true, eligible) else {
                    break;
                };
                let before = order.snapshot(false);
                let second = order.after_next(first, repeat, eligible);
                assert_eq!(order.snapshot(false), before);
                assert_eq!(order.next(repeat, true, eligible), Some(first));
                order.select(first, "next", false);
                assert_eq!(
                    order.next(repeat, true, eligible),
                    second,
                    "shuffle={shuffle} repeat={repeat} step={step}"
                );
            }
        }
    }
}

#[test]
fn legacy_checkpoint_and_rollover_match_javascript_utf16() {
    let mut rows: Vec<_> = (0..12).map(song).collect();
    rows[1] = json!({"id":"Пример 🔈"});
    rows[2] = json!({"id":"local-recording","file":"recording"});
    let mut snapshot = QueueOrder::new(&rows, 1, true, &Value::Null).snapshot(true);
    assert_eq!(snapshot["stamp"], -628285326);
    snapshot["seed"] = json!(4294967294_u32);
    let mut order = QueueOrder::new(&rows, 1, true, &snapshot);
    order.prioritize(9, true);
    // Produced by src/queueOrder.mjs with the same stored seed.
    for expected in [
        9, 5, 7, 8, 6, 3, 2, 10, 11, 0, 4, 8, 3, 10, 9, 11, 7, 5, 4, 1, 6,
    ] {
        assert_eq!(order.next(1, true, |_| true), Some(expected));
        order.select(expected, "next", false);
    }
    assert_eq!(
        order.snapshot(true),
        json!({
            "v":1,"stamp":-628285326,"length":12,"slot":6,"ids":[0,12],"nextId":12,
            "shuffle":true,"seed":2654435767_u32,"wave":true,"seen":[4090],"priority":[0],
            "past":[1,9,5,7,8,6,3,2,10,11,0,4,8,3,10,9,11,7,5,4,1],"forward":[],"heard":true
        })
    );
}

#[test]
fn all_duplicate_moves_and_removals_retain_occurrences() {
    let original = vec![song(10), song(11), song(10), song(12)];
    for active in 0..4 {
        for from in 0..4 {
            for to in [None, Some(0), Some(1), Some(2), Some(3)] {
                let mut rows = original.clone();
                let mut order = QueueOrder::new(&rows, active, true, &Value::Null);
                let out = move_queue(&mut rows, active, from, to);
                if to == Some(from) || (to.is_none() && from == active) {
                    assert!(out.is_none());
                    assert_eq!(rows, original);
                    continue;
                }
                let edit = out.unwrap();
                edit.rebase(&mut order, &rows);
                let mut ids = vec![0, 1, 2, 3];
                let prior = ids.remove(from);
                if let Some(to) = to {
                    ids.insert(to, prior);
                }
                for o in [&order, &restore(&order, &rows)] {
                    assert_eq!(o.ids(), ids);
                    assert_eq!(o.occurrence(), Some(active as u32));
                    assert_eq!(rows[o.slot().unwrap()]["id"], original[active]["id"]);
                }
            }
        }
    }
}

#[test]
fn malformed_restore_and_missing_rows_are_safe() {
    let rows = vec![song(0), song(1), song(2), song(3)];
    let base = QueueOrder::new(&rows, 2, true, &Value::Null);
    for ids in [
        json!([0, 2, 0, 2]),
        json!([0, 5]),
        json!([1]),
        json!([0, 4294967295_u32]),
        json!([2, 0, 0, 4]),
    ] {
        let mut bad = base.snapshot(true);
        bad["ids"] = ids;
        bad["forward"] = json!([3]);
        let mut order = QueueOrder::new(&rows, 2, true, &bad);
        assert!(
            order.snapshot(false)["forward"]
                .as_array()
                .unwrap()
                .is_empty()
        );
        assert!(!order.wave());
        order.prioritize(usize::MAX, true);
        order.select(usize::MAX, "back", false);
        assert_eq!(order.slot(), Some(2));
    }
    assert!(!QueueOrder::new(&rows, 1, true, &base.snapshot(true)).wave());
    assert!(
        !QueueOrder::new(
            &[song(2), song(1), song(2), song(3)],
            2,
            true,
            &base.snapshot(true)
        )
        .wave()
    );
    assert!(restore(&base, &rows).wave());
    let mut empty = QueueOrder::default();
    assert_eq!(empty.previous(), None);
    assert_eq!(empty.next(1, true, |_| true), None);
    assert_eq!(empty.slot(), None);
    empty.rebase(&rows, 0, None);
    assert_eq!(empty.ids(), [0, 1, 2, 3]);
}

#[test]
fn preview_previous_and_repeat_preserve_three_shuffle_cycles() {
    for n in 1..=36 {
        let rows: Vec<_> = (0..n).map(song).collect();
        let mut order = QueueOrder::new(&rows, n - 1, true, &Value::Null);
        for _ in 0..3 {
            let mut seen = HashSet::from([order.slot().unwrap()]);
            if n > 2 {
                let i = (order.slot().unwrap() + 2) % n;
                order.select(i, "jump", false);
                seen.insert(i);
            }
            while seen.len() < n {
                let planned = order.next(0, false, |_| true).unwrap();
                assert_eq!(order.next(0, false, |_| true), Some(planned));
                assert_eq!(
                    restore(&order, &rows).next(0, false, |_| true),
                    Some(planned)
                );
                assert!(seen.insert(planned));
                let from = order.slot().unwrap();
                order.select(planned, "next", false);
                assert_eq!(order.previous(), Some(from));
                order.select(from, "back", false);
                assert_eq!(order.next(0, true, |_| true), Some(planned));
                order.select(planned, "next", false);
            }
            assert_eq!(order.next(0, false, |_| true), None);
            assert_eq!(order.next(2, true, |_| true), order.slot());
            let next = order.next(1, true, |_| true).unwrap();
            assert_eq!(order.next(1, true, |_| true), Some(next));
            if n > 1 {
                assert_ne!(Some(next), order.slot());
            }
            order.select(next, "next", false);
        }
    }
}

#[test]
fn skipped_loads_never_enter_back_history() {
    let rows: Vec<_> = (0..3).map(song).collect();
    let mut order = QueueOrder::new(&rows, 0, true, &Value::Null);
    order.select(1, "next", true);
    let mut restored = restore(&order, &rows);
    restored.select(2, "next", true);
    restored.set_heard(true);
    assert_eq!(restored.previous(), Some(0));
    restored.rebase(&[song(2), song(0), song(2)], 2, None);
    assert_eq!(restored.occurrence(), Some(2));
    assert_eq!(restored.previous(), Some(1));
}

#[test]
fn manual_before_radio_then_clear_automatic_only() {
    let mut rows: Vec<_> = (0..3).map(song).collect();
    let mut order = QueueOrder::new(&rows, 0, true, &Value::Null);
    for (batch, radio) in [
        (vec![song(10), song(11), song(12)], false),
        (vec![song(100), song(101)], true),
    ] {
        let edit = insert_batch(&mut rows, 0, &batch, radio, false).unwrap();
        edit.rebase(&mut order, &rows);
        for i in edit.start..edit.end {
            order.prioritize(i, true);
        }
    }
    let mut cleared = order.clone();
    assert_eq!(cleared.clear(true), vec![0, 1, 2, 3, 6, 7]);
    assert_eq!(cleared.next(0, false, |_| false), Some(1));
    for id in ["10", "11", "12", "100", "101"] {
        let i = order.next(0, false, |_| true).unwrap();
        assert_eq!(rows[i]["id"], id);
        assert_eq!(restore(&order, &rows).next(0, false, |_| true), Some(i));
        order.select(i, "next", false);
    }
    let back = order.previous().unwrap();
    order.select(back, "back", false);
    let kept = order.clear(false);
    assert_eq!(order.next(0, false, |_| true), None);
    assert_eq!(rows[kept[order.slot().unwrap()]]["id"], "100");
}

#[test]
fn long_wave_retains_manual_items_and_new_edits_win() {
    let mut hand = song(2);
    hand["queuedByHand"] = json!(true);
    let mut rows = vec![song(1), hand.clone()];
    let mut order = QueueOrder::new(&rows, 1, false, &Value::Null);
    for i in 0..1800 {
        let index = order.slot().unwrap();
        let edit = continue_queue(&mut rows, index, &[song(100 + i)], "wave", false).unwrap();
        edit.rebase(&mut order, &rows);
        order.select(edit.index, "next", false);
        assert!(rows.len() <= 201);
        assert_eq!(rows[1], hand);
        assert_eq!(order.ids()[1], 1);
    }
    let before = rows.clone();
    let edit = continue_queue(&mut rows, 0, &[song(99)], "wave", true).unwrap();
    assert_eq!(rows, before);
    assert_eq!(edit.index, 1);
    assert!(edit.source.is_empty());
}

#[test]
fn cancellable_capture_checks_batches_and_preserves_utf16_checkpoint_identity() {
    use std::cell::Cell;
    let rows: Vec<_> = (0..2050)
        .map(|i| {
            if i == 512 || i == 1535 {
                json!({"id":format!("🔊-тест-{i}"),"file":"путь"})
            } else {
                json!({"id":i.to_string(),"file":"marker"})
            }
        })
        .collect();
    let mut baseline = QueueOrder::new(&rows, 100, true, &Value::Null);
    baseline.prioritize(512, true);
    baseline.select(1535, "next", false);
    let saved = baseline.snapshot(false);
    let calls = Cell::new(0);
    let rebuilt = QueueOrder::new_cancellable(&rows, 1535, true, &saved, || {
        calls.set(calls.get() + 1);
        true
    })
    .unwrap();
    assert_eq!(calls.get(), 1 + rows.len().div_ceil(512) + 1);
    assert_eq!(rebuilt.snapshot(false), saved);
    for stop in 1..=calls.get() {
        let current = Cell::new(0);
        let aborted = QueueOrder::new_cancellable(&rows, 1535, true, &saved, || {
            current.set(current.get() + 1);
            current.get() < stop
        });
        assert!(aborted.is_none());
        assert_eq!(current.get(), stop);
    }
}

#[test]
fn one_hundred_thousand_unique_steps_and_compact_snapshot() {
    let rows: Vec<_> = (0..100_000)
        .map(|id| json!({"id":id.to_string()}))
        .collect();
    let mut order = QueueOrder::new(&rows, 85032, true, &Value::Null);
    drop(rows);
    let mut visited = vec![false; 100_000];
    visited[85032] = true;
    for _ in 1..visited.len() {
        let next = order.next(0, true, |_| true).unwrap();
        assert!(!visited[next]);
        visited[next] = true;
        order.select(next, "next", false);
    }
    assert_eq!(order.next(0, true, |_| true), None);
    let checkpoint = order.snapshot(false);
    assert_eq!(checkpoint["past"].as_array().unwrap().len(), 1024);
    let bytes = checkpoint.to_string().len();
    assert!(bytes < 75000, "snapshot {bytes} bytes");
}
