//! Embed the release source commit when the build supplies it.
//!
//! `marqdo-view --version` reports the short product version; the long version
//! also names the exact source commit so MQDH/release records can bind a View
//! asset to the tested commit. A development build reports `dev` instead of
//! guessing.

fn main() {
    println!("cargo:rerun-if-env-changed=MARQDO_BUILD_SOURCE_SHA");
    let sha = std::env::var("MARQDO_BUILD_SOURCE_SHA")
        .ok()
        .map(|value| value.trim().to_string())
        .filter(|value| {
            value.len() == 40
                && value
                    .chars()
                    .all(|ch| ch.is_ascii_hexdigit() && !ch.is_ascii_uppercase())
        })
        .unwrap_or_else(|| "dev".to_string());
    println!("cargo:rustc-env=MARQDO_VIEW_SOURCE_SHA={sha}");
}
