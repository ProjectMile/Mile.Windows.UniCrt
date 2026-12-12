# mile-windows-unicrt 中文说明

让 Rust 的 `*-pc-windows-msvc` 程序直接依赖 `ucrtbase.dll`，而不是
`vcruntime140.dll` 加一堆 `api-ms-win-crt-*.dll` 伞库。

这个 crate **不**重新实现生成规则：所有规则都来自仓库里的
[`Mile.UniCrt.targets`](../Mile.UniCrt/Mile.UniCrt.targets)，crate 只负责在
`build.rs` 里驱动 MSBuild 跑一次那个 target，然后把产物交给链接器。

## 快速开始

```toml
[dependencies]
mile-windows-unicrt = "0.1"
```

```rust
fn main() {
    println!("Hello, world!");
}
```

构建完成后，二进制只依赖 `ucrtbase.dll`：

```
cargo run --target x86_64-pc-windows-msvc
dumpbin /dependents target/x86_64-pc-windows-msvc/debug/<你的程序>.exe
```

本仓库自带示例，可直接运行：

```
cd Mile.UniCrt.Rust
cargo run --example hello --target x86_64-pc-windows-msvc
```

这个 crate 没有任何运行时 API，所以 Cargo 可能报 `unused dependency` 警告，
用 `#[allow(unused_imports)] use mile_windows_unicrt;` 或
`[lints.rust] unused_crate_dependencies = "allow"` 消掉即可。

## 工作原理

只对 `windows-msvc` 目标生效，其余目标完全不动（跨平台库里带上它无副作用）。

1. `build.rs` 找到 `Mile.UniCrt.targets`，查找顺序：
   1. 环境变量 `MILE_UNICRT_MSBUILD_DIR` 指向的目录；
   2. 与本 crate 同级的 `Mile.UniCrt` 目录（即本仓库的布局）；
   3. NuGet 全局缓存
      `%USERPROFILE%\.nuget\packages\mile.windows.unicrt\<版本>\build\native`。
2. 用 `vswhere` 定位 Visual Studio，取到 `vcvarsall.bat`、`MSBuild.exe` 和提供
   `LIB` 任务的 `Microsoft.Build.CPPTasks.Common.dll`。
3. 在 `OUT_DIR` 下生成一个临时工程 `Mile.UniCrt.proj`，它 `Import`
   上面的 targets，并把 `MileUniCrtIntermediatePath` / `MileUniCrtOutputPath`
   指向 `OUT_DIR\obj` 和 `OUT_DIR\lib`。
4. 启动一个 `cmd.exe`（带 `CREATE_NO_WINDOW`，不会闪窗），通过管道依次喂入
   `call vcvarsall.bat x64` 和
   `MSBuild /t:MileUniCrtGenerateLibraries`，然后读回它的 stdout/stderr 与退出码。
   之所以要绕一层 cmd：`vcvarsall.bat` 设置的环境变量只对同一个进程及其子进程生效。
5. 校验产物并把 `OUT_DIR\lib` 作为 `cargo:rustc-link-search` 交给链接器。

链接阶段 rustc 仍然会传 `/defaultlib:msvcrt`，真正的 `msvcrt.lib` 提供 CRT 启动
对象（`mainCRTStartup`、`_fltused`、`__chkstk` 等），它通过 `.drectve` 再拉
`ucrt.lib` / `vcruntime.lib`；由于 `/LIBPATH`（即 `rustc-link-search`）优先于 `LIB`
环境变量，这两个会先命中 `OUT_DIR\lib` 里的替换版本。`msvcrt.lib` 本身**故意不替换**，
否则会丢掉启动对象、链接直接失败。

## 环境要求

- Visual Studio 或 Build Tools，安装 **Desktop development with C++** 工作负载；
- Windows 10/11 SDK；
- 与 `BuildAllTargets.cmd` 构建本仓库的要求一致。

如果找不到，构建会 panic 并给出提示；`Mile.UniCrt.targets` 找不到时，报错里会列出
所有尝试过的路径。

## Feature 一览

这些 feature 与 `Mile.UniCrt.targets` 的选项一一对应，默认值也和 targets 一致：

| feature | 对应 MSBuild 属性 | 默认 |
| --- | --- | --- |
| `simplified-base` | `MileUniCrtEnableSimplifiedBase` | 开 |
| `static-base` | `MileUniCrtEnableStaticBase` | 关 |
| `vc-runtime-wrapper` | `MileUniCrtEnableVcRuntimeWrapper` | 开 |
| `disable-runtime-debugging-feature` | `MileUniCrtDisableRuntimeDebuggingFeature` | 关 |
| `disable-all-features` | `MileUniCrtDisableAllFeatures` | 关 |

