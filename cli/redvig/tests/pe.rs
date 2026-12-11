//! Minimal PE (portable executable) import-directory parser.
//!
//! Used by the Windows static C runtime check (specs/cli/rust.md, § Targets): a
//! Windows `redvig.exe` must not import the Visual C++ redistributable C
//! runtime (`vcruntime*.dll`, `msvcp*.dll`, `api-ms-win-crt-*.dll`). Parses the
//! import table by hand; no dependencies.

/// PE32+ magic. PE32 (0x10B) is also accepted for robustness.
const MAGIC_PE32: u16 = 0x10B;
const MAGIC_PE32_PLUS: u16 = 0x20B;

/// RVA directory index of the import table (data directory #1).
/// Section header and descriptor size constants are read from the file.
const DIRECTORY_START: usize = 0x60; // offset of the first data directory (96 bytes)
const IMPORT_DIRECTORY_INDEX: usize = 1;

/// One IMAGE_IMPORT_DESCRIPTOR: 20 bytes for PE32, 28 for PE32+.
fn descriptor_size(magic: u16) -> Result<usize, String> {
    match magic {
        MAGIC_PE32 => Ok(20),
        MAGIC_PE32_PLUS => Ok(28),
        _ => Err(format!("unsupported optional header magic 0x{magic:04x} (not a PE file?)")),
    }
}

fn rd_u16(pe: &[u8], offset: usize) -> Result<u16, String> {
    let bytes = pe
        .get(offset..offset + 2)
        .ok_or_else(|| format!("truncated file: reading u16 at 0x{offset:x}"))?;
    Ok(u16::from_le_bytes([bytes[0], bytes[1]]))
}

fn rd_u32(pe: &[u8], offset: usize) -> Result<u32, String> {
    let bytes = pe
        .get(offset..offset + 4)
        .ok_or_else(|| format!("truncated file: reading u32 at 0x{offset:x}"))?;
    Ok(u32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]))
}

struct Section {
    virtual_size: u32,
    virtual_address: u32,
    size_of_raw_data: u32,
    pointer_to_raw_data: u32,
}

impl Section {
    /// Translate a section RVA to a file offset.
    fn to_file_offset(&self, rva: u32) -> Option<usize> {
        let start = self.virtual_address as u64;
        let len = u64::from(self.size_of_raw_data.max(self.virtual_size));
        if start <= u64::from(rva) && u64::from(rva) < start + len {
            Some(self.pointer_to_raw_data as usize + (rva - self.virtual_address) as usize)
        } else {
            None
        }
    }
}

/// Collect the DLL names imported by a PE file.
///
/// Returns an error if the file is not a well-formed PE. The caller compares
/// the names against the redistributable-C-runtime patterns.
pub fn dll_names(pe: &[u8]) -> Result<Vec<String>, String> {
    if pe.len() < 0x40 {
        return Err("truncated file: DOS header missing".to_string());
    }
    if pe[0] != b'M' || pe[1] != b'Z' {
        return Err("not a MZ file (DOS header missing)".to_string());
    }
    let e_lfanew = rd_u32(pe, 0x3C)? as usize;
    let pe_signature = pe
        .get(e_lfanew..e_lfanew + 4)
        .ok_or_else(|| "truncated file: PE signature missing".to_string())?;
    if pe_signature != b"PE\0\0" {
        return Err("bad PE signature".to_string());
    }

    // COFF file header (20 bytes).
    let coff = e_lfanew + 4;
    if pe.len() < coff + 20 {
        return Err("truncated file: COFF header missing".to_string());
    }
    let number_of_sections = rd_u16(pe, coff + 2)? as usize;
    let size_of_optional_header = rd_u16(pe, coff + 16)? as usize;

    // Optional header.
    let optional = coff + 20;
    let magic = rd_u16(pe, optional)?;
    let descriptor_size = descriptor_size(magic)?;

    let number_of_rva_and_sizes = rd_u32(pe, optional + 0x5C)? as usize;
    if number_of_rva_and_sizes <= IMPORT_DIRECTORY_INDEX {
        return Ok(Vec::new());
    }
    // Import directory entry: VirtualAddress (+0), Size (+4).
    let import_rva = rd_u32(pe, optional + DIRECTORY_START + IMPORT_DIRECTORY_INDEX * 8)?;
    let import_size = rd_u32(pe, optional + DIRECTORY_START + IMPORT_DIRECTORY_INDEX * 8 + 4)?;
    if import_rva == 0 {
        return Ok(Vec::new());
    }
    if import_size < descriptor_size as u32 {
        return Err("import directory size is too small".to_string());
    }

    // Section headers sit right after the optional header.
    let sections_start = optional + size_of_optional_header;
    if pe.len() < sections_start + number_of_sections * 40 {
        return Err("truncated file: section headers missing".to_string());
    }
    let mut sections = Vec::new();
    for i in 0..number_of_sections {
        let sh = sections_start + i * 40;
        sections.push(Section {
            virtual_size: rd_u32(pe, sh + 8)?,
            virtual_address: rd_u32(pe, sh + 12)?,
            size_of_raw_data: rd_u32(pe, sh + 16)?,
            pointer_to_raw_data: rd_u32(pe, sh + 20)?,
        });
    }

    let import_offset = sections
        .iter()
        .find_map(|s| s.to_file_offset(import_rva))
        .ok_or_else(|| format!("import directory RVA 0x{import_rva:x} is not covered by any section"))?;

    let mut names = Vec::new();
    let mut guard = 0usize;
    let max_entries = 256usize; // defensive cap against corrupt tables
    loop {
        if guard >= max_entries {
            return Err("too many import descriptors (corrupt import directory?)".to_string());
        }
        let desc_offset = import_offset + guard * descriptor_size;
        if desc_offset + descriptor_size > pe.len() {
            // No terminator in the file. The directory size is advisory; treat
            // the file end as the end of the table.
            break;
        }
        let desc = &pe[desc_offset..desc_offset + descriptor_size];
        if desc.iter().all(|&b| b == 0) {
            break;
        }
        let name_rva = rd_u32(pe, desc_offset + 12)?;
        let name = read_name(pe, &sections, name_rva)?;
        names.push(name);
        guard += 1;
    }
    Ok(names)
}

