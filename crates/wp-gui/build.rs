use std::env;
use std::fs;
use std::path::PathBuf;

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
}
