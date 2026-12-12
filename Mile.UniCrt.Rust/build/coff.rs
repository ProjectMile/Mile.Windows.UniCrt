//! Minimal COFF archive (`.lib`) parser, ported from
//! `Mile.UniCrt.Build.Tasks/ImageArchive.cs`.
//!
//! Windows import libraries are COFF archives. Each import symbol is recorded
//! in the archive's first linker member (`/`) as a mapping from the symbol
//! name to the archive member that defines the import; that member's *name* is
//! the DLL the symbol is imported from (e.g. `api-ms-win-crt-runtime-l1-1-0.dll`
//! or `vcruntime140.dll`). Reading that mapping lets us rebuild `.def` files
//! that redirect every symbol to `ucrtbase.dll`.

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::Path;

use crate::discovery::Arch;

const START: &[u8; 8] = b"!<arch>\n";
const MEMBER_HEADER_SIZE: usize = 60;

const LINKER_MEMBER: &str = "/               "; // 16 bytes
const LONGNAMES_MEMBER: &str = "//              "; // 16 bytes
const EC_SYMBOLS_MEMBER: &str = "/<ECSYMBOLS>/   "; // 16 bytes

#[derive(Clone)]
struct Member {
    /// Raw 16-byte name field from the header (used to spot special members).
    raw_name: String,
    /// Resolved display name (DLL name / object path / etc.).
    name: String,
    offset: usize,
    content: Vec<u8>,
}

pub struct Archive {
    symbols: Vec<Symbol>,
    /// ARM64EC symbol table (`/<ECSYMBOLS>/`), present in hybrid ARM64X
    /// archives. Resolves ARM64EC symbol names to the same members as `symbols`.
    ec_symbols: Vec<Symbol>,
}

#[derive(Clone)]
struct Symbol {
    key: String,
    value: String,
}

impl Archive {
    pub fn parse(path: &Path) -> Result<Self, String> {
        let data = fs::read(path).map_err(|e| format!("read {}: {e}", path.display()))?;
        if data.len() < 8 || &data[..8] != START {
            return Err(format!("{} is not a COFF archive", path.display()));
        }

        let mut offset = 8usize;
        let mut members: Vec<Member> = Vec::new();
        while offset + MEMBER_HEADER_SIZE <= data.len() {
            // The first linker member references members by their *header*
            // offset, so record it before skipping the header.
            let header_offset = offset;
            let header = &data[offset..offset + MEMBER_HEADER_SIZE];
            let end = &header[58..60];
            if end != b"`\n" {
                break;
            }
            let raw_name = String::from_utf8_lossy(&header[0..16]).into_owned();
            let size_str = String::from_utf8_lossy(&header[48..58]).trim().to_string();
            let size: usize = size_str
                .parse()
                .map_err(|_| format!("invalid archive member size: {size_str:?}"))?;
            offset += MEMBER_HEADER_SIZE;
            if offset + size > data.len() {
                break;
            }
            let content = data[offset..offset + size].to_vec();
            members.push(Member {
                raw_name: raw_name.clone(),
                name: raw_name,
                offset: header_offset,
                content,
            });
            offset += size;
            // Align to the next even address.
            offset = (offset + 1) & !1;
        }

        let first_linker = members.iter().position(|m| m.raw_name == LINKER_MEMBER);
        let longnames = members.iter().position(|m| m.raw_name == LONGNAMES_MEMBER);
        let ec_symbols_member = members.iter().position(|m| m.raw_name == EC_SYMBOLS_MEMBER);

        // Resolve member names (long names live in the `//` member).
        if let Some(ln_idx) = longnames {
            let longnames_data = members[ln_idx].content.clone();
            for i in 0..members.len() {
                let raw = members[i].raw_name.clone();
                let Some(slash) = raw.find('/') else { continue };
                let resolved = if slash == 0 {
                    let off: usize = raw[1..]
                        .trim()
                        .parse()
                        .unwrap_or(usize::MAX);
                    if off >= longnames_data.len() {
                        continue;
                    }
                    let end = longnames_data[off..]
                        .iter()
                        .position(|&b| b == 0)
                        .map(|p| off + p)
                        .unwrap_or(longnames_data.len());
                    String::from_utf8_lossy(&longnames_data[off..end]).into_owned()
                } else {
                    raw[..slash].to_string()
                };
                members[i].name = resolved;
            }
        } else {
            // No longnames member: names without a '/' are kept, else truncated.
            for i in 0..members.len() {
                let raw = members[i].raw_name.clone();
                if let Some(slash) = raw.find('/') {
                    if slash > 0 {
                        members[i].name = raw[..slash].to_string();
                    }
                }
            }
        }

        let symbols = match first_linker {
            Some(li) => parse_linker_member(&members, li),
            None => Vec::new(),
        };
        let ec_symbols = match ec_symbols_member {
            Some(ec) => parse_ec_symbols_member(&members, ec),
            None => Vec::new(),
        };

        Ok(Archive { symbols, ec_symbols })
    }
}

