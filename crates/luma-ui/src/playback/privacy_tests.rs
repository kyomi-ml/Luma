use crate::{Event, Luma, Request};
use serde_json::{Value, json};

fn existing(private: bool, epoch: u64) -> Luma {
    let mut app = Luma::with_context(Default::default(), Default::default());
    app.install(&mut json!({
        "profile":{"epoch":epoch, "owner":epoch},
        "data":{"settings":{"privateMode":private, "releaseSeen":env!("CARGO_PKG_VERSION")},
            "queue":[{"id":"A","seconds":120}],"position":0,"resume":{"id":"A","time":40}}
    }))
    .unwrap();
    app.requests();
    app
}

fn writes(app: &mut Luma) -> Vec<Request> {
    app.requests()
        .into_iter()
        .filter(|r| r.name == "storageWrite")
        .collect()
}

fn no_playback(writes: &[Request]) {
    for r in writes {
        for key in ["queue", "queueOrder", "position", "resume"] {
            assert!(
                r.args[0].get(key).is_none() && !r.fields.contains_key(key),
                "{key} must stay off disk"
            );
        }
    }
}

#[test]
fn private_startup_keeps_the_existing_public_resume_even_if_privacy_is_turned_off() {
    for disable in [false, true] {
        let mut a = existing(true, 4);
        assert_eq!(a.player.elapsed, 0.);
        if disable {
            a.set("privateMode", json!(false));
        }
        a.close();
        no_playback(&writes(&mut a));
    }
}

#[test]
fn private_queue_edits_ticks_and_close_never_save_the_hidden_play() {
    let mut a = existing(false, 4);
    assert_eq!(a.player.elapsed, 40.);
    a.set("privateMode", json!(true));
    a.play_rows(json!([{"id":"B","seconds":90}]), 0, false);
    a.enqueue(vec![json!({"id":"C","seconds":60})], true);
    a.position(17.);
    a.checkpoint();
    a.after_save(|_| {});
    let saved = writes(&mut a);
    assert_eq!(saved.len(), 1);
    assert_eq!(saved[0].args[0]["settings"]["privateMode"], true);
    no_playback(&saved);
    a.receive(Event::Result(saved[0].id, Ok(Value::Null)));
    a.set("privateMode", json!(false));
    a.control("pause");
    a.close();
    no_playback(&writes(&mut a));
}

#[test]
fn pending_public_queue_survives_private_edits_and_retry_before_profile_switch() {
    for in_flight in [false, true] {
        let mut a = existing(false, 4);
        a.play_rows(json!([{"id":"public","seconds":90}]), 0, false);
        a.position(19.);
        let failed = in_flight.then(|| {
            a.after_save(|_| {});
            writes(&mut a).pop().unwrap()
        });
        a.set("privateMode", json!(true));
        a.play_rows(json!([{"id":"hidden"},{"id":"hidden-2"}]), 1, false);
        if let Some(failed) = failed {
            a.receive(Event::Result(
                failed.id,
                Err("simulated failure".to_owned()),
            ));
            assert!(a.storage.failed.take().is_some());
        }
        a.switch_profile("chooseLocal", json!([8]));
        let saved = writes(&mut a).pop().unwrap();
        assert_eq!(saved.epoch, 4);
        assert_eq!(saved.args[0]["queue"][0]["id"], "public");
        assert_eq!(saved.args[0]["queueOrder"]["slot"], 0);
        assert_eq!(saved.args[0]["position"], 0);
        assert_eq!(saved.args[0]["resume"]["time"], 19.);
        a.receive(Event::Result(saved.id, Ok(Value::Null)));
        let change = a
            .requests()
            .into_iter()
            .find(|r| r.name == "chooseLocal")
            .unwrap();
        a.receive(Event::Result(change.id, Ok(Value::Null)));
        let open = a.requests().into_iter().find(|r| r.name == "open").unwrap();
        a.receive(Event::Result(
            open.id,
            Ok(json!({
                "profile":{"epoch":5,"owner":8},
                "data":{"queue":[{"id":"other"}],"position":0,"resume":{"id":"other","time":23}}
            })),
        ));
        assert_eq!(a.player.active["id"], "other");
        a.close();
        let second = writes(&mut a).pop().unwrap();
        assert_eq!(second.epoch, 5);
        assert!(second.args[0].get("queue").is_none());
        assert_eq!(second.args[0]["resume"]["id"], "other");
    }
}

#[test]
fn a_new_public_start_saves_both_the_queue_and_position_after_private_listening() {
    let mut a = existing(false, 4);
    a.set("privateMode", json!(true));
    a.play_rows(json!([{"id":"B"},{"id":"C","seconds":60}]), 0, false);
    a.set("privateMode", json!(false));
    a.select_slot(1, 0.);
    a.position(14.);
    a.close();
    let saved = writes(&mut a).pop().unwrap();
    assert_eq!(saved.args[0]["queue"][1]["id"], "C");
    assert_eq!(saved.args[0]["position"], 1);
    assert_eq!(saved.args[0]["queueOrder"]["slot"], 1);
    assert_eq!(saved.args[0]["resume"]["id"], "C");
    assert_eq!(saved.args[0]["resume"]["time"], 14.);
}

#[test]
fn restarting_the_same_private_slot_in_public_also_writes_the_order() {
    let mut a = existing(false, 4);
    a.set("privateMode", true.into());
    a.play_rows(json!([{"id":"B"}, {"id":"C","seconds":60}]), 1, true);
    a.set("privateMode", false.into());
    a.select_slot(1, 0.);
    a.close();
    let saved = writes(&mut a).pop().unwrap();
    assert_eq!(saved.args[0]["queueOrder"]["slot"], 1);
    assert_eq!(saved.args[0]["queueOrder"]["wave"], true);
    assert_eq!(saved.args[0]["queue"][1]["id"], "C");
}

#[test]
fn private_play_cannot_replace_the_pending_shared_public_queue() {
    let mut app = existing(false, 4);
    app.play_rows(json!(vec![json!({"id":"public"}); 300]), 42, false);
    let public = app.data.snapshot("queue").unwrap();
    app.set("privateMode", true.into());
    app.play_rows(json!(vec![json!({"id":"hidden"}); 500]), 99, false);
    app.close();
    let saved = writes(&mut app).pop().unwrap();
    assert!(std::sync::Arc::ptr_eq(&public, &saved.fields["queue"]));
    assert_eq!(saved.fields["queueOrder"]["slot"], 42);
    assert_eq!(saved.args[0]["position"], 42);
    app.receive(Event::Result(saved.id, Ok(Value::Null)));
    assert!(app.storage.public_checkpoint.is_none());
}
