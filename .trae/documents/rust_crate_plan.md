# Mile.Windows.UniCrt Rust Crate 实现计划

## 仓库调研结论

- 本项目是面向轻量级应用的 Windows Universal C Runtime 衍生物，当前以 NuGet 包 + MSBuild `.targets` 形式供 C++ 项目使用。
- `.targets` 在 C++ 构建时于输出目录生成替换导入库（`ucrt.lib`/`libucrt.lib`/`vcruntime.lib`/`libvcruntime.lib` 等），并把该目录前置到 `LibraryPath`，使链接器优先采用这些把符号重定向到 `ucrtbase.dll` 的库，从而让产物直接依赖 `ucrtbase.dll` 而非 `api-ms-win-crt-*.dll` / `vcruntime140.dll`。
- 生成过程依赖两部分：
  - 解析系统 `ucrt.lib`/`vcruntime.lib`（COFF archive）的符号表，按目标 DLL 归类，生成 `.def`（`Mile.UniCrt.Build.Tasks.dll`，C# 实现：`ImageArchive.cs` 解析器 + `SimplifiedBaseDefinitionGenerator` / `VcRuntimeBaseDefinitionGenerator` / `LibraryExtractListGenerator`）。
  - 调用 MSVC `LIB.exe`：把 `.def` 转成导入库；从 `libvcruntime.lib` 提取特定静态对象（`c11_atomic_support`/`locks`/`softmemtag`/`telemetry`/`winapi_thunks`/`threads`）合并进 vcruntime 库；x86 额外合并仓库内已提交的 `Mile.UniCrt.VcRuntimeBaseSpecial.x86.lib`。
- Rust 侧实测（stable 1.100，windows-msvc）：
  - rustc 链接时只显式加 `/defaultlib:msvcrt`；`libstd` 的 rlib 未嵌入额外 `/DEFAULTLIB` 指令。
  - rustc 不在命令行传 `/LIBPATH`，而是把 MSVC/SDK 库目录放进链接子进程的 `LIB` 环境变量。
  - 默认产物依赖 `VCRUNTIME140.dll` + 多个 `api-ms-win-crt-*.dll`。
  - link.exe 搜索顺序：`/LIBPATH` 参数目录优先于 `LIB` 环境变量；cargo 的 `cargo:rustc-link-search=native` 会变成 `/LIBPATH`，因此把生成的 `msvcrt.lib` 放进该目录即可覆盖系统默认库。
- 已安装 target：`x86_64-pc-windows-msvc`、`i686-pc-windows-msvc`、`aarch64-pc-windows-msvc`；VS 18 Enterprise 位于 `C:\Program Files\Microsoft Visual Studio\18\Enterprise`。

## 目标

新增一个可发布的 Rust crate（暂名 `mile-windows-unicrt`），作为依赖加入任意 windows-msvc Rust 项目后，使产物直接依赖 `ucrtbase.dll`，复刻 **Simplified Base** + **VcRuntime Wrapper** 两个对 Rust 有意义的特性。

## 不做的事

- 不做 Static Base：Rust 默认动态 CRT，静态 CRT 走 `-C crt-static` 自包含库，不适用。
- 不做 DisableRuntimeDebuggingFeature：Rust 不使用 debug CRT。
- 不修改现有 C# / MSBuild 构建产物；crate 独立成目录。

## 文件与模块

新增目录 `Mile.UniCrt.Rust/`（crate 根）：

```
Mile.UniCrt.Rust/
  Cargo.toml          # 包元数据、build-dependencies
  build.rs            # 构建入口
  src/lib.rs          # 文档型空 lib（说明用法），无运行时代码
  build/
    discovery.rs      # 定位 VS/MSVC(lib.exe)、Windows SDK(ucrt.lib)、VC(libvcruntime.lib)
    coff.rs           # COFF .lib 解析 + 符号按 DLL 归类（优先用 object crate，不行则手写）
    driver.rs         # 复刻 .targets：生成 .def -> lib.exe -> 提取对象 -> 合并 -> 输出
  examples/basic.rs   # 最小可验证示例
```

输出：在 `OUT_DIR` 生成 `msvcrt.lib`（rustc 默认请求名），并同时生成 `ucrt.lib`/`libucrt.lib`/`vcruntime.lib`/`libvcruntime.lib`（防御性覆盖，防止 std/未来变化引入这些 defaultlib）。`build.rs` 末尾 emit `cargo:rustc-link-search=native={OUT_DIR}`。

## 实现步骤（依赖顺序）

1. 搭 crate 骨架：`Cargo.toml`、`src/lib.rs`、空 `build.rs`，确认 `cargo build`（不做事）通过。
2. 实现 `build/discovery.rs`：
   - 优先读 `LIB` 环境变量（开发者命令行场景），定位含 `ucrt.lib` 的 SDK 目录与含 `vcruntime.lib`/`libvcruntime.lib` 的 VC 目录。
   - 回退：调 `vswhere.exe` 取 VS 安装路径 → 选最新 `VC\Tools\MSVC\<ver>` → `lib\<arch>`；读注册表 `HKLM\SOFTWARE\Microsoft\Windows Kits\Installed Roots\KitsRoot10` → `Lib\<ver>\ucrt\<arch>`。
   - 确定 `lib.exe` 路径（用 `Hostx64\x64\lib.exe`，靠 `/MACHINE` 支持全部目标架构）。
   - 架构映射：`CARGO_CFG_TARGET_ARCH` `x86`→`x86`/`X86`，`x86_64`→`x64`/`X64`，`aarch64`→`arm64`/`ARM64`。
