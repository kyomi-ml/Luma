//! Consume public SDK defaults from the pinned MIT dependency at build time.
//! No target-side JavaScript, user storage or environment credentials are read.
use std::{
    env, fs,
    path::{Path, PathBuf},
};

fn main() {
    let package =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../node_modules/@dvxch/yandex-music");
    let manifest = package.join("package.json");
    println!("cargo:rerun-if-changed={}", manifest.display());
    let json = fs::read_to_string(manifest)
        .expect("Run npm ci --ignore-scripts in the Luma checkout before building luma-catalog");
    assert!(
        json.contains("\"version\": \"0.4.3\"") && json.contains("\"license\": \"MIT\""),
        "Inspect SDK changes before updating the Luma compatibility layer"
    );
    let mut constants = String::new();
    for (file, names) in [
        (
            "methods/deviceAuth.ts",
            &["DEFAULT_CLIENT_ID", "DEFAULT_CLIENT_SECRET"][..],
        ),
        ("request.ts", &["DEFAULT_CLIENT_HEADER", "USER_AGENT"]),
        (
            "signRequest.ts",
            &["DEFAULT_SIGN_KEY", "DESKTOP_SIGN_KEY", "DESKTOP_CLIENT"],
        ),
        ("models/track/extras.ts", &["SIGN_SALT"]),
    ] {
        let path = package.join("src").join(file);
        println!("cargo:rerun-if-changed={}", path.display());
        let source = fs::read_to_string(path).expect("Missing SDK source");
        for name in names {
            let prefix = format!("const {name} = '");
            let value = source
                .lines()
                .find_map(|line| {
                    line.strip_prefix("export ")
                        .unwrap_or(line)
                        .strip_prefix(&prefix)?
                        .strip_suffix("';")
                })
                .expect("SDK default missing");
            assert!(
                !value.is_empty()
                    && value.len() <= 256
                    && value.is_ascii()
                    && !value.contains('\\'),
                "Unexpected SDK default format"
            );
            constants.push_str(&format!("pub(crate) const {name}: &str = {value:?};\n"));
        }
    }
    fs::write(
        PathBuf::from(env::var_os("OUT_DIR").unwrap()).join("sdk.rs"),
        constants,
    )
    .expect("Cannot generate SDK compatibility defaults");
}
