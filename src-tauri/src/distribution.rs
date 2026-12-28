const RELEASES: &str = "https://github.com/kyomi-ml/Luma/releases";

// The renderer may choose a published version, never a URL, executable or arbitrary path.
pub fn url(kind: &str, version: Option<&str>) -> Option<String> {
    let Some(version) = version else {
        return (kind == "releases").then(|| format!("{RELEASES}/latest"));
    };
    let mut parts = version.split('.');
    let major = parts.next()?.parse::<u8>().ok()?;
    let minor = parts.next()?.parse::<u8>().ok()?;
    let patch = parts.next()?.parse::<u16>().ok()?;
    if version != format!("{major}.{minor}.{patch}") {
        return None;
    }
    let brand = if (major, minor, patch) >= (3, 2, 2) {
        "Luma"
    } else {
        "noctlume"
    };
    match kind {
        "msi" => Some(format!(
            "{RELEASES}/download/v{version}/{brand}-{version}-x64.msi"
        )),
        "releases" => Some(format!("{RELEASES}/tag/v{version}")),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_canonical_msi_versions() {
        assert_eq!(url("releases", None).unwrap(), format!("{RELEASES}/latest"));
        assert_eq!(
            url("releases", Some("3.0.1")).unwrap(),
            format!("{RELEASES}/tag/v3.0.1")
        );
        assert_eq!(
            url("msi", Some("3.0.1")).unwrap(),
            format!("{RELEASES}/download/v3.0.1/noctlume-3.0.1-x64.msi")
        );
        assert_eq!(
            url("msi", Some("3.2.1")).unwrap(),
            format!("{RELEASES}/download/v3.2.1/noctlume-3.2.1-x64.msi")
        );
        assert_eq!(
            url("msi", Some("3.2.2")).unwrap(),
            format!("{RELEASES}/download/v3.2.2/Luma-3.2.2-x64.msi")
        );
        assert!(url("msi", None).is_none());
        assert!(url("exe", Some("3.0.1")).is_none());
        assert!(url("msi", Some("255.255.65535")).is_some());
        for v in [
            "3.0",
            "03.0.1",
            "3.0.1?x",
            "3.0.+1",
            "3.0.1/other",
            "3.0.1-beta",
            "3.0.1.1",
            "256.0.0",
            "0.256.0",
            "0.0.65536",
        ] {
            assert!(url("msi", Some(v)).is_none());
            assert!(url("releases", Some(v)).is_none());
        }
    }
}
