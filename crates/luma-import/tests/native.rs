use luma_import::{call, call_with_lists};
use serde_json::{Value, json};

#[test]
fn desktop_review_uses_compact_catalog_and_originals() {
    let rows = json!([
      {"title":"First","artist":"Alpha","position":0},
      {"title":"Second","artist":"Beta","position":1},
      {"title":"Third","artist":"Other","position":2}
    ]);
    let catalog = json!([
      {"id":"local-0","file":"a","title":"First","artist":"Alpha"},
      {"id":5,"title":"Second","artist":"Beta"}
    ]);
    let originals = json!({"tracks":[{"id":2},{"id":5},{"id":7,"unavailable":true}]});
    let out = call(
        "reviewPlaylist",
        &[
            json!({"rows":rows,"sourceKey":"a".repeat(64)}),
            catalog,
            json!([]),
            originals,
        ],
    )
    .unwrap();
    assert_eq!(out["entries"][0]["track"], 1);
    assert_eq!(out["entries"][0]["candidates"][0]["id"], 2);
    assert_eq!(out["entries"][1]["track"]["id"], 5);
    assert_eq!(out["entries"][1]["candidates"], json!([{"id":5}]));
    assert!(out["entries"][2]["track"].is_null());
    assert_eq!(
        call("group", &[out["entries"][0].clone()]).unwrap(),
        "ready"
    );
}

#[test]
fn shared_playlists_are_read_only_and_resolve_only_unique_targets() {
    let list = json!({"title":"Set","id":"one","tracks":[{"id":1},{"id":3}]});
    let lists = json!([list]);
    let source = "e".repeat(64);
    let review = [
        json!({"sourceKey":source,"rows":[{},{},{}]}),
        json!([]),
        Value::Null,
        Value::Null,
    ];
    let mut inline = review.clone();
    inline[2] = lists.clone();
    assert_eq!(
        call_with_lists("reviewPlaylist", &review, &lists).unwrap(),
        call("reviewPlaylist", &inline).unwrap()
    );
    assert!(call_with_lists("reviewPlaylist", &inline, &lists).is_err());
    assert!(call_with_lists("reviewPlaylist", &review, &json!({})).is_err());
    assert!(call_with_lists("parsePlaylist", &review, &lists).is_err());
    let args = [
        json!({"title":"Set","id":"two","tracks":[{"id":1},{"id":2},{"id":3}]}),
        json!({"source":source,"slots":"+++","targetId":"one","legacy":true}),
        Value::Null,
        false.into(),
    ];
    let out = call_with_lists("checkImport", &args, &lists).unwrap();
    assert_eq!(out["added"], 1);
    assert_eq!(out["list"]["id"], "one");
    assert_eq!(out["list"]["tracks"], args[0]["tracks"]);
    assert_eq!(lists, json!([list]));
    for changed in [json!([]), json!([list, list])] {
        assert_eq!(
            call_with_lists("checkImport", &args, &changed).unwrap()["changed"],
            true
        );
    }
    let mut inline = args;
    inline[2] = lists;
    assert!(call("checkImport", &inline).is_err());
}

#[test]
fn desktop_checks_duplicates_legacy_and_conflicting_retries() {
    let a = json!({"id":"first","title":"Title","tracks":[{"id":1},{"id":3}]});
    let b = json!({"id":"next","title":"Title","tracks":[{"id":1},{"id":2},{"id":3}]});
    let source = "a".repeat(64);
    let options = json!({"source":source,"slots":"+++"});
    let check = |draft: &Value, opt: &Value, old: &Value, copy: bool| {
        call(
            "checkImport",
            &[draft.clone(), opt.clone(), old.clone(), json!(copy)],
        )
        .unwrap()
    };
    let existing = json!([a]);
    assert_eq!(check(&a, &Value::Null, &existing, false)["duplicate"], true);
    assert_eq!(check(&a, &Value::Null, &existing, true)["list"], a);
    let prior = check(&b, &options, &existing, false);
    assert_eq!(prior["legacy"]["list"], a);
    let legacy = json!({"source":source,"slots":"+++","target":a,"legacy":true});
    let done = check(&b, &legacy, &existing, false);
    assert_eq!(done["list"]["id"], "first");
    assert_eq!(done["list"]["tracks"], b["tracks"]);
    assert_eq!(done["added"], 1);
    let partial = check(
        &a,
        &json!({"source":source,"slots":"+?-+"}),
        &json!([]),
        false,
    )["list"]
        .clone();
    let preview = call(
        "reviewPlaylist",
        &[
            json!({"rows":[{},{},{},{}],"sourceKey":source}),
            json!([]),
            json!([partial]),
        ],
    )
    .unwrap();
    assert_eq!(preview["entries"][0]["saved"], true);
    assert_eq!(preview["entries"][0]["track"]["id"], 1);
    assert_eq!(preview["entries"][2]["excluded"], true);
    let retry = json!({"source":source,"slots":"++-+","target":partial});
    assert_eq!(check(&b, &retry, &json!([partial]), true)["list"], b);
    assert_eq!(
        check(&b, &retry, &json!([partial]), false)["list"]["importProgress"]["slots"],
        "++-+"
    );
    assert_eq!(check(&b, &retry, &json!([]), false)["changed"], true);
    assert_eq!(
        check(&b, &retry, &json!([partial, partial]), false)["changed"],
        true
    );
}
