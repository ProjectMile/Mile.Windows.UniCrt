//! Build script for `mile-windows-unicrt`.
//!
//! On `*-pc-windows-msvc` targets it generates a small MSBuild project which
//! imports `Mile.UniCrt.targets` from the repository (or from the
//! `Mile.Windows.UniCrt` NuGet package) and runs its
//! `MileUniCrtGenerateLibraries` target inside a Visual Studio developer
//! environment. The resulting replacement import libraries are then registered
//! as a native link-search path. On every other target it is a no-op.

#[path = "build/discovery.rs"]
mod discovery;

use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-changed=build/discovery.rs");
    println!("cargo:rerun-if-changed=src/lib.rs");

    let family = std::env::var("CARGO_CFG_TARGET_FAMILY").unwrap_or_default();
    let target_env = std::env::var("CARGO_CFG_TARGET_ENV").unwrap_or_default();
    if family != "windows" || target_env != "msvc" {
        // Nothing to do on non-MSVC / non-Windows targets.
        return;
    }

    let Some(arch) = discovery::target_arch() else {
        println!("cargo:warning=mile-windows-unicrt: unsupported target architecture, skipping");
        return;
    };

    if enabled("MileUniCrtDisableAllFeatures") {
        // Mirrors `Mile.UniCrtDisableAllFeatures`: generate and link nothing, so
        // the crate behaves exactly as if it were not a dependency at all.
        return;
    }
    let options = Options::from_features();

    let out_dir = PathBuf::from(std::env::var_os("OUT_DIR").expect("cargo did not set OUT_DIR"));
    let manifest_dir =
        PathBuf::from(std::env::var_os("CARGO_MANIFEST_DIR").expect("cargo did not set CARGO_MANIFEST_DIR"));

    let targets = discovery::unicrt_targets(&manifest_dir).unwrap_or_else(|e| {
        panic!("mile-windows-unicrt: could not find Mile.UniCrt.targets: {e}");
    });
    let visual_studio = discovery::visual_studio().unwrap_or_else(|e| {
        panic!(
            "mile-windows-unicrt: could not locate Visual Studio: {e}\n\
             hint: install Visual Studio (or the Build Tools) with the \
             \"Desktop development with C++\" workload and the Windows 10/11 SDK."
        );
    });

    let lib_dir = out_dir.join("lib");
    let obj_dir = out_dir.join("obj");
    let project_dir = out_dir.join("msbuild");
    fs::create_dir_all(&project_dir).unwrap_or_else(|e| {
        panic!("mile-windows-unicrt: could not create {}: {e}", project_dir.display());
    });

    let project = project_dir.join("Mile.UniCrt.proj");
    let project_xml = render_project(&targets, &visual_studio, arch, &options, &lib_dir, &obj_dir);
    fs::write(&project, project_xml)
        .unwrap_or_else(|e| panic!("mile-windows-unicrt: could not write {}: {e}", project.display()));

    println!("cargo:rerun-if-changed={}", targets.display());
    println!("cargo:rerun-if-env-changed=CARGO_CFG_TARGET_ARCH");
    println!("cargo:rerun-if-env-changed=CARGO_CFG_TARGET_ENV");
    println!("cargo:rerun-if-env-changed=CARGO_CFG_TARGET_FAMILY");
    println!("cargo:rerun-if-env-changed=MILE_UNICRT_MSBUILD_DIR");

    run_msbuild(&visual_studio, &project);

    let mut expected = vec!["ucrt.lib", "libucrt.lib"];
    if options.vc_runtime_wrapper {
        expected.extend(["vcruntime.lib", "libvcruntime.lib"]);
    }
    for name in expected {
        let path = lib_dir.join(name);
        if !path.is_file() {
            panic!(
                "mile-windows-unicrt: MSBuild did not produce {}; \
                 check that the Windows 10/11 SDK and the MSVC toolset are installed",
                path.display()
            );
        }
    }

    println!("cargo:rustc-link-search=native={}", lib_dir.display());
}

/// Whether a Cargo feature is enabled.
fn enabled(name: &str) -> bool {
    let key = format!("CARGO_FEATURE_{}", name.to_uppercase());
    std::env::var_os(key).is_some()
}

/// The subset of the `Mile.UniCrt.targets` options this crate exposes, with the
/// same defaults as the targets file.
struct Options {
    simplified_base: bool,
    static_base: bool,
    vc_runtime_wrapper: bool,
    disable_runtime_debugging_feature: bool,
}

impl Options {
    fn from_features() -> Self {
        let static_base = enabled("MileUniCrtEnableStaticBase");
        Self {
            // The targets document that the static base does not work together
            // with the simplified base.
            simplified_base: enabled("MileUniCrtEnableSimplifiedBase") && !static_base,
            static_base,
            vc_runtime_wrapper: enabled("MileUniCrtEnableVcRuntimeWrapper"),
            disable_runtime_debugging_feature: enabled("MileUniCrtDisableRuntimeDebuggingFeature"),
        }
    }
}

