fn build_scintilla() {
    let root = std::path::Path::new("third_party/scintilla");
    println!("cargo:rerun-if-changed={}", root.display());
    let mut build = cc::Build::new();
    build.cpp(true).std("c++20").define("NO_CXX11_REGEX", None).define("NDEBUG", None).warnings(false);
    build.flag_if_supported("/utf-8").flag_if_supported("/EHsc");
    for dir in ["include", "src", "win32"] {
        build.include(root.join(dir));
    }
    for dir in ["src", "win32"] {
        for entry in std::fs::read_dir(root.join(dir)).unwrap() {
            let path = entry.unwrap().path();
            if path.extension().is_some_and(|e| e == "cxx") {
                build.file(path);
            }
        }
    }
    build.compile("scintilla");
    for lib in ["user32", "gdi32", "imm32", "ole32", "oleaut32", "advapi32"] {
        println!("cargo:rustc-link-lib={lib}");
    }
}

fn main() {
    build_scintilla();
    println!("cargo:rerun-if-changed=app.manifest");
    println!("cargo:rerun-if-changed=icon.ico");
    println!("cargo:rerun-if-changed=app.rc");
    let version = |name| format!("{name}={}", std::env::var(format!("CARGO_PKG_VERSION_{name}")).unwrap());
    let macros = [("VERSAO_MAIOR", "MAJOR"), ("VERSAO_MENOR", "MINOR"), ("VERSAO_CORRECAO", "PATCH")]
        .map(|(rc, cargo)| version(cargo).replacen(cargo, rc, 1));
    embed_resource::compile("app.rc", macros).manifest_required().unwrap();
    if std::env::var("CARGO_CFG_TARGET_ENV").as_deref() == Ok("msvc") {
        let dir = std::env::var("CARGO_MANIFEST_DIR").unwrap();
        // Usadas só em diálogos (abrir, fonte, imprimir), ao soltar arquivos, com imagens e na
        // consulta de versão nova:
        // carregar sob demanda.
        println!("cargo:rustc-link-arg-bins=/DELAYLOAD:gdiplus.dll");
        println!("cargo:rustc-link-arg-bins=/DELAYLOAD:comdlg32.dll");
        println!("cargo:rustc-link-arg-bins=/DELAYLOAD:shell32.dll");
        println!("cargo:rustc-link-arg-bins=/DELAYLOAD:comctl32.dll");
        println!("cargo:rustc-link-arg-bins=/DELAYLOAD:winhttp.dll");
        println!("cargo:rustc-link-arg-bins=delayimp.lib");
        println!("cargo:rustc-link-arg-bins=/MANIFEST:EMBED");
        println!("cargo:rustc-link-arg-bins=/MANIFESTINPUT:{dir}\\app.manifest");
    }
}
