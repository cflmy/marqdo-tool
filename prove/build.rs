//! Embed the release source commit when the build supplies it.
//!
//! `marqdo-prove --build-info` reports the exact product identity so release
//! evidence and user diagnostics can name the tested commit. A development
//! build honestly reports `null` instead of guessing.

fn main() {
    println!("cargo:rerun-if-env-changed=MARQDO_BUILD_SOURCE_SHA");
    let Ok(sha) = std::env::var("MARQDO_BUILD_SOURCE_SHA") else {
        return;
    };
    let sha = sha.trim();
    let valid = sha.len() == 40
        && sha
            .chars()
            .all(|ch| ch.is_ascii_hexdigit() && !ch.is_ascii_uppercase());
    if valid {
        println!("cargo:rustc-env=MARQDO_BUILD_SOURCE_SHA={sha}");
    } else {
        println!(
            "cargo:warning=MARQDO_BUILD_SOURCE_SHA is not a full lowercase 40-hex commit; \
             --build-info will not claim a source commit"
        );
    }
}
