#![cfg(feature = "js-parity")]
use serde_json::Value;
use std::process::Command;

fn same(a: &Value, b: &Value) -> bool {
    match (a, b) {
        (Value::Number(x), Value::Number(y)) => {
            (x.as_f64().unwrap() - y.as_f64().unwrap()).abs() < 1e-8
        }
        (Value::Array(a), Value::Array(b)) => {
            a.len() == b.len() && a.iter().zip(b).all(|(a, b)| same(a, b))
        }
        (Value::Object(a), Value::Object(b)) => {
            a.len() == b.len() && a.iter().all(|(k, v)| b.get(k).is_some_and(|y| same(v, y)))
        }
        _ => a == b,
    }
}
#[test]
fn matches_javascript_reference() {
    let mut node = Command::new("node");
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x08000000;
        node.creation_flags(CREATE_NO_WINDOW);
    }
    let output = node
        .current_dir(env!("CARGO_MANIFEST_DIR"))
        .arg("tests/reference.mjs")
        .output()
        .expect("node required only by js-parity");
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let samples: Vec<Value> = serde_json::from_slice(&output.stdout).unwrap();
    let mut failures = 0;
    for (i, sample) in samples.iter().enumerate() {
        let name = sample["name"].as_str().unwrap();
        let args = sample["args"].as_array().unwrap();
        let value = luma_discovery::call(name, args);
        let ok = match &value {
            Ok(v) => sample.get("error").is_none() && same(v, &sample["value"]),
            Err(message) => sample["error"] == *message,
        };
        if !ok {
            failures += 1;
            if failures <= 5 {
                let query = &args[0]["query"];
                let expected = sample.get("error").unwrap_or(&sample["value"]).to_string();
                eprintln!(
                    "case {i} {name} {query} expected {} got {}",
                    expected.chars().take(500).collect::<String>(),
                    format!("{value:?}").chars().take(500).collect::<String>()
                );
            }
        }
    }
    println!("{} deterministic JS reference comparisons", samples.len());
    assert!(samples.len() > 260);
    assert_eq!(failures, 0);
}
