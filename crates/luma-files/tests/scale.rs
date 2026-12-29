//! Run explicitly when changing scan or comparison performance. The directory
//! is private, synthetic, and removed by TempDir after this test.
use luma_files::{Files, Library};
use serde_json::{Value, json};
use std::{fs, time::Instant};

#[tokio::test]
#[ignore = "creates 100,001 synthetic file entries"]
async fn folder_and_manifest_above_100k() {
    const COUNT: usize = 100_001;
    let sandbox = tempfile::Builder::new()
        .prefix("luma-scale-")
        .tempdir()
        .unwrap();
    let root = sandbox.path();
    let lib = Library::new(root.into(), Files::default());
    let started = Instant::now();
    for index in 0..COUNT {
        let directory = root.join(format!("{:03}", index / 1_000));
        if index % 1_000 == 0 {
            fs::create_dir(&directory).unwrap();
        }
        // Directory listing only. No audio decoding and no user's library.
        fs::write(directory.join(format!("Трек-{index:06}.wav")), [0]).unwrap();
    }
    eprintln!(
        "{} directory entries created in {:?}",
        COUNT,
        started.elapsed()
    );
    let start = Instant::now();
    let mut list = lib
        .call_owned(
            "__folder",
            vec![json!("list"), json!({"id":"scale","root":root,"known":[]})],
            None,
        )
        .await
        .unwrap();
    let Value::Array(paths) = list["paths"].take() else {
        panic!("no paths")
    };
    assert_eq!(paths.len(), COUNT);
    assert_eq!(list["skipped"], 0);
    assert!(paths.windows(2).all(|p| p[0].as_str() < p[1].as_str()));
    eprintln!("listing + sorting {:?}", start.elapsed());
    let mut work = json!({"id":"scale","mode":"add","known":[]});
    work["candidates"] = Value::Array(
        paths
            .into_iter()
            .enumerate()
            .map(|(slot, path)| json!({"path":path,"slot":slot}))
            .collect(),
    );
    let start = Instant::now();
    let result = lib
        .call_owned("__folder", vec![json!("compare"), work], None)
        .await
        .unwrap();
    let proposals = result["proposed"].as_array().unwrap();
    assert_eq!(proposals.len(), COUNT);
    assert_eq!(proposals[COUNT - 1]["slot"], COUNT - 1);
    eprintln!("comparison {:?}", start.elapsed());
}