3. 用 `object` crate 做探针，确认能从 `ucrt.lib`/`vcruntime.lib` 得到「符号 → 所属 DLL」映射；可行则在 `build/coff.rs` 封装三个能力（否则按 `ImageArchive.cs` 手写解析器）：
   - `list_symbols(lib, is_x86)` → 所有导入符号名集合（SimplifiedBase `.def` 用）。
   - `vcruntime_export_symbols(lib, is_x86)` → 从 `vcruntime140.dll`/`vcruntime140_1.dll` 导入、过滤 `__telemetry_main_`/`__vcrt_`、x86 过滤 `@` 后的符号集合（VcRuntimeBase `.def` 用）。
   - `find_object_members(lib, filter)` → 匹配过滤清单的归档成员名列表（提取对象用，复刻 `LibraryExtractListGenerator`）。
4. 实现 `build/driver.rs`，复刻 `Mile.UniCrt.targets` 的 `MileUniCrtGenerateLibraries`：
   - Simplified Base：解析 `ucrt.lib` → `Mile.UniCrt.SimplifiedBase.def`（`LIBRARY ucrtbase.dll`）→ `lib.exe /DEF /MACHINE /OUT:ucrt.lib`；复制为 `libucrt.lib`。
   - VcRuntime Wrapper：解析 `vcruntime.lib` → VcRuntimeBase `.def`（过滤后导入 `ucrtbase.dll`，x64 加 `_GetImageBase` 等 4 个符号）→ 生成 `vcruntime.lib`；从 `libvcruntime.lib` 提取指定对象（`lib.exe /EXTRACT`）后合并进 `vcruntime.lib`（x86 额外合并仓库内 `Mile.UniCrt.VcRuntimeBaseSpecial.x86.lib`，用 `CARGO_MANIFEST_DIR` 定位仓库路径）；复制为 `libvcruntime.lib`。
   - 合并 `msvcrt.lib = ucrt.lib + vcruntime.lib`，让 rustc 的 `/defaultlib:msvcrt` 命中我们的库。
   - 全部产物输出到 `OUT_DIR`。
5. `build.rs`：仅在 `CARGO_CFG_TARGET_FAMILY=windows` 且 `CARGO_CFG_TARGET_ENV=msvc` 时运行；否则直接返回。emit `cargo:rustc-link-search` 与必要的 `cargo:rerun-if-*`。
6. 文档：crate 内 `src/lib.rs` 顶部文档写用法；在仓库根 `ReadMe.md` 追加「Rust 用法」一节（不新建多余 md）。
7. 本地验证（见下）。

## 依赖与注意事项

- build-dependencies：`object`（COFF 解析，优先）；工具链发现不引入额外 crate（读 `LIB` 环境变量优先，回退 vswhere + 注册表，注册表用 `winreg` 或 `reg.exe`，尽量少依赖）。实现时锁定最小依赖集。
- 仅 MSVC 工具链可用：找不到 `lib.exe` 或基础库时，打印清晰错误并失败，不静默产出坏库。
- 依赖 cargo `link-search` → `/LIBPATH` 优先于 `LIB` 环境变量这一事实；用 dumpbin 验证生效。
- gnu target 与非 Windows：build.rs 早返回，零影响。
- x86 特殊处理：符号前导 `_` 与 `@` 过滤、`Mile.UniCrt.VcRuntimeBaseSpecial.x86.lib` 合并、机器类型 `X86`。
- ARM64EC：Rust 的 `aarch64-pc-windows-msvc` 走原生 ARM64，暂不处理 `/DEFARM64NATIVE` EC 成员，只生成原生 arm64 库；未来需要再加。

## 验证

1. 在 `Mile.UniCrt.Rust` 执行 `cargo build`，以及 `--target i686-pc-windows-msvc`、`--target aarch64-pc-windows-msvc`，确认 build.rs 成功生成各 `.lib` 且无编译错误。
2. 构建示例 bin 依赖该 crate，`cargo build` 后用 `dumpbin /dependents` 检查产物：应只依赖 `ucrtbase.dll`（及 kernel32 等），不再出现 `VCRUNTIME140.dll` 与 `api-ms-win-crt-*.dll`。
3. 与不依赖该 crate 的同示例对比，确认依赖集差异。
4. `cargo package --list`（或 dry-run）确认元数据齐全、可发布。

## 风险与应对

- `object` crate 对 Windows import lib 的符号/DLL 归类与 C# 版本不一致：先做探针验证；若不行，手写解析器（C# 逻辑已完全可读，移植可控）。
- build.rs 找不到工具链（普通 shell、无 `LIB`、无 vswhere）：优先读 `LIB` 兼容开发者命令行，回退路径失败时给出清晰错误。
- 生成的 `msvcrt.lib` 缺符号导致链接失败（如静态 vcruntime 对象未齐）：验证阶段用真实 `std` 示例链接；按 `.targets` 提取清单补齐。
- 链接器未优先采用我们的库（搜索顺序问题）：验证阶段用 dumpbin 确认；必要时覆盖全部可能的 defaultlib 名称。
- 打包体积：build.rs 运行时生成，crate 只含源码，体积小。