/// Read a NUL-terminated DLL name at a section RVA.
fn read_name(pe: &[u8], sections: &[Section], name_rva: u32) -> Result<String, String> {
    if name_rva == 0 {
        return Err("import descriptor has an empty name field".to_string());
    }
    let offset = sections
        .iter()
        .find_map(|s| s.to_file_offset(name_rva))
        .ok_or_else(|| format!("name RVA 0x{name_rva:x} is not covered by any section"))?;
    if offset >= pe.len() {
        return Err("DLL name offset is beyond end of file".to_string());
    }
    let end = offset + pe[offset..]
        .iter()
        .position(|&b| b == 0)
        .ok_or_else(|| "DLL name is not NUL-terminated".to_string())?;
    Ok(String::from_utf8_lossy(&pe[offset..end]).into_owned())
}

/// Does a DLL name match the forbidden redistributable C runtime patterns?
/// (specs/cli/rust.md, § Targets — case-insensitive.)
pub fn is_redistributable_crt(name: &str) -> bool {
    let n = name.to_ascii_lowercase();
    (n.starts_with("vcruntime") && n.ends_with(".dll"))
        || (n.starts_with("msvcp") && n.ends_with(".dll"))
        || (n.starts_with("api-ms-win-crt-") && n.ends_with(".dll"))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Build a minimal PE32+ fixture with the given DLL names imported.
    ///
    /// Layout: one section (`.text`) holding the import descriptor table
    /// (28 bytes each) followed by one NUL-terminated name string per import.
    fn fixture_pe(imports: &[&str]) -> Vec<u8> {
        let mut buf = vec![0u8; 0x2000];

        // DOS header.
        buf[0] = b'M';
        buf[1] = b'Z';
        let e_lfanew = 0x80u32;
        buf[0x3C..0x40].copy_from_slice(&e_lfanew.to_le_bytes());

        // PE signature + COFF header at 0x80.
        let pe = e_lfanew as usize;
        buf[pe..pe + 4].copy_from_slice(b"PE\0\0");
        let coff = pe + 4;
        buf[coff..coff + 2].copy_from_slice(&0x8664u16.to_le_bytes()); // machine: x86_64
        buf[coff + 2..coff + 4].copy_from_slice(&1u16.to_le_bytes()); // one section
        let size_of_optional_header = 0xE0usize; // 96-byte fixed header + 16 directories
        buf[coff + 16..coff + 18].copy_from_slice(&(size_of_optional_header as u16).to_le_bytes());

        // Optional header (PE32+).
        let opt = coff + 20;
        buf[opt..opt + 2].copy_from_slice(&MAGIC_PE32_PLUS.to_le_bytes());
        buf[opt + 0x5C..opt + 0x60].copy_from_slice(&16u32.to_le_bytes());
        let dir = opt + DIRECTORY_START + IMPORT_DIRECTORY_INDEX * 8;
        buf[dir..dir + 4].copy_from_slice(&0x1000u32.to_le_bytes()); // table RVA
        let descriptor_size = 28usize;
        buf[dir + 4..dir + 8].copy_from_slice(&(((imports.len() + 1) * descriptor_size) as u32).to_le_bytes());

        // One section: .text, RVA 0x1000, file offset 0x200, raw size 0x400.
        let sh = opt + size_of_optional_header;
        buf[sh..sh + 8].copy_from_slice(b".text\0\0\0");
        buf[sh + 8..sh + 12].copy_from_slice(&0x400u32.to_le_bytes());
        buf[sh + 12..sh + 16].copy_from_slice(&0x1000u32.to_le_bytes());
        buf[sh + 16..sh + 20].copy_from_slice(&0x400u32.to_le_bytes());
        buf[sh + 20..sh + 24].copy_from_slice(&0x200u32.to_le_bytes());

        // Section data: descriptors, zero terminator, then name strings.
        let table_offset = 0x200usize; // file offset of the section start
        let mut string_offset = (imports.len() + 1) * descriptor_size;
        for (i, name) in imports.iter().enumerate() {
            let desc = table_offset + i * descriptor_size;
            let name_rva = 0x1000u32 + string_offset as u32;
            buf[desc + 12..desc + 16].copy_from_slice(&name_rva.to_le_bytes()); // Name RVA

            let name_offset = table_offset + string_offset;
            buf[name_offset..name_offset + name.len()].copy_from_slice(name.as_bytes());
            string_offset += name.len() + 1;
        }

        buf
    }

    #[test]
    fn parses_fixture_names() {
        let pe = fixture_pe(&["KERNEL32.dll", "api-ms-win-crt-runtime-l1-2-0.dll"]);
        let names = dll_names(&pe).expect("fixture must parse");
        assert_eq!(names, vec!["KERNEL32.dll", "api-ms-win-crt-runtime-l1-2-0.dll"]);
    }

    #[test]
    fn fixture_with_no_imports_yields_no_names() {
        let pe = fixture_pe(&[]);
        assert!(dll_names(&pe).expect("empty fixture must parse").is_empty());
    }

    #[test]
    fn rejects_garbage() {
        assert!(dll_names(&[]).is_err());
        assert!(dll_names(b"not a pe").is_err());
        assert!(dll_names(&[b'M', b'Z']).is_err());
    }

    #[test]
    fn rejects_bad_optional_header_magic() {
        let mut pe = fixture_pe(&["KERNEL32.dll"]);
        // Corrupt the magic (offset: e_lfanew 0x80 + 4 + 20 = 0x98).
        pe[0x98] = 0xFF;
        pe[0x99] = 0xFF;
        assert!(dll_names(&pe).is_err());
    }

    #[test]
    fn redistributable_crt_patterns_are_case_insensitive() {
        for name in [
            "VCRUNTIME140.dll",
            "vcruntime140_1.dll",
            "msvcp140.dll",
            "msvcp.dll",
            "api-ms-win-crt-runtime-l1-2-0.dll",
            "API-MS-WIN-CRT-CONVERSION-L1-1-0.DLL",
        ] {
            assert!(is_redistributable_crt(name), "{name} should match");
        }
        for name in [
            "KERNEL32.dll",
            "api-ms-win-crt.dll", // missing the trailing dash — must not match
            "vcruntime-not-a-dll",
            "ntdll.dll",
        ] {
            assert!(!is_redistributable_crt(name), "{name} should not match");
        }
    }

    #[test]
    fn finds_bad_imports_in_fixture() {
        let pe = fixture_pe(&["KERNEL32.dll", "VCRUNTIME140.dll", "api-ms-win-crt-runtime-l1-2-0.dll"]);
        let imports = dll_names(&pe).expect("fixture must parse");
        let bad: Vec<&str> = imports
            .iter()
            .map(String::as_str)
            .filter(|n| is_redistributable_crt(n))
            .collect();
        assert_eq!(bad, vec!["VCRUNTIME140.dll", "api-ms-win-crt-runtime-l1-2-0.dll"]);
    }
}