Cargo 的 feature 只能加不能减，所以要关掉默认开启的 feature，必须同时写
`default-features = false`，再把想保留的 feature 列出来。

### 默认行为

```toml
[dependencies]
mile-windows-unicrt = "0.1"
```

等价于 `simplified-base` + `vc-runtime-wrapper`：CRT 调用改由 `ucrtbase.dll` 提供。

### `static-base`：静态链接 Universal CRT

让程序完全不依赖 Universal CRT 的 DLL。targets 明确说明静态基址与简化基址不能同时
使用，因此打开它时会自动把 `MileUniCrtEnableSimplifiedBase` 置为 `false`。

```toml
[dependencies]
mile-windows-unicrt = { version = "0.1", features = ["static-base"] }
```

### 关掉 `vc-runtime-wrapper`

默认开启的 wrapper 会把 `vcruntime140(d).dll`、`vcruntime140_1(d).dll` 的入口重定向到
`ucrtbase(d).dll`。如果需要支持 Windows 10 Build 18363 及更早的系统（其
`ucrtbase.dll` 没有这些导出），要关掉它：

```toml
[dependencies]
mile-windows-unicrt = { version = "0.1", default-features = false, features = ["simplified-base"] }
```

### `disable-runtime-debugging-feature`

让 debug 配置的二进制依赖 `ucrtbase.dll` 而不是 `ucrtbased.dll`。Rust 默认链接发布版
CRT，所以这个选项主要影响 targets 同时生成的 `ucrtd.lib` / `libucrtd.lib` 那一组。

```toml
[dependencies]
mile-windows-unicrt = { version = "0.1", features = ["disable-runtime-debugging-feature"] }
```

### `disable-all-features`

什么都不生成、也不注册 link-search 路径，效果等同于没有这个依赖。适合从自己 crate 的
feature 里开关这套集成，或者用来对比导入表：

```toml
[dependencies]
mile-windows-unicrt = { version = "0.1", features = ["disable-all-features"] }
```

### 如何选择 feature

依赖的 feature 一般写在 `Cargo.toml` 里，也可以用
`cargo add mile-windows-unicrt --features static-base`。当构建的是本 crate 本身（比如它的
示例）时，可以直接用命令行 `--features`：

```
cargo run --example hello --target x86_64-pc-windows-msvc
cargo run --example hello --features static-base --target x86_64-pc-windows-msvc
cargo run --example hello --no-default-features --target x86_64-pc-windows-msvc
```

## 支持的 target

| target | 说明 |
| --- | --- |
| `x86_64-pc-windows-msvc` | `MachineX64` |
| `i686-pc-windows-msvc` | `MachineX86`，含从 `msvcrt.lib` 抽取 SEH 辅助对象的 x86 特例 |
| `aarch64-pc-windows-msvc` | `MachineARM64X` |
| `arm64ec-pc-windows-msvc` | `MachineARM64X`，链接 ARM64X 混合库的 EC 半边 |

ARM64EC 没有独立的导入库目录：Windows SDK 与 MSVC CRT 都把 ARM64X 混合库放在
`arm64` 下，带额外的 ARM64EC 符号表。因此 ARM64 与 ARM64EC 都用 `arm64` 输入、
`MachineARM64X` 输出，与 `Mile.UniCrt.targets` 的处理一致。

实测（`examples/hello`，仅链接后检查导入表，ARM 目标无法在 x64 上运行）：

| target | machine | 导入表 |
| --- | --- | --- |
| `x86_64-pc-windows-msvc` | x64 | KERNEL32 / ntdll / api-ms-win-core-synch-l1-2-0 / **ucrtbase** |
| `i686-pc-windows-msvc` | x86 | 同上 |
| `aarch64-pc-windows-msvc` | ARM64 | 同上 |
| `arm64ec-pc-windows-msvc` | ARM64X | 同上 |

## 常见问题

**提示找不到 `Mile.UniCrt.targets`**

用 `MILE_UNICRT_MSBUILD_DIR` 指向同时含有 `Mile.UniCrt.targets` 和
`Mile.UniCrt.Build.Tasks.dll` 的目录（NuGet 包里是 `build\native`）。

**提示找不到 Visual Studio**

装 Visual Studio 或 Build Tools 的 C++ 工作负载；也可以用 Developer Command Prompt 启动构建。
`build.rs` 优先选择带 `Microsoft.VisualStudio.Component.VC.Tools.x86.x64` 的安装。

**构建日志里出现 `f:\...>` 这种提示符**

`cmd.exe` 以交互模式读管道，会带回提示符和启动横幅。它只影响失败时 panic 里贴出的日志，
不影响构建结果。

**能不能只改一部分规则**

不行。规则只在 `Mile.UniCrt.targets` 里维护，crate 通过 feature 选择 targets 已有的选项，
不复制规则，避免两份规则同步走样。
