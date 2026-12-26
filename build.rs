use std::path::PathBuf;
use std::process::Command;

fn main() {
    let target_os = std::env::var("CARGO_CFG_TARGET_OS").unwrap_or_default();
    let target_env = std::env::var("CARGO_CFG_TARGET_ENV").unwrap_or_default();

    if target_os == "windows" && target_env == "msvc" {
        let profile = std::env::var("PROFILE").unwrap_or_default();
        if profile == "release" {
            println!("cargo:rustc-link-arg-bins=/MANIFEST:EMBED");
            println!(
                "cargo:rustc-link-arg-bins=/MANIFESTUAC:level='requireAdministrator' uiAccess='false'"
            );
        }

        println!("cargo:rerun-if-changed=assets/syspulse.rc");
        println!("cargo:rerun-if-changed=assets/syspulse.ico");

        if let Ok(out_dir) = std::env::var("OUT_DIR") {
            let res_path = PathBuf::from(out_dir).join("syspulse.res");
            let status = Command::new("rc.exe")
                .args(["/nologo", "/fo"])
                .arg(&res_path)
                .arg("assets/syspulse.rc")
                .status();
            if let Ok(st) = status {
                if st.success() && res_path.exists() {
                    println!("cargo:rustc-link-arg-bins={}", res_path.display());
                }
            }
        }
    }
}
