//! Build driver: reproduces `Mile.UniCrt.targets`' `MileUniCrtGenerateLibraries`
//! target, generating replacement import libraries in `OUT_DIR`.

use std::collections::BTreeSet;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use crate::coff;
use crate::discovery::{Arch, Toolchain};

const BOM: &[u8] = b"\xEF\xBB\xBF";

pub fn run(tc: &Toolchain, out_dir: &Path, manifest_dir: &Path) -> Result<(), String> {
    fs::create_dir_all(out_dir).map_err(|e| format!("create {}: {e}", out_dir.display()))?;
    let obj_dir = out_dir.join("obj");
    fs::create_dir_all(&obj_dir).map_err(|e| format!("create {}: {e}", obj_dir.display()))?;

    let machine = tc.arch.machine();

    // ---- 1. Simplified Base: redirect ucrt.lib -> ucrtbase.dll ----
    let ucrt_symbols = coff::list_symbols(&tc.ucrt_lib, tc.arch.is_x86())?;
    let ucrt_ec_symbols = if tc.arch.is_arm64ec() {
        Some(coff::list_ec_symbols(&tc.ucrt_lib)?)
    } else {
        None
    };
    let mut simplified_args = def_args(
        out_dir,
        "Mile.UniCrt.SimplifiedBase",
        &ucrt_symbols,
        ucrt_ec_symbols.as_ref(),
    )?;
    simplified_args.push(format!("/OUT:{}", out_dir.join("ucrt.lib").display()));
    run_lib_args(&tc.lib_exe, machine, &simplified_args)?;
    fs::copy(out_dir.join("ucrt.lib"), out_dir.join("libucrt.lib"))
        .map_err(|e| format!("copy libucrt.lib: {e}"))?;

    // ---- 2. VcRuntime Wrapper: redirect vcruntime.lib -> ucrtbase.dll ----
    let vcrt_symbols = coff::vcruntime_export_symbols(&tc.vcruntime_lib, tc.arch)?;
    let vcrt_ec_symbols = if tc.arch.is_arm64ec() {
        Some(coff::vcruntime_ec_export_symbols(&tc.vcruntime_lib)?)
    } else {
        None
    };
    let mut vcrt_args = def_args(
        out_dir,
        "Mile.UniCrt.VcRuntimeBase",
        &vcrt_symbols,
        vcrt_ec_symbols.as_ref(),
    )?;
    vcrt_args.push(format!("/OUT:{}", out_dir.join("vcruntime.lib").display()));
    run_lib_args(&tc.lib_exe, machine, &vcrt_args)?;

    // Extract the static VC Runtime objects that are not exported by any DLL.
    // Use short index-based output names: the archive member names are full
    // build paths (often >100 chars), which would overflow MAX_PATH once nested
    // under `target/<triple>/.../out/obj/` and break lib.exe with LNK1104.
    let filters = extract_filters(tc.arch);
    let members = coff::find_extract_members(&tc.libvcruntime_lib, tc.arch.is_x86(), &filters)?;
    let mut extracted_objs: Vec<PathBuf> = Vec::new();
    for (i, member) in members.iter().enumerate() {
        let out_obj = obj_dir.join(format!("e{i}.obj"));
        run_lib(&tc.lib_exe, machine, &[
            &tc.libvcruntime_lib.to_string_lossy().to_string(),
            &format!("/EXTRACT:{member}"),
            &format!("/OUT:{}", out_obj.display()),
        ])?;
        extracted_objs.push(out_obj);
    }

    // x86-only workaround: `chandler4gs.obj` and `x86_exception_filter.obj`
    // live in `msvcrt.lib` and provide SEH helpers that nothing else exports.
    // Mirrors `MileUniCrt_VcRuntimeWorkaroundFilter` in the .targets.
    if matches!(tc.arch, Arch::X86) {
        if let Some(vc_dir) = tc.vcruntime_lib.parent() {
            let msvcrt_lib = vc_dir.join("msvcrt.lib");
            if msvcrt_lib.is_file() {
                let workaround = [r"x86\chandler4gs.obj", r"x86\x86_exception_filter.obj"];
                let wm = coff::find_extract_members(&msvcrt_lib, true, &workaround)?;
                for (j, member) in wm.into_iter().enumerate() {
                    let out_obj = obj_dir.join(format!("w{j}.obj"));
                    run_lib(&tc.lib_exe, machine, &[
                        &msvcrt_lib.to_string_lossy().to_string(),
                        &format!("/EXTRACT:{member}"),
                        &format!("/OUT:{}", out_obj.display()),
                    ])?;
                    extracted_objs.push(out_obj);
                }
            }
        }
    }

    // Merge the extracted objects (and the x86 special import-descriptor lib)
    // back into vcruntime.lib.
    let mut merge_args: Vec<String> = vec![out_dir.join("vcruntime.lib").to_string_lossy().to_string()];
    for obj in &extracted_objs {
        merge_args.push(obj.to_string_lossy().to_string());
    }
    if matches!(tc.arch, Arch::X86) {
        merge_args.push("/IGNORE:4006".to_string());
        let special = manifest_dir.join("assets").join("Mile.UniCrt.VcRuntimeBaseSpecial.x86.lib");
        if special.is_file() {
            merge_args.push(special.to_string_lossy().to_string());
        } else {
            eprintln!(
                "mile-windows-unicrt: warning: {} not found; x86 link may emit warnings",
                special.display()
            );
        }
    }
    merge_args.push(format!("/OUT:{}", out_dir.join("vcruntime.lib").display()));
    let refs: Vec<&str> = merge_args.iter().map(|s| s.as_str()).collect();
    run_lib(&tc.lib_exe, machine, &refs)?;
    fs::copy(out_dir.join("vcruntime.lib"), out_dir.join("libvcruntime.lib"))
        .map_err(|e| format!("copy libvcruntime.lib: {e}"))?;

    // Note: we deliberately do NOT generate `msvcrt.lib`. rustc passes
    // `/defaultlib:msvcrt`, and the real msvcrt.lib (from the VC toolchain)
    // carries a `.drectve` that pulls in `vcruntime.lib` and `ucrt.lib`. The
    // linker resolves those two from OUT_DIR first (because /LIBPATH outranks
    // the LIB environment variable), picking up our ucrtbase.dll-redirecting
    // versions. Shadowing msvcrt.lib itself would drop the CRT startup objects
    // (mainCRTStartup, _fltused, __chkstk, …) and break the link.

    Ok(())
}

