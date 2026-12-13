//! Locates what the generated MSBuild project needs: `Mile.UniCrt.targets` and
//! a Visual Studio installation that provides `vcvarsall.bat`, `MSBuild.exe`
//! and the C++ task assembly holding the `LIB` task.

use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::process::Command;

/// Target architecture, as far as `Mile.UniCrt.targets` is concerned.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Arch {
    X86,
    X64,
    Arm64,
    Arm64Ec,
}

impl Arch {
    /// `PlatformShortName`, used by the targets file to pick source libraries
    /// and helper object files.
    ///
    /// There is no ARM64EC flavour: both the Windows SDK and the MSVC CRT ship
    /// hybrid ARM64X import libraries under `arm64`, so ARM64EC builds consume
    /// the ARM64 inputs and emit `MachineARM64X` libraries.
    pub fn platform_short_name(self) -> &'static str {
        match self {
            Arch::X86 => "x86",
            Arch::X64 => "x64",
            Arch::Arm64 | Arch::Arm64Ec => "ARM64",
        }
    }

    /// `MileUniCrtLibraryTargetMachine`, i.e. the `/MACHINE:` value given to
    /// `lib.exe` by the targets file.
    pub fn target_machine(self) -> &'static str {
        match self {
            Arch::X86 => "MachineX86",
            Arch::X64 => "MachineX64",
            Arch::Arm64 | Arch::Arm64Ec => "MachineARM64X",
        }
    }
}

/// Resolve the target architecture from Cargo's environment.
pub fn target_arch() -> Option<Arch> {
    let arch = std::env::var("CARGO_CFG_TARGET_ARCH").unwrap_or_default();
    match arch.as_str() {
        "x86" => Some(Arch::X86),
        "x86_64" => Some(Arch::X64),
        "aarch64" => Some(Arch::Arm64),
        "arm64ec" => Some(Arch::Arm64Ec),
        _ => None,
    }
}

/// The Visual Studio pieces the build needs.
pub struct VisualStudio {
    /// `...\VC\Auxiliary\Build\vcvarsall.bat`.
    pub vcvarsall: PathBuf,
    /// `...\MSBuild\Current\Bin\MSBuild.exe`.
    pub msbuild: PathBuf,
    /// `...\MSBuild\Microsoft\VC\vXXX\Microsoft.Build.CPPTasks.Common.dll`,
    /// which declares the `LIB` task `Mile.UniCrt.targets` uses.
    pub cpp_tasks: PathBuf,
}

/// Locate the `Mile.UniCrt.targets` (and `Mile.UniCrt.Build.Tasks.dll`) pair.
///
/// Checked in this order:
///
/// 1. `manifest_dir/toolchain` — the copy bundled inside this crate at publish
///    time. This is always the preferred source because it pinpoints the exact
///    UniCRT toolchain version the crate was built against.
/// 2. `MILE_UNICRT_MSBUILD_DIR`, pointing at the directory containing them.
/// 3. `Mile.UniCrt` next to this crate, i.e. a checkout of this repository.
/// 4. The `Mile.Windows.UniCrt` package in the NuGet global packages folder.
pub fn unicrt_targets(manifest_dir: &Path) -> Result<PathBuf, String> {
    let mut candidates: Vec<PathBuf> = Vec::new();

    // 1. Bundled inside the crate itself.
    candidates.push(manifest_dir.join("toolchain"));

    // 2. Override via environment variable.
    if let Some(dir) = std::env::var_os("MILE_UNICRT_MSBUILD_DIR") {
        candidates.push(PathBuf::from(dir));
    }

    // 3. A sibling checkout of this repository.
    let repository_dir = manifest_dir.join("..").join("Mile.UniCrt");
    candidates.push(repository_dir);

    // 4. NuGet global packages folder.
    if let Some(package_dir) = nuget_package_dir() {
        candidates.extend(nuget_versions(&package_dir));
    }

    let mut tried = Vec::new();
    for dir in candidates {
        let targets = dir.join("Mile.UniCrt.targets");
        if targets.is_file() {
            return Ok(targets);
        }
        tried.push(targets);
    }

    Err(format!(
        "no Mile.UniCrt.targets found; set MILE_UNICRT_MSBUILD_DIR to the directory \
         containing Mile.UniCrt.targets and Mile.UniCrt.Build.Tasks.dll. Tried:\n{}",
        tried
            .iter()
            .map(|p| format!("  {}", p.display()))
            .collect::<Vec<_>>()
            .join("\n")
    ))
}

