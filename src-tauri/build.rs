fn main() {
    println!("cargo:rerun-if-env-changed=ARKREADER_BUILD_KIND");
    if let Ok(kind) = std::env::var("ARKREADER_BUILD_KIND") {
        assert_eq!(
            std::env::var_os("CARGO_FEATURE_VERIFICATION").is_some(),
            kind == "verification",
            "Native verification feature and frontend build kind must match"
        );
    }
    tauri_build::build()
}
