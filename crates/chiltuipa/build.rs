// What `chiltuipa --version` shows: the version and the commit the package build sets
// (CHILTUIPA_VERSION, CHILTUIPA_COMMIT), else the crate's version and "unknown".
fn main() {
    for name in ["CHILTUIPA_VERSION", "CHILTUIPA_COMMIT"] {
        println!("cargo:rerun-if-env-changed={name}");
    }
    let set = |name: &str, fallback: &str| std::env::var(name).ok().map(|v| v.trim().to_owned()).filter(|v| !v.is_empty()).unwrap_or_else(|| fallback.into());
    println!("cargo:rustc-env=CHILTUIPA_COMMIT={}", set("CHILTUIPA_COMMIT", "unknown"));
    println!("cargo:rustc-env=CHILTUIPA_VERSION={}", set("CHILTUIPA_VERSION", &std::env::var("CARGO_PKG_VERSION").unwrap_or_default()));
}
