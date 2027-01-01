use std::process::Command;

fn main() {
    println!("cargo:rerun-if-changed=assets/app.rc");
    println!("cargo:rerun-if-changed=assets/ozvyx-browser.ico");
    println!("cargo:rerun-if-changed=assets/ozvyx-browser.rgba");

    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows") {
        return;
    }
    if std::env::var("TARGET").unwrap_or_default().contains("gnu") {
        compile_gnu_resource();
    } else {
        embed_resource::compile("assets/app.rc", embed_resource::NONE)
            .manifest_optional()
            .unwrap();
    }
}

fn compile_gnu_resource() {
    let manifest = std::env::var("CARGO_MANIFEST_DIR").unwrap();
    let output = std::env::temp_dir().join(format!("ozvyx-browser-{}.res", std::process::id()));
    let status = Command::new("windres")
        .current_dir(manifest)
        .arg("--input")
        .arg("assets/app.rc")
        .arg("--output")
        .arg(&output)
        .arg("--output-format=coff")
        .status()
        .unwrap();
    assert!(
        status.success(),
        "windres failed to compile the application icon"
    );
    println!("cargo:rustc-link-arg-bins={}", output.display());
}
