//! Build script for `mile-windows-unicrt`.
//!
//! On `*-pc-windows-msvc` targets it generates replacement CRT import libraries
//! (redirecting to `ucrtbase.dll`) into `OUT_DIR` and registers that directory
//! as a native link-search path. On every other target it is a no-op.

#[path = "build/discovery.rs"]
mod discovery;
#[path = "build/coff.rs"]
mod coff;
#[path = "build/driver.rs"]
mod driver;

use std::path::Path;

fn main() {
    let family = std::env::var("CARGO_CFG_TARGET_FAMILY").unwrap_or_default();
    let target_env = std::env::var("CARGO_CFG_TARGET_ENV").unwrap_or_default();
    if family != "windows" || target_env != "msvc" {
        // Nothing to do on non-MSVC / non-Windows targets.
        return;
    }

    let Some(arch) = discovery::target_arch() else {
        eprintln!("mile-windows-unicrt: unsupported target arch; skipping");
        return;
    };

    let out_dir = std::env::var_os("OUT_DIR").expect("cargo did not set OUT_DIR");
    let manifest_dir =
        std::env::var_os("CARGO_MANIFEST_DIR").expect("cargo did not set CARGO_MANIFEST_DIR");

    let toolchain = match discovery::Toolchain::detect(arch) {
        Ok(tc) => tc,
        Err(e) => {
            panic!(
                "mile-windows-unicrt: could not locate the MSVC toolchain for {}: {e}\n\
                 hint: build from a Visual Studio Developer Command Prompt, or install the \
                 Desktop development with C++ workload and the Windows 10/11 SDK.",
                arch.dir_name()
            );
        }
    };

    if let Err(e) = driver::run(&toolchain, Path::new(&out_dir), Path::new(&manifest_dir)) {
        panic!("mile-windows-unicrt: failed to generate replacement import libraries: {e}");
    }

    println!("cargo:rustc-link-search=native={}", Path::new(&out_dir).display());

    // Re-run discovery if the developer environment changes.
    println!("cargo:rerun-if-env-changed=LIB");
    println!("cargo:rerun-if-env-changed=CARGO_CFG_TARGET_ARCH");
    println!("cargo:rerun-if-env-changed=CARGO_CFG_TARGET_ENV");
    println!("cargo:rerun-if-env-changed=CARGO_CFG_TARGET_FAMILY");
}