/// Run `MSBuild` on the generated project from a Visual Studio developer
/// environment, so that `lib.exe`, `WindowsSdkDir`, `VCToolsInstallDir` and the
/// rest of the toolchain are on the environment exactly as `BuildAllTargets.cmd`
/// sets them up.
///
/// `vcvarsall.bat` only affects its own `cmd.exe` process, so the commands are
/// piped into a single persistent `cmd` instead of being written to a script:
/// the parent feeds `call vcvarsall` and then `MSBuild` through the child's
/// stdin and collects everything the child writes to stdout/stderr.
fn run_msbuild(toolchain: &discovery::VisualStudio, project: &Path) {
    let mut command = Command::new("cmd");
    command
        .arg("/q")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());

    // Without CREATE_NO_WINDOW a build started from a parent that owns no
    // console (IDE, GUI front-end) would flash a console window.
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        command.creation_flags(CREATE_NO_WINDOW);
    }

    let mut child = command
        .spawn()
        .unwrap_or_else(|e| panic!("mile-windows-unicrt: could not start cmd.exe: {e}"));

    let commands = format!(
        "call \"{vcvarsall}\" x64 >nul || exit 1\r\n\
         \"{msbuild}\" \"{project}\" /nologo /v:m /nodeReuse:false /t:MileUniCrtGenerateLibraries\r\n\
         exit %ERRORLEVEL%\r\n",
        vcvarsall = toolchain.vcvarsall.display(),
        msbuild = toolchain.msbuild.display(),
        project = project.display(),
    );

    {
        let mut stdin = child.stdin.take().expect("stdin was piped above");
        stdin
            .write_all(commands.as_bytes())
            .unwrap_or_else(|e| panic!("mile-windows-unicrt: could not send commands to cmd.exe: {e}"));
        // Dropping `stdin` signals EOF, so `cmd` finishes the pending lines.
    }

    let output = child
        .wait_with_output()
        .unwrap_or_else(|e| panic!("mile-windows-unicrt: could not read cmd.exe output: {e}"));

    if !output.status.success() {
        panic!(
            "mile-windows-unicrt: MSBuild failed ({}):\n--- stdout ---\n{}\n--- stderr ---\n{}",
            output.status,
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr),
        );
    }
}

/// Render the throw-away project that drives `Mile.UniCrt.targets`.
fn render_project(
    targets: &Path,
    toolchain: &discovery::VisualStudio,
    arch: discovery::Arch,
    options: &Options,
    lib_dir: &Path,
    obj_dir: &Path,
) -> String {
    format!(
        r#"<?xml version="1.0" encoding="utf-8"?>
<!--
  GENERATED BY mile-windows-unicrt's build script. DO NOT EDIT.
  Runs the MileUniCrtGenerateLibraries target from Mile.UniCrt.targets.
-->
<Project DefaultTargets="MileUniCrtGenerateLibraries" xmlns="http://schemas.microsoft.com/developer/msbuild/2003">

  <PropertyGroup>
    <!-- The targets file only knows x86, x64 and ARM64 (hybrid ARM64X). -->
    <PlatformShortName>{platform_short_name}</PlatformShortName>
    <MileUniCrtLibraryTargetMachine>{target_machine}</MileUniCrtLibraryTargetMachine>
    <!-- Both values come from the developer environment initialized by vcvarsall.bat. -->
    <MileUniCrtBaseLibraryPath>$(WindowsSdkDir)lib\$(WindowsSDKVersion)ucrt\$(PlatformShortName)\</MileUniCrtBaseLibraryPath>
    <MileUniCrtVcRuntimeLibraryPath>$(VCToolsInstallDir)lib\$(PlatformShortName)\</MileUniCrtVcRuntimeLibraryPath>
    <MileUniCrtIntermediatePath>{obj_dir}\</MileUniCrtIntermediatePath>
    <MileUniCrtOutputPath>{lib_dir}\</MileUniCrtOutputPath>
    <!-- Selected by the Cargo features of this crate. -->
    <MileUniCrtEnableSimplifiedBase>{simplified_base}</MileUniCrtEnableSimplifiedBase>
    <MileUniCrtEnableStaticBase>{static_base}</MileUniCrtEnableStaticBase>
    <MileUniCrtEnableVcRuntimeWrapper>{vc_runtime_wrapper}</MileUniCrtEnableVcRuntimeWrapper>
    <MileUniCrtDisableRuntimeDebuggingFeature>{disable_runtime_debugging_feature}</MileUniCrtDisableRuntimeDebuggingFeature>
  </PropertyGroup>

  <!-- `LIB` lives in the C++ task assembly, which is not registered by default
       in a project that does not import the C++ project system. -->
  <UsingTask TaskName="LIB" AssemblyFile="{cpp_tasks}" />

  <Import Project="{targets}" />

</Project>
"#,
        platform_short_name = arch.platform_short_name(),
        target_machine = arch.target_machine(),
        obj_dir = escape(obj_dir),
        lib_dir = escape(lib_dir),
        cpp_tasks = escape(&toolchain.cpp_tasks),
        targets = escape(targets),
        simplified_base = options.simplified_base,
        static_base = options.static_base,
        vc_runtime_wrapper = options.vc_runtime_wrapper,
        disable_runtime_debugging_feature = options.disable_runtime_debugging_feature,
    )
}

fn escape(path: &Path) -> String {
    path.to_string_lossy()
        .replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}
