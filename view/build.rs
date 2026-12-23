//! Embed the release source commit when the build supplies it.
//!
//! `marqdo-view --version` reports the short product version; the long version
//! also names the exact source commit so MQDH/release records can bind a View
//! asset to the tested commit. A development build reports `dev` instead of
//! guessing.

fn valid_sha(value: &str) -> bool {
    value.len() == 40
        && value
            .chars()
            .all(|ch| ch.is_ascii_hexdigit() && !ch.is_ascii_uppercase())
}

fn git_head() -> Option<String> {
    let output = std::process::Command::new("git")
        .args(["rev-parse", "HEAD"])
        .output()
        .ok()?;
    if !output.status.success() {
        return None;
    }
    let value = String::from_utf8(output.stdout).ok()?.trim().to_string();
    valid_sha(&value).then_some(value)
}

fn main() {
    println!("cargo:rerun-if-env-changed=MARQDO_BUILD_SOURCE_SHA");
    println!("cargo:rerun-if-changed=.git/HEAD");
    let sha = std::env::var("MARQDO_BUILD_SOURCE_SHA")
        .ok()
        .map(|value| value.trim().to_string())
        .filter(|value| valid_sha(value))
        .or_else(|| {
            // A release build must name the exact checked-out commit. Debug
            // builds keep the honest `dev` marker instead of guessing.
            (std::env::var("PROFILE").as_deref() == Ok("release"))
                .then(git_head)
                .flatten()
        })
        .unwrap_or_else(|| "dev".to_string());
    println!("cargo:rustc-env=MARQDO_VIEW_SOURCE_SHA={sha}");
}
