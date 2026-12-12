fn main() {
    tauri_build::build();

    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows")
        && std::env::var("CARGO_CFG_TARGET_ENV").as_deref() == Ok("msvc")
    {
        let out_dir = std::env::var("OUT_DIR").expect("Cargo sets OUT_DIR");
        println!("cargo:rustc-link-search=native={out_dir}");
    }
}