fn write_def(path: &Path, library: &str, symbols: &BTreeSet<String>) -> Result<PathBuf, String> {
    let mut content = String::new();
    content.push_str(&format!("LIBRARY {library}\r\n\r\nEXPORTS\r\n\r\n"));
    for s in symbols {
        content.push_str(s);
        content.push_str("\r\n");
    }
    let mut bytes = BOM.to_vec();
    bytes.extend_from_slice(content.as_bytes());
    fs::write(path, bytes).map_err(|e| format!("write {}: {e}", path.display()))?;
    Ok(path.to_path_buf())
}

/// Build the `/DEF:` arguments for `lib.exe`.
///
/// ARM64EC links the hybrid ARM64X libraries, which carry both an ARM64EC and a
/// native ARM64 export list, so `lib.exe` is given `/DEF:<ec>.Arm64EC.def` plus
/// `/DEFARM64NATIVE:<native>.def` — exactly what `Mile.UniCrt.targets` does for
/// the ARM64 targets.
fn def_args(
    out_dir: &Path,
    stem: &str,
    native_symbols: &BTreeSet<String>,
    ec_symbols: Option<&BTreeSet<String>>,
) -> Result<Vec<String>, String> {
    let native_def = write_def(&out_dir.join(format!("{stem}.def")), "ucrtbase.dll", native_symbols)?;
    let Some(ec) = ec_symbols else {
        return Ok(vec![format!("/DEF:{}", native_def.display())]);
    };
    let ec_def = write_def(&out_dir.join(format!("{stem}.Arm64EC.def")), "ucrtbase.dll", ec)?;
    Ok(vec![
        format!("/DEF:{}", ec_def.display()),
        format!("/DEFARM64NATIVE:{}", native_def.display()),
    ])
}

fn run_lib_args(lib_exe: &Path, machine: &str, args: &[String]) -> Result<(), String> {
    let refs: Vec<&str> = args.iter().map(|s| s.as_str()).collect();
    run_lib(lib_exe, machine, &refs)
}

fn run_lib(lib_exe: &Path, machine: &str, extra: &[&str]) -> Result<(), String> {
    let mut cmd = Command::new(lib_exe);
    cmd.arg("/NOLOGO").arg(format!("/MACHINE:{machine}"));
    cmd.args(extra);
    let output = cmd.output().map_err(|e| format!("failed to start {}: {e}", lib_exe.display()))?;
    if !output.status.success() {
        return Err(format!(
            "lib.exe failed ({}):\n--- stderr ---\n{}\n--- stdout ---\n{}",
            output.status,
            String::from_utf8_lossy(&output.stderr),
            String::from_utf8_lossy(&output.stdout),
        ));
    }
    Ok(())
}

/// Object-path filters to extract from `libvcruntime.lib`, per architecture
/// (mirrors `MileUniCrt_VcRuntimeExtendedSource` in the .targets).
fn extract_filters(arch: Arch) -> Vec<&'static str> {
    match arch {
        Arch::X86 => vec![
            r"x86\c11_atomic_support.obj",
            r"x86\locks.obj",
            r"x86\telemetry.obj",
            r"x86\winapi_thunks.obj",
            r"x86\threads.obj",
        ],
        Arch::X64 => vec![
            r"amd64\c11_atomic_support.obj",
            r"amd64\locks.obj",
            r"amd64\softmemtag.obj",
            r"amd64\telemetry.obj",
            r"amd64\winapi_thunks.obj",
            r"amd64\threads.obj",
        ],
        Arch::Arm64 => vec![
            r"arm64\c11_atomic_support.obj",
            r"arm64\locks.obj",
            r"arm64\softmemtag.obj",
            r"arm64\telemetry.obj",
            r"arm64\winapi_thunks.obj",
            r"arm64\threads.obj",
        ],
        // The ARM64X `lib\arm64\libvcruntime.lib` carries both halves, so the
        // hybrid output needs the native and the ARM64EC objects.
        Arch::Arm64EC => vec![
            r"arm64\c11_atomic_support.obj",
            r"arm64\locks.obj",
            r"arm64\softmemtag.obj",
            r"arm64\telemetry.obj",
            r"arm64\winapi_thunks.obj",
            r"arm64\threads.obj",
            r"arm64ec\c11_atomic_support.obj",
            r"arm64ec\locks.obj",
            r"arm64ec\softmemtag.obj",
            r"arm64ec\telemetry.obj",
            r"arm64ec\winapi_thunks.obj",
            r"arm64ec\threads.obj",
        ],
    }
}
