fn main() {
    println!("cargo:rerun-if-changed=app.manifest");
    println!("cargo:rerun-if-changed=icon.ico");
    embed_resource::compile("app.rc", embed_resource::NONE).manifest_required().unwrap();
    if std::env::var("CARGO_CFG_TARGET_ENV").as_deref() == Ok("msvc") {
        let dir = std::env::var("CARGO_MANIFEST_DIR").unwrap();
        // Usadas só em diálogos (abrir, fonte, imprimir) e ao soltar arquivos: carregar sob demanda.
        println!("cargo:rustc-link-arg-bins=/DELAYLOAD:comdlg32.dll");
        println!("cargo:rustc-link-arg-bins=/DELAYLOAD:shell32.dll");
        println!("cargo:rustc-link-arg-bins=delayimp.lib");
        println!("cargo:rustc-link-arg-bins=/MANIFEST:EMBED");
        println!("cargo:rustc-link-arg-bins=/MANIFESTINPUT:{dir}\\app.manifest");
    }
}
