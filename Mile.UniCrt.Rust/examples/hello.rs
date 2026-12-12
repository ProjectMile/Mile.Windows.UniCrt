//! Hello world demo for `mile-windows-unicrt`.
//!
//! Build and run with:
//!
//! ```text
//! cargo run --example hello --target x86_64-pc-windows-msvc
//! ```
//!
//! `mile-windows-unicrt` is a dependency of this package, so its build script
//! has already pointed the linker at the replacement import libraries; this
//! binary therefore imports `ucrtbase.dll` instead of `vcruntime140.dll` and the
//! `api-ms-win-crt-*.dll` umbrella libraries. Check with:
//!
//! ```text
//! dumpbin /dependents target/x86_64-pc-windows-msvc/debug/examples/hello.exe
//! ```

fn main() {
    println!("Hello, world!");
}
