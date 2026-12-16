fn main() {
    println!("cargo:rerun-if-env-changed=VESTA_SHARED_WHISPER");
    if std::env::var("VESTA_SHARED_WHISPER").as_deref() == Ok("1") {
        println!(
            "cargo:rustc-link-arg-bin=vesta=-Wl,--enable-new-dtags,-rpath,$ORIGIN/../lib/vesta"
        );
    }
    tauri_build::build()
}
