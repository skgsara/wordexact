use std::env;
use std::fs;
use std::path::{Path, PathBuf};

mod windows_resource;

fn main() {
    let target_os = env::var("CARGO_CFG_TARGET_OS").unwrap_or_default();
    if target_os == "linux" {
        // Isolate statically bundled FreeType symbols inside wp-gui so FLTK's dynamic
        // libXft / libpango imports continue binding cleanly to system libfreetype.so.6.
        let out_dir = PathBuf::from(env::var("OUT_DIR").expect("OUT_DIR must be set"));
        let map_path = out_dir.join("hide_ft.map");
        let script = "{\n  global:\n    *;\n  local:\n    FT_*;\n    FTC_*;\n    TT_*;\n    T1_*;\n    PS_*;\n    AF_*;\n    ft_*;\n};\n";
        fs::write(&map_path, script).expect("failed to write FreeType version script");
        println!("cargo:rustc-link-arg=-Wl,--version-script={}", map_path.display());
        println!("cargo:rerun-if-changed=build.rs");
    }
    if target_os == "windows" {
        link_windows_resources();
    }
}

/// Icon, version and manifest of `wp-gui.exe`.
fn link_windows_resources() {
    let icon = Path::new("../../packaging/icons/wordexact.ico");
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-changed=windows_resource.rs");
    println!("cargo:rerun-if-changed={}", icon.display());
    let version = env!("CARGO_PKG_VERSION");
    let res = windows_resource::build(
        &fs::read(icon).expect("the icon is in packaging/icons"),
        version,
        &[
            ("CompanyName", "The wordexact project"),
            ("FileDescription", "wordexact word processor"),
            ("FileVersion", version),
            ("InternalName", "wp-gui"),
            ("LegalCopyright", "MIT OR Apache-2.0"),
            ("OriginalFilename", "wp-gui.exe"),
            ("ProductName", "wordexact"),
            ("ProductVersion", version),
        ],
    );
    let out_dir = PathBuf::from(env::var("OUT_DIR").expect("OUT_DIR must be set"));
    let mut file = out_dir.join("wordexact.res");
    fs::write(&file, res).expect("failed to write the resources");
    if env::var("CARGO_CFG_TARGET_ENV").as_deref() == Ok("gnu") {
        // GNU ld wants an object file.
        let object = out_dir.join("wordexact-res.o");
        let arch = env::var("CARGO_CFG_TARGET_ARCH").unwrap_or_default();
        let arch = if arch == "x86" { "i686".to_string() } else { arch };
        let done = std::process::Command::new(format!("{arch}-w64-mingw32-windres"))
            .args(["-J", "res", "-O", "coff"])
            .arg(&file)
            .arg(&object)
            .status()
            .is_ok_and(|s| s.success());
        if !done {
            println!("cargo:warning=windres did not run: wp-gui.exe has no icon and version");
            return;
        }
        file = object;
    }
    println!("cargo:rustc-link-arg-bins={}", file.display());
}
