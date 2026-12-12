//! Locates the MSVC toolchain (`lib.exe`) and the Windows SDK / VC Runtime
//! import libraries needed to generate the replacement import libraries.

use std::path::{Path, PathBuf};
use std::process::Command;

/// Target architecture understood by the MSVC librarian.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Arch {
    X86,
    X64,
    Arm64,
    Arm64EC,
}

impl Arch {
    /// Library directory name under the SDK / VC tools (`x86`, `x64`, `arm64`).
    ///
    /// ARM64EC has no directory of its own: both the Windows SDK and the MSVC
    /// CRT ship hybrid ARM64X import libraries in `arm64`, which carry an
    /// additional ARM64EC symbol table (`/<ECSYMBOLS>/`).
    pub fn dir_name(self) -> &'static str {
        match self {
            Arch::X86 => "x86",
            Arch::X64 => "x64",
            Arch::Arm64 | Arch::Arm64EC => "arm64",
        }
    }

    /// `/MACHINE:` value passed to `lib.exe`.
    pub fn machine(self) -> &'static str {
        match self {
            Arch::X86 => "X86",
            Arch::X64 => "X64",
            Arch::Arm64 => "ARM64",
            Arch::Arm64EC => "ARM64X",
        }
    }

    /// Whether this is 32-bit x86 (leading-underscore / `@` decoration rules).
    pub fn is_x86(self) -> bool {
        matches!(self, Arch::X86)
    }

    /// Whether this target links the ARM64EC half of the ARM64X libraries.
    pub fn is_arm64ec(self) -> bool {
        matches!(self, Arch::Arm64EC)
    }
}

/// Everything the driver needs from the toolchain.
pub struct Toolchain {
    pub arch: Arch,
    /// Full path to `lib.exe`.
    pub lib_exe: PathBuf,
    /// `...\ucrt.lib` from the Windows SDK.
    pub ucrt_lib: PathBuf,
    /// `...\vcruntime.lib` (import library for `vcruntime140.dll`).
    pub vcruntime_lib: PathBuf,
    /// `...\libvcruntime.lib` (static VC Runtime objects).
    pub libvcruntime_lib: PathBuf,
}

impl Toolchain {
    pub fn detect(arch: Arch) -> Result<Self, String> {
        // 1. If LIB is set (Developer Prompt), trust it and find lib.exe on PATH.
        if let Some(tc) = Self::from_lib_env(arch) {
            return Ok(tc);
        }
        // 2. Otherwise discover Visual Studio (lib.exe + VC libs) and the SDK.
        Self::from_vswhere(arch)
    }

    fn from_lib_env(arch: Arch) -> Option<Self> {
        let lib_env = std::env::var_os("LIB")?;
        let dirs: Vec<PathBuf> = std::env::split_paths(&lib_env)
            .filter(|p| !p.as_os_str().is_empty())
            .collect();
        if dirs.is_empty() {
            return None;
        }
        let find = |file: &str| -> Option<PathBuf> {
            dirs.iter()
                .map(|d| d.join(file))
                .find(|p| p.is_file())
        };
        let ucrt = find("ucrt.lib")?;
        let vcrt = find("vcruntime.lib")?;
        let libvcrt = find("libvcruntime.lib")?;
        let lib_exe = locate_lib_on_path()?;
        Some(Toolchain { arch, lib_exe, ucrt_lib: ucrt, vcruntime_lib: vcrt, libvcruntime_lib: libvcrt })
    }

    fn from_vswhere(arch: Arch) -> Result<Self, String> {
        let vs_install = find_vs_installation()
            .ok_or_else(|| {
                "could not find a Visual Studio installation via vswhere; \
                 build from a Visual Studio Developer Command Prompt so LIB is set"
                    .to_string()
            })?;

        let tools_root = vs_install.join(r"VC\Tools\MSVC");
        let tools_ver = latest_numeric_dir(&tools_root)
            .ok_or_else(|| format!("no MSVC tools version under {}", tools_root.display()))?;
        let vc_lib_dir = tools_ver.join("lib").join(arch.dir_name());

        let vcruntime_lib = vc_lib_dir.join("vcruntime.lib");
        let libvcruntime_lib = vc_lib_dir.join("libvcruntime.lib");
        if !vcruntime_lib.is_file() {
            return Err(format!("vcruntime.lib not found at {}", vcruntime_lib.display()));
        }
        if !libvcruntime_lib.is_file() {
            return Err(format!("libvcruntime.lib not found at {}", libvcruntime_lib.display()));
        }

        let lib_exe = find_lib_exe(&tools_ver)?;

        let ucrt_lib = find_sdk_ucrt(arch).ok_or_else(|| {
            "could not locate the Windows SDK ucrt.lib; install the Windows 10/11 SDK"
                .to_string()
        })?;

        Ok(Toolchain { arch, lib_exe, ucrt_lib, vcruntime_lib, libvcruntime_lib })
    }
}