/// Split a member's trailing symbol-name block on NUL and pair each name with
/// the member index recorded for it.
fn collect_symbols(members: &[Member], value_indices: &[usize], names: &[u8]) -> Vec<Symbol> {
    let raw = String::from_utf8_lossy(names);
    let strings: Vec<&str> = raw.split('\0').collect();
    value_indices
        .iter()
        .enumerate()
        .map(|(i, &vi)| Symbol {
            key: strings.get(i).copied().unwrap_or("").to_string(),
            value: members.get(vi).map(|m| m.name.clone()).unwrap_or_default(),
        })
        .collect()
}

/// Parse the first linker member: big-endian `count`, `count` big-endian member
/// header offsets, then null-terminated symbol names.
fn parse_linker_member(members: &[Member], index: usize) -> Vec<Symbol> {
    let content = &members[index].content;
    if content.len() < 4 {
        return Vec::new();
    }
    let count = u32::from_be_bytes([content[0], content[1], content[2], content[3]]) as usize;
    let mut cur = 4usize;
    let mut value_indices: Vec<usize> = Vec::with_capacity(count);
    for _ in 0..count {
        if cur + 4 > content.len() {
            break;
        }
        let member_offset =
            u32::from_be_bytes([content[cur], content[cur + 1], content[cur + 2], content[cur + 3]])
                as usize;
        cur += 4;
        let idx = members
            .iter()
            .position(|m| m.offset == member_offset)
            .unwrap_or(0);
        value_indices.push(idx);
    }
    collect_symbols(members, &value_indices, &content[cur..])
}

/// Parse the ARM64EC symbol table (`/<ECSYMBOLS>/`): little-endian `count`,
/// `count` little-endian `u16` member indices (relative to the table member
/// itself), then null-terminated symbol names. Mirrors `ImageArchive.Parse`.
fn parse_ec_symbols_member(members: &[Member], index: usize) -> Vec<Symbol> {
    let content = &members[index].content;
    if content.len() < 4 {
        return Vec::new();
    }
    let count = u32::from_le_bytes([content[0], content[1], content[2], content[3]]) as usize;
    let mut cur = 4usize;
    let mut value_indices: Vec<usize> = Vec::with_capacity(count);
    for _ in 0..count {
        if cur + 2 > content.len() {
            break;
        }
        let relative = u16::from_le_bytes([content[cur], content[cur + 1]]) as usize;
        cur += 2;
        value_indices.push(index + relative);
    }
    collect_symbols(members, &value_indices, &content[cur..])
}

/// Every imported symbol name declared by the archive (sorted, de-duplicated),
/// mirroring `ImageArchive.ListSymbols`.
pub fn list_symbols(path: &Path, is_x86: bool) -> Result<BTreeSet<String>, String> {
    let archive = Archive::parse(path)?;
    Ok(flatten(&categorize_symbols(&archive.symbols, is_x86)))
}

/// ARM64EC counterpart of [`list_symbols`]: every symbol declared by the
/// `/<ECSYMBOLS>/` table, used to build the `.Arm64EC.def` files.
pub fn list_ec_symbols(path: &Path) -> Result<BTreeSet<String>, String> {
    let archive = Archive::parse(path)?;
    Ok(flatten(&categorize_symbols(&archive.ec_symbols, false)))
}

/// Symbols imported from `vcruntime140.dll` / `vcruntime140_1.dll`, filtered the
/// same way `VcRuntimeBaseDefinitionGenerator` filters them, ready to be
/// re-exported from `ucrtbase.dll`. On x64 the `_GetImageBase` family (exported
/// by `ucrtbase.dll`) is added, matching the original generator.
pub fn vcruntime_export_symbols(path: &Path, arch: Arch) -> Result<BTreeSet<String>, String> {
    let archive = Archive::parse(path)?;
    let is_x86 = arch.is_x86();
    let mut out = vcruntime_categories(&archive.symbols, is_x86);
    if matches!(arch, Arch::X64) {
        add_image_base_symbols(&mut out);
    }
    Ok(out)
}

