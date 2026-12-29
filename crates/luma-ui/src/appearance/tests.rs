use super::*;

fn app() -> Luma {
    let mut app = Luma::with_context(Context::default(), Default::default());
    app.epoch = 13;
    app.ready = true;
    app.nav.page = "settings".into();
    app.nav.prefs = "look".into();
    app.temp["startupMs"] = json!({"profile":8,"library":12,"storage":5,"total":25});
    app.appearance_init();
    app.appearance_painted();
    app
}
#[test]
fn theme_roundtrip_only_accepts_optical_fields_and_known_layouts() {
    let settings = json!({"silver":"black","frost":77,"glass":49,"shimmer":25,"grain":35,
        "density":"compact","uiScale":130,"device":"private","materialId":"private","privateMode":true});
    let home =
        json!({"order":["lists","recent"],"hidden":["wave"],"start":"lists","extra":"private"});
    let theme = theme::export(&settings, &home);
    assert!(!theme.to_string().contains("private"));
    assert_eq!(theme["type"], "noctlume.theme");
    assert_eq!(theme["home"]["start"], "library");
    assert_eq!(theme["look"].as_object().unwrap().len(), 7);
    assert_eq!(theme::import(&theme), Some(theme.clone()));
    for (field, invalid) in [
        ("glass", json!(101)),
        ("silver", json!("red")),
        ("frost", json!(-1)),
        ("uiScale", json!(140)),
        ("shimmer", json!(0.5)),
        ("secret", json!("x")),
    ] {
        let mut bad = theme.clone();
        bad["look"][field] = invalid;
        assert!(theme::import(&bad).is_none());
    }
    let mut bad = theme.clone();
    bad["home"]["order"][0] = json!("recent");
    assert!(theme::import(&bad).is_none());
    let saved = json!([{"name":"a","theme":theme},{"name":"a","theme":theme},
        {"name":"invalid","theme":bad},{"name":"  ","theme":theme}]);
    assert_eq!(theme::collection(&saved).len(), 1);
    let library = theme::preset(&home, "library");
    assert_eq!(library["order"][0], "resume");
    assert_eq!(library["order"][1], "files");
    assert_eq!(library["hidden"], json!(["wave"]));
    assert_eq!(theme::preset(&library, "discover")["hidden"], json!([]));
}
#[test]
fn preview_changes_are_reversible_and_never_serialize_paths() {
    let mut app = app();
    app.data["settings"]["materialId"] = json!("preserved");
    let source = app.theme_snapshot();
    let mut chosen = source.clone();
    chosen["look"]["density"] = json!("relaxed");
    chosen["home"] = theme::preset(&chosen["home"], "library");
    app.preview_theme(Some(chosen.clone()));
    assert_eq!(app.spacing_ratio(), 1.24);
    assert_eq!(app.theme_snapshot(), source);
    app.apply_theme(&chosen, false);
    assert_eq!(app.theme_snapshot(), chosen);
    assert_eq!(app.settings()["materialId"], "preserved");
    assert_eq!(app.appearance.theme.prior, Some(source.clone()));
    app.apply_theme(&source, true);
    assert!(app.appearance.theme.prior.is_none());
    assert_eq!(app.theme_snapshot(), source);
}
#[test]
fn timeline_limits_preserve_recent_samples_and_skip_hidden_intervals() {
    let start = Instant::now();
    let mut r = recorder::Recorder::new(start, json!({"evictions":7}), &Value::Null);
    let at = |ms| start + Duration::from_millis(ms);
    r.frame(at(0), 0, Some("navigation"));
    r.frame(at(10), 1, None);
    r.frame(at(13), 1, None);
    r.frame(at(35), 2, None);
    r.suspend();
    r.frame(at(30_000), 3, Some("do-not-export"));
    r.frame(at(30_020), 4, None);
    for n in [-1., 5., 8., 12., 60_001., f64::NAN] {
        r.input(n)
    }
    let sample = r.finish(
        at(60_000),
        &json!({"evictions":10,"path":"never-share"}),
        &json!({"name":"never-share"}),
    );
    assert_eq!(sample["durationMs"], 60_000);
    assert_eq!(sample["framesMs"]["count"], 3);
    assert_eq!(sample["framesMs"]["p50"], 20.);
    assert_eq!(sample["framesMs"]["p95"], 25.);
    assert_eq!(sample["inputMs"]["p50"], 8.);
    assert_eq!(sample["covers"]["evictions"], 3);
    assert_eq!(sample["worstMs"]["navigation"], 25.);
    assert_eq!(sample["worstMs"]["other"], 20.);
    assert!(!sample.to_string().contains("never-share"));
    assert!(!sample.to_string().contains("do-not-export"));
    let mut many = recorder::Readings::default();
    for _ in 0..10 {
        many.push(80.);
    }
    for _ in 0..20_000 {
        many.push(10.);
    }
    let report = many.snapshot();
    assert_eq!(report["count"], 20_000);
    assert_eq!(report["max"], 10.);
}
#[test]
fn private_counters_and_power_saving_are_opt_in() {
    let raw = json!({"workingSetBytes":42,"privateBytes":-1,"user":"secret"});
    let data = recorder::memory(&raw);
    assert!(data["privateBytes"].is_null());
    assert!(data["browserBytes"].is_null());
    assert_eq!(data["workingSetBytes"], 42);
    assert!(data.get("user").is_none());
    let mut app = app();
    let commands = app.requests();
    assert!(
        commands
            .iter()
            .all(|r| !matches!(r.name.as_str(), "appearance.memory" | "resourceHint"))
    );
    assert!(!app.recording() && !app.eco_mode());
    let mut settings = app.settings().clone();
    let hint = json!({"battery":true,"fullscreen":true});
    assert_eq!(recorder::reason(&settings, &hint, true), "preview");
    settings["batterySaver"] = json!(true);
    assert_eq!(recorder::reason(&settings, &hint, true), "battery");
    settings["fullscreenSaver"] = json!(true);
    assert_eq!(recorder::reason(&settings, &hint, true), "fullscreen");
    settings["eco"] = json!(true);
    assert_eq!(recorder::reason(&settings, &hint, false), "manual");
}
#[test]
fn background_upload_checks_profile_and_id_and_maintains_cover_aspect() {
    let mut app = app();
    app.data["settings"]["materialId"] = json!("local");
    let frame = |epoch, id: &str| Wallpaper {
        epoch,
        id: id.into(),
        preview: false,
        video: false,
        image: ColorImage::filled([10, 5], Color32::WHITE),
    };
    app.wallpaper(frame(12, "local"));
    app.wallpaper(frame(13, "other"));
    assert_eq!(app.appearance.material.bytes(), 0);
    app.wallpaper(frame(13, "local"));
    assert_eq!(app.appearance.material.bytes(), 200);
    let uv = material::cover_uv(vec2(1000., 500.), vec2(100., 100.));
    assert_eq!(uv.min, pos2(0.25, 0.));
    assert_eq!(uv.max, pos2(0.75, 1.));
    assert_eq!(
        material::tone(1., 50.),
        (Color32::from_gray(204), Color32::BLACK)
    );
    assert_eq!(material::tone(0., 50.), (Color32::BLACK, Color32::WHITE));
}
#[test]
fn headless_settings_render_without_saving_or_opening_a_window() {
    for width in [318., 510., 950.] {
        let mut app = app();
        let initial = app.settings().clone();
        app.requests();
        let context = app.context.clone();
        for en in [false, true] {
            crate::kit::appearance(en, false, false);
            let input = RawInput {
                screen_rect: Some(rect(0., 0., width, 3800.)),
                ..Default::default()
            };
            let _ = context.run(input, |ctx| {
                CentralPanel::default().frame(Frame::NONE).show(ctx, |ui| {
                    app.appearance_view(ui);
                    app.performance_view(ui);
                    assert!(
                        ui.min_rect().right() <= width + 2.,
                        "Width {width} exceeded by {:?}",
                        ui.min_rect()
                    );
                });
            });
        }
        assert_eq!(app.settings(), &initial);
        assert!(app.requests().is_empty());
    }
    crate::kit::appearance(false, true, false);
}