/// Resolve the target architecture from Cargo's environment.
pub fn target_arch() -> Option<Arch> {
    match std::env::var("CARGO_CFG_TARGET_ARCH").as_deref() {
        Ok("x86") => Some(Arch::X86),
        Ok("x86_64") => Some(Arch::X64),
        Ok("aarch64") => Some(Arch::Arm64),
        Ok("arm64ec") => Some(Arch::Arm64EC),
        _ => None,
    }
}

fn locate_lib_on_path() -> Option<PathBuf> {
    let path = std::env::var_os("PATH")?;
    for dir in std::env::split_paths(&path) {
        let candidate = dir.join("lib.exe");
        if candidate.is_file() {
            return Some(candidate);
        }
    }
    None
}

fn find_vs_installation() -> Option<PathBuf> {
    let vswhere = Path::new(r"C:\Program Files (x86)\Microsoft Visual Studio\Installer\vswhere.exe");
    if !vswhere.is_file() {
        return None;
    }
    let run = |args: &[&str]| -> Option<PathBuf> {
        let out = Command::new(vswhere).args(args).output().ok()?;
        if !out.status.success() {
            return None;
        }
        let text = String::from_utf8_lossy(&out.stdout);
        let line = text.lines().find(|l| !l.trim().is_empty())?;
        let p = PathBuf::from(line.trim());
        if p.is_dir() { Some(p) } else { None }
    };
    // Prefer an install with the C++ toolset, then fall back to any.
    run(&[
        "-latest",
        "-products",
        "*",
        "-requires",
        "Microsoft.VisualStudio.Component.VC.Tools.x86.x64",
        "-property",
        "installationPath",
    ])
    .or_else(|| run(&["-latest", "-products", "*", "-property", "installationPath"]))
}

fn find_lib_exe(tools_ver: &Path) -> Result<PathBuf, String> {
    // lib.exe is host-independent for targeting; the x64-hosted build can target
    // every architecture via /MACHINE.
    let preferred = tools_ver.join(r"bin\Hostx64\x64\lib.exe");
    if preferred.is_file() {
        return Ok(preferred);
    }
    let bin = tools_ver.join("bin");
    if let Ok(entries) = std::fs::read_dir(&bin) {
        for host in entries.flatten() {
            let host_path = host.path();
            if !host_path.is_dir() {
                continue;
            }
            if let Ok(targets) = std::fs::read_dir(&host_path) {
                for target in targets.flatten() {
                    let candidate = target.path().join("lib.exe");
                    if candidate.is_file() {
                        return Ok(candidate);
                    }
                }
            }
        }
    }
    Err(format!("lib.exe not found under {}", bin.display()))
}

fn find_sdk_ucrt(arch: Arch) -> Option<PathBuf> {
    let kits_root = sdk_kits_root()?;
    let lib_root = Path::new(&kits_root).join("Lib");
    let versions = numeric_subdirs(&lib_root)?;
    for ver in versions {
        let candidate = lib_root.join(&ver).join("ucrt").join(arch.dir_name()).join("ucrt.lib");
        if candidate.is_file() {
            return Some(candidate);
        }
    }
    None
}

fn sdk_kits_root() -> Option<String> {
    use winreg::enums::*;
    use winreg::RegKey;
    let hklm = RegKey::predef(HKEY_LOCAL_MACHINE);
    let paths = [
        r"SOFTWARE\Microsoft\Windows Kits\Installed Roots",
        r"SOFTWARE\WOW6432Node\Microsoft\Windows Kits\Installed Roots",
    ];
    for p in paths {
        if let Ok(key) = hklm.open_subkey(p) {
            if let Ok(v) = key.get_value::<String, _>("KitsRoot10") {
                if !v.is_empty() {
                    return Some(v);
                }
            }
        }
    }
    None
}

/// Return subdirectory names of `dir` whose names parse as version numbers,
/// sorted newest-first.
fn numeric_subdirs(dir: &Path) -> Option<Vec<String>> {
    let mut names: Vec<(u64, u64, u64, String)> = Vec::new();
    for entry in std::fs::read_dir(dir).ok()?.flatten() {
        let path = entry.path();
        if !path.is_dir() {
            continue;
        }
        let name = entry.file_name().to_string_lossy().into_owned();
        let parts: Vec<&str> = name.split('.').collect();
        if parts.len() < 3 {
            continue;
        }
        let a: u64 = parts[0].parse().ok()?;
        let b: u64 = parts[1].parse().ok()?;
        let c: u64 = parts[2].parse().ok()?;
        names.push((a, b, c, name));
    }
    if names.is_empty() {
        return None;
    }
    names.sort_by(|x, y| y.cmp(x));
    Some(names.into_iter().map(|(_, _, _, n)| n).collect())
}

fn latest_numeric_dir(dir: &Path) -> Option<PathBuf> {
    let names = numeric_subdirs(dir)?;
    names.into_iter().next().map(|n| dir.join(n))
}
