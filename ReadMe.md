# Mile.Windows.UniCrt

[![NuGet Package](https://img.shields.io/nuget/vpre/Mile.Windows.UniCrt)](https://www.nuget.org/packages/Mile.Windows.UniCrt)

The Windows Universal C Runtime derivative intended for the lightweight
applications.

**Work In Progress**

## Features

- Provide x86, x64 and ARM64 targets support.
- Provide ARM64X and ARM64EC modes support for ARM64 targets.
- Provide the Simplified Base support which can make people build their binaries
  which directly depends on ucrtbase.dll instead of api-ms-win-crt-*.dll.
- Provide the Static Base support which can make people build their binaries
  which links with the static Windows Universal C Runtime library.
- Provide the disabling runtime debugging feature support which can make people
  build their debug binaries which directly depends on ucrtbase.dll instead of
  ucrtbased.dll.
- Provide the vcruntime140(d).dll and vcruntime140_1(d).dll to ucrtbase(d).dll
  wrapper which can make people build more smaller binaries. But it will cause
  binaries only support Windows 10 Build 19041 or later.
- Provide NuGet package.

## Available MSBuild project options

If you don't want to use the simplified base, please set the following option.

```
<MileUniCrtEnableSimplifiedBase>false</MileUniCrtEnableSimplifiedBase>
```

If you want to use the static base, please set the following option. The option
won't work if the simplified base is enabled.

```
<MileUniCrtEnableStaticBase>true</MileUniCrtEnableStaticBase>
```

If you want to make your debug configuration binary which directly depends on
ucrtbase.dll instead of ucrtbased.dll, please set the following option.

```
<MileUniCrtDisableRuntimeDebuggingFeature>true</MileUniCrtDisableRuntimeDebuggingFeature>
```

If you don't want to use the vcruntime140(d).dll and vcruntime140_1(d).dll to
ucrtbase(d).dll wrapper if you want to make your binary support Windows 10 Build
18363 or earlier, please set the following option.

```
<MileUniCrtEnableVcRuntimeWrapper>false</MileUniCrtEnableVcRuntimeWrapper>
```

If you want to disable all features from Mile.Windows.UniCrt, please set the
following option.

```
<MileUniCrtDisableAllFeatures>true</MileUniCrtDisableAllFeatures>
```

## Rust usage (crates.io)

A Rust integration is provided as the `mile-windows-unicrt` crate. Adding it as
a dependency of a `*-pc-windows-msvc` crate makes the resulting binary depend
directly on `ucrtbase.dll` instead of the `api-ms-win-crt-*.dll` umbrella
libraries and `vcruntime140.dll`.

```toml
[dependencies]
mile-windows-unicrt = "0.1"
```

The crate has no runtime API. It does not reimplement the rules either: its
`build.rs` generates a small MSBuild project that imports `Mile.UniCrt.targets`,
runs its `MileUniCrtGenerateLibraries` target from a Visual Studio developer
environment (as `BuildAllTargets.cmd` does), and registers the resulting
directory as a native link-search path so the linker picks those libraries up
before the system CRT import libraries. `Mile.UniCrt.targets` stays the single
source of truth.

The options listed above are exposed as Cargo features with the same names and defaults:

| feature | MSBuild property | default |
| --- | --- | --- |
| `MileUniCrtEnableSimplifiedBase` | `MileUniCrtEnableSimplifiedBase` | on |
| `MileUniCrtEnableStaticBase` | `MileUniCrtEnableStaticBase` | off |
| `MileUniCrtEnableVcRuntimeWrapper` | `MileUniCrtEnableVcRuntimeWrapper` | on |
| `MileUniCrtDisableRuntimeDebuggingFeature` | `MileUniCrtDisableRuntimeDebuggingFeature` | off |
| `MileUniCrtDisableAllFeatures` | `MileUniCrtDisableAllFeatures` | off |

Default behaviour, i.e. `ucrtbase.dll` instead of `vcruntime140.dll` plus the
`api-ms-win-crt-*.dll` umbrella libraries:

```toml
[dependencies]
mile-windows-unicrt = "0.1"
```

Link the static Universal CRT instead (this replaces the simplified base
automatically):

```toml
[dependencies]
mile-windows-unicrt = { version = "0.1", features = ["MileUniCrtEnableStaticBase"] }
```

The VCRuntime wrapper stays enabled by default and the wrapper itself imports
`ucrtbase.dll`, so the binary still depends on `ucrtbase.dll`. To get a binary
that depends on no CRT DLL at all, turn the wrapper off and link the static
VCRuntime as well, i.e. build with `+crt-static`:

```toml
[dependencies]
mile-windows-unicrt = { version = "0.1", default-features = false, features = ["MileUniCrtEnableStaticBase"] }
```

```
set RUSTFLAGS=-C target-feature=+crt-static
cargo build --target x86_64-pc-windows-msvc
```

Disable the VCRuntime wrapper when the binary must keep running on Windows 10
Build 18363 or earlier, where `ucrtbase.dll` lacks the `vcruntime140.dll` entry
points. Turning a default feature off requires `default-features = false`:

```toml
[dependencies]
mile-windows-unicrt = { version = "0.1", default-features = false, features = ["MileUniCrtEnableSimplifiedBase"] }
```

Make debug configuration binaries depend on `ucrtbase.dll` instead of
`ucrtbased.dll`:

```toml
[dependencies]
mile-windows-unicrt = { version = "0.1", features = ["MileUniCrtDisableRuntimeDebuggingFeature"] }
```

Opt out again: nothing is generated and no link-search path is registered, so
the crate behaves exactly as if it were not a dependency:

```toml
[dependencies]
mile-windows-unicrt = { version = "0.1", features = ["MileUniCrtDisableAllFeatures"] }
```

Features of a dependency are selected in `Cargo.toml`, or with
`cargo add mile-windows-unicrt --features MileUniCrtEnableStaticBase`. The crate also ships a
hello world example, which can be built with any feature set:

```
cargo run --example hello --target x86_64-pc-windows-msvc
cargo run --example hello --features MileUniCrtEnableStaticBase --target x86_64-pc-windows-msvc
```

Supported targets: `x86_64-pc-windows-msvc`, `i686-pc-windows-msvc`,
`aarch64-pc-windows-msvc`, and `arm64ec-pc-windows-msvc`. ARM64EC links the
hybrid ARM64X import libraries (both halves are generated by the MSBuild
targets). On any other target the build script is a no-op, so depending on it
from a cross-platform crate is harmless. Building requires Visual Studio (or the
Build Tools) with the *Desktop development with C++* workload and the Windows
10/11 SDK.

Import-table comparison for a typical Rust binary:

| without the crate | with the crate |
| --- | --- |
| `VCRUNTIME140.dll` | *(removed)* |
| `api-ms-win-crt-*.dll` (7 DLLs) | *(removed)* |
| | `ucrtbase.dll` |

## Why named UniCrt?

Read https://github.com/microsoft/WindowsAppSDK/commit/34cf5fb8d2312dcbb1591595c37d385a24339d18,
you will know UniCrt is Microsoft's internal alias name for Universal C Runtime.

## Documents

- [License](License.md)
- [Release Notes](ReleaseNotes.md)
- [Versioning](Versioning.md)