/// Locate a Visual Studio installation with the C++ toolset.
pub fn visual_studio() -> Result<VisualStudio, String> {
    let install_dir = find_vs_installation()
        .ok_or_else(|| "vswhere.exe did not report a Visual Studio installation with the C++ tools".to_string())?;

    let vcvarsall = install_dir.join(r"VC\Auxiliary\Build\vcvarsall.bat");
    if !vcvarsall.is_file() {
        return Err(format!("{} not found", vcvarsall.display()));
    }

    let msbuild = find_msbuild(&install_dir)
        .ok_or_else(|| format!("MSBuild.exe not found under {}", install_dir.join("MSBuild").display()))?;

    let cpp_tasks = find_cpp_tasks(&install_dir)
        .ok_or_else(|| format!("Microsoft.Build.CPPTasks.Common.dll not found under {}", install_dir.display()))?;

    Ok(VisualStudio { vcvarsall, msbuild, cpp_tasks })
}

fn nuget_package_dir() -> Option<PathBuf> {
    let user_profile = std::env::var_os("USERPROFILE")?;
    let dir = Path::new(&user_profile)
        .join(".nuget")
        .join("packages")
        .join("mile.windows.unicrt");
    if dir.is_dir() { Some(dir) } else { None }
}

/// Version directories of the package, newest first.
fn nuget_versions(package_dir: &Path) -> Vec<PathBuf> {
    let mut versions: Vec<(Vec<u64>, PathBuf)> = Vec::new();
    let entries = match std::fs::read_dir(package_dir) {
        Ok(entries) => entries,
        Err(_) => return Vec::new(),
    };
    for entry in entries.flatten() {
        if !entry.path().is_dir() {
            continue;
        }
        let name = entry.file_name().to_string_lossy().into_owned();
        let key: Vec<u64> = name.split(|c| c == '.' || c == '-').filter_map(|p| p.parse().ok()).collect();
        if key.is_empty() {
            continue;
        }
        versions.push((key, entry.path().join("build").join("native")));
    }
    versions.sort_by(|a, b| b.0.cmp(&a.0));
    versions.into_iter().map(|(_, p)| p).collect()
}

fn find_vs_installation() -> Option<PathBuf> {
    let program_files_x86 = std::env::var_os("ProgramFiles(x86)")
        .unwrap_or_else(|| OsString::from(r"C:\Program Files (x86)"));
    let vswhere = Path::new(&program_files_x86)
        .join("Microsoft Visual Studio")
        .join("Installer")
        .join("vswhere.exe");
    if !vswhere.is_file() {
        return None;
    }

    let run = |args: &[&str]| -> Option<PathBuf> {
        let mut command = Command::new(&vswhere);
        command.args(args);
        // Do not flash a console window when the build runs without a console.
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            const CREATE_NO_WINDOW: u32 = 0x0800_0000;
            command.creation_flags(CREATE_NO_WINDOW);
        }
        let output = command.output().ok()?;
        if !output.status.success() {
            return None;
        }
        let text = String::from_utf8_lossy(&output.stdout);
        let line = text.lines().find(|l| !l.trim().is_empty())?;
        let path = PathBuf::from(line.trim());
        if path.is_dir() { Some(path) } else { None }
    };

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

fn find_msbuild(install_dir: &Path) -> Option<PathBuf> {
    let current = install_dir.join(r"MSBuild\Current\Bin\MSBuild.exe");
    if current.is_file() {
        return Some(current);
    }
    latest_numeric_dir(&install_dir.join("MSBuild"))
        .map(|dir| dir.join("Bin").join("MSBuild.exe"))
        .filter(|path| path.is_file())
}

/// The C++ task assembly lives in the newest `MSBuild\Microsoft\VC\vXXX`
/// directory that has it.
fn find_cpp_tasks(install_dir: &Path) -> Option<PathBuf> {
    let vc_dir = install_dir.join(r"MSBuild\Microsoft\VC");
    let mut candidates: Vec<(u64, PathBuf)> = Vec::new();
    for entry in std::fs::read_dir(vc_dir).ok()?.flatten() {
        let path = entry.path();
        if !path.is_dir() {
            continue;
        }
        let name = entry.file_name().to_string_lossy().into_owned();
        if !name.starts_with('v') {
            continue;
        }
        let version = match name[1..].parse::<u64>() {
            Ok(version) => version,
            Err(_) => continue,
        };
        let dll = path.join("Microsoft.Build.CPPTasks.Common.dll");
        if dll.is_file() {
            candidates.push((version, dll));
        }
    }
    candidates.sort_by(|a, b| b.0.cmp(&a.0));
    candidates.into_iter().next().map(|(_, dll)| dll)
}

fn latest_numeric_dir(dir: &Path) -> Option<PathBuf> {
    let mut names: Vec<(Vec<u64>, PathBuf)> = Vec::new();
    for entry in std::fs::read_dir(dir).ok()?.flatten() {
        let path = entry.path();
        if !path.is_dir() {
            continue;
        }
        let name = entry.file_name().to_string_lossy().into_owned();
        let key: Vec<u64> = name.split(|c| c == '.' || c == '-').filter_map(|p| p.parse().ok()).collect();
        if key.is_empty() {
            continue;
        }
        names.push((key, path));
    }
    names.sort_by(|a, b| b.0.cmp(&a.0));
    names.into_iter().next().map(|(_, path)| path)
}