/// ARM64EC counterpart of [`vcruntime_export_symbols`]. The original generator
/// reads the `/<ECSYMBOLS>/` table and always adds the `_GetImageBase` family.
pub fn vcruntime_ec_export_symbols(path: &Path) -> Result<BTreeSet<String>, String> {
    let archive = Archive::parse(path)?;
    let mut out = vcruntime_categories(&archive.ec_symbols, false);
    add_image_base_symbols(&mut out);
    Ok(out)
}

/// Keep only the `vcruntime140*.dll` imports that may be re-exported from
/// `ucrtbase.dll`.
fn vcruntime_categories(symbols: &[Symbol], is_x86: bool) -> BTreeSet<String> {
    let categories = categorize_symbols(symbols, is_x86);
    let mut out = BTreeSet::new();
    for (member_name, syms) in &categories {
        let lower = member_name.to_ascii_lowercase();
        if lower != "vcruntime140.dll" && lower != "vcruntime140_1.dll" {
            continue;
        }
        for s in syms {
            if s.contains("__telemetry_main_") || s.contains("__vcrt_") {
                continue;
            }
            // Skip stdcall-decorated symbols on x86 (those live elsewhere).
            if is_x86 && s.contains('@') {
                continue;
            }
            out.insert(s.clone());
        }
    }
    out
}

fn add_image_base_symbols(out: &mut BTreeSet<String>) {
    for s in ["_GetImageBase", "_GetThrowImageBase", "_SetImageBase", "_SetThrowImageBase"] {
        out.insert(s.to_string());
    }
}

fn flatten(categories: &BTreeMap<String, BTreeSet<String>>) -> BTreeSet<String> {
    let mut out = BTreeSet::new();
    for set in categories.values() {
        for s in set {
            out.insert(s.clone());
        }
    }
    out
}

/// Archive member names (object paths) whose name contains any of the filter
/// substrings, mirroring `LibraryExtractListGenerator` (which scans both the
/// native and the ARM64EC symbol tables).
pub fn find_extract_members(
    path: &Path,
    is_x86: bool,
    filters: &[&str],
) -> Result<Vec<String>, String> {
    let archive = Archive::parse(path)?;
    let mut out = BTreeSet::new();
    for symbols in [&archive.symbols, &archive.ec_symbols] {
        if symbols.is_empty() {
            continue;
        }
        for member_name in categorize_symbols(symbols, is_x86).keys() {
            let lower = member_name.to_ascii_lowercase();
            for f in filters {
                if lower.contains(&f.to_ascii_lowercase()) {
                    out.insert(member_name.clone());
                    break;
                }
            }
        }
    }
    Ok(out.into_iter().collect())
}

/// Group symbols by the member (DLL / object) they belong to, applying the same
/// name-trimming rules as `ImageArchive.CategorizeSymbols`.
fn categorize_symbols(symbols: &[Symbol], is_x86: bool) -> BTreeMap<String, BTreeSet<String>> {
    let mut result: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
    for sym in symbols {
        result.entry(sym.value.clone()).or_default();
        if sym.key.is_empty() {
            continue;
        }
        if sym.key.as_bytes()[0] == 0x7f
            || sym.key == "__NULL_IMPORT_DESCRIPTOR"
            || sym.key.starts_with("__IMPORT_DESCRIPTOR_")
        {
            continue;
        }

        let trimmed: String = if let Some(rest) = sym.key.strip_prefix('#') {
            rest.to_string()
        } else {
            const PREFIXES: [(&str, usize); 4] = [
                ("__imp_aux_", 10),
                ("__imp_", 6),
                ("__auximpcopy_", 12),
                ("__impchk_", 9),
            ];
            let mut trim_idx: Option<usize> = None;
            for (p, len) in PREFIXES {
                if sym.key.starts_with(p) {
                    trim_idx = Some(len);
                    break;
                }
            }
            let mut t = sym.key.clone();
            if let Some(idx) = trim_idx {
                t = t[idx..].to_string();
                // If the stripped name is itself a symbol key, it is code;
                // otherwise it is imported data and must be marked `DATA`.
                let is_code = symbols.iter().any(|s| s.key == t);
                if !is_code {
                    t.push_str(" DATA");
                }
            }
            t
        };

        let mut final_name = trimmed;
        if is_x86 {
            if let Some(stripped) = final_name.strip_prefix('_') {
                final_name = stripped.to_string();
            }
        }
        result.get_mut(&sym.value).unwrap().insert(final_name);
    }
    result
}
