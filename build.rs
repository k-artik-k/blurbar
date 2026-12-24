use std::env;
use std::fs;
use std::path::PathBuf;

/// Generates an x86_64 COFF object file containing the Windows `.rsrc` section
/// with the multi-resolution application icon (`RT_ICON` + `RT_GROUP_ICON`)
/// and Per-Monitor V2 DPI + Common Controls v6 application manifest (`RT_MANIFEST`).
///
/// Generating the COFF `.rsrc` directly in pure Rust avoids external dependencies
/// on `rc.exe` or 64-bit `windres.exe`, working identically on both GNU and MSVC targets.
fn main() {
    println!("cargo:rerun-if-changed=assets/blurbar.ico");
    println!("cargo:rerun-if-changed=build.rs");

    let ico_bytes = fs::read("assets/blurbar.ico").expect("failed to read assets/blurbar.ico");
    let manifest_xml = br#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<assembly xmlns="urn:schemas-microsoft-com:asm.v1" manifestVersion="1.0">
  <assemblyIdentity version="1.0.0.0" processorArchitecture="*" name="Kartikeya.BlurBar" type="win32"/>
  <description>BlurBar Screen Privacy Overlay</description>
  <dependency>
    <dependentAssembly>
      <assemblyIdentity type="win32" name="Microsoft.Windows.Common-Controls" version="6.0.0.0"
        processorArchitecture="*" publicKeyToken="6595b64144ccf1df" language="*"/>
    </dependentAssembly>
  </dependency>
  <application xmlns="urn:schemas-microsoft-com:asm.v3">
    <windowsSettings>
      <dpiAwareness xmlns="http://schemas.microsoft.com/SMI/2016/WindowsSettings">PerMonitorV2</dpiAwareness>
      <dpiAware xmlns="http://schemas.microsoft.com/SMI/2005/WindowsSettings">true/pm</dpiAware>
    </windowsSettings>
  </application>
  <compatibility xmlns="urn:schemas-microsoft-com:compatibility.v1">
    <application>
      <supportedOS Id="{8e0f7a12-bfb3-4fe8-b9a5-48fd50a15a9a}"/>
    </application>
  </compatibility>
</assembly>
"#;

    let (icons, group_icon) = parse_ico(&ico_bytes);
    let obj_bytes = build_coff_rsrc(&icons, &group_icon, manifest_xml);

    let out_dir = PathBuf::from(env::var("OUT_DIR").unwrap());
    let obj_path = out_dir.join("resources.o");
    fs::write(&obj_path, obj_bytes).expect("failed to write resources.o");
    println!("cargo:rustc-link-arg={}", obj_path.display());
}

fn parse_ico(ico: &[u8]) -> (Vec<Vec<u8>>, Vec<u8>) {
    assert!(ico.len() >= 6, "invalid ICO header");
    let count = u16::from_le_bytes([ico[4], ico[5]]) as usize;
    assert!(ico.len() >= 6 + count * 16, "truncated ICO directory");

    let mut icons = Vec::with_capacity(count);
    let mut grp = Vec::with_capacity(6 + count * 14);
    grp.extend_from_slice(&ico[0..6]); // idReserved, idType=1, idCount

    for i in 0..count {
        let entry = &ico[6 + i * 16..6 + (i + 1) * 16];
        let size = u32::from_le_bytes([entry[8], entry[9], entry[10], entry[11]]) as usize;
        let offset = u32::from_le_bytes([entry[12], entry[13], entry[14], entry[15]]) as usize;
        icons.push(ico[offset..offset + size].to_vec());

        // GRPICONDIRENTRY is 14 bytes (first 12 bytes match ICONDIRENTRY + 2-byte nID)
        grp.extend_from_slice(&entry[0..12]);
        grp.extend_from_slice(&((i + 1) as u16).to_le_bytes());
    }

    (icons, grp)
}

fn build_coff_rsrc(icons: &[Vec<u8>], group_icon: &[u8], manifest: &[u8]) -> Vec<u8> {
    // Resource tree:
    // Root: 3 type entries: RT_ICON (3), RT_GROUP_ICON (14), RT_MANIFEST (24)
    //   RT_ICON:       N name entries (1..=N) -> lang 0x0409 -> DataEntry
    //   RT_GROUP_ICON: 1 name entry (1)      -> lang 0x0409 -> DataEntry
    //   RT_MANIFEST:   1 name entry (1)      -> lang 0x0409 -> DataEntry
    const RT_ICON: u32 = 3;
    const RT_GROUP_ICON: u32 = 14;
    const RT_MANIFEST: u32 = 24;
    const LANG_EN_US: u32 = 0x0409;

    // Layout inside `.rsrc`:
    // 1. Directory tables & entries
    // 2. Data entries (16 bytes each)
    // 3. Raw payloads (4-byte aligned)

    let dir_hdr = 16usize;
    let dir_ent = 8usize;
    let data_ent = 16usize;

    let n_types = 3usize;
    let n_icons = icons.len();
    let total_leaf_items = n_icons + 1 + 1;

    // Offsets within .rsrc
    let off_root = 0usize;
    let off_type_icon = off_root + dir_hdr + n_types * dir_ent;
    let off_type_group = off_type_icon + dir_hdr + n_icons * dir_ent;
    let off_type_manifest = off_type_group + dir_hdr + dir_ent;

    let off_langs_start = off_type_manifest + dir_hdr + dir_ent;
    let lang_dir_sz = dir_hdr + dir_ent; // each has 1 lang entry (0x0409)
    let off_data_entries = off_langs_start + total_leaf_items * lang_dir_sz;
    let mut cursor = off_data_entries + total_leaf_items * data_ent;

    let mut payload_offsets = Vec::with_capacity(total_leaf_items);
    let mut payloads: Vec<&[u8]> = Vec::with_capacity(total_leaf_items);
    for ic in icons {
        cursor = (cursor + 3) & !3;
        payload_offsets.push(cursor);
        payloads.push(ic);
        cursor += ic.len();
    }
    cursor = (cursor + 3) & !3;
    payload_offsets.push(cursor);
    payloads.push(group_icon);
    cursor += group_icon.len();

    cursor = (cursor + 3) & !3;
    payload_offsets.push(cursor);
    payloads.push(manifest);
    cursor += manifest.len();

    let rsrc_size = (cursor + 3) & !3;
    let mut rsrc = vec![0u8; rsrc_size];
    let mut relocs: Vec<u32> = Vec::with_capacity(total_leaf_items);

    let write_dir_hdr = |buf: &mut [u8], off: usize, n_id: u16| {
        buf[off + 14..off + 16].copy_from_slice(&n_id.to_le_bytes());
    };
    let write_dir_ent = |buf: &mut [u8], off: usize, id: u32, val: u32| {
        buf[off..off + 4].copy_from_slice(&id.to_le_bytes());
        buf[off + 4..off + 8].copy_from_slice(&val.to_le_bytes());
    };

    // Root directory (sorted ascending by ID: 3, 14, 24)
    write_dir_hdr(&mut rsrc, off_root, 3);
    write_dir_ent(&mut rsrc, off_root + dir_hdr, RT_ICON, 0x8000_0000 | off_type_icon as u32);
    write_dir_ent(&mut rsrc, off_root + dir_hdr + dir_ent, RT_GROUP_ICON, 0x8000_0000 | off_type_group as u32);
    write_dir_ent(&mut rsrc, off_root + dir_hdr + 2 * dir_ent, RT_MANIFEST, 0x8000_0000 | off_type_manifest as u32);

    // Type directories
    write_dir_hdr(&mut rsrc, off_type_icon, n_icons as u16);
    for i in 0..n_icons {
        let lang_off = off_langs_start + i * lang_dir_sz;
        write_dir_ent(&mut rsrc, off_type_icon + dir_hdr + i * dir_ent, (i + 1) as u32, 0x8000_0000 | lang_off as u32);
    }

    write_dir_hdr(&mut rsrc, off_type_group, 1);
    let group_lang_off = off_langs_start + n_icons * lang_dir_sz;
    write_dir_ent(&mut rsrc, off_type_group + dir_hdr, 1, 0x8000_0000 | group_lang_off as u32);

    write_dir_hdr(&mut rsrc, off_type_manifest, 1);
    let manifest_lang_off = off_langs_start + (n_icons + 1) * lang_dir_sz;
    write_dir_ent(&mut rsrc, off_type_manifest + dir_hdr, 1, 0x8000_0000 | manifest_lang_off as u32);

    // Language directories -> Data entries -> Payloads
    for i in 0..total_leaf_items {
        let lang_off = off_langs_start + i * lang_dir_sz;
        let de_off = off_data_entries + i * data_ent;
        write_dir_hdr(&mut rsrc, lang_off, 1);
        write_dir_ent(&mut rsrc, lang_off + dir_hdr, LANG_EN_US, de_off as u32);

        let p_off = payload_offsets[i];
        let p = payloads[i];
        // Data entry: OffsetToData (relocated via IMAGE_REL_AMD64_ADDR32NB relative to `.rsrc`), Size, CodePage, Reserved
        rsrc[de_off..de_off + 4].copy_from_slice(&(p_off as u32).to_le_bytes());
        rsrc[de_off + 4..de_off + 8].copy_from_slice(&(p.len() as u32).to_le_bytes());
        relocs.push(de_off as u32);

        rsrc[p_off..p_off + p.len()].copy_from_slice(p);
    }

    // Build x86_64 COFF Object File:
    //   20-byte COFF Header (Machine = 0x8664 AMD64, NumberOfSections = 1)
    //   40-byte Section Header (`.rsrc`)
    //   rsrc bytes
    //   relocations (10 bytes each, Type = 3 IMAGE_REL_AMD64_ADDR32NB, SymbolTableIndex = 0)
    //   Symbol Table (1 symbol: `.rsrc`, 18 bytes)
    //   String Table (4-byte size = 4)
    let raw_ptr = 20u32 + 40u32;
    let reloc_ptr = raw_ptr + rsrc.len() as u32;
    let sym_ptr = reloc_ptr + (relocs.len() as u32) * 10;

    let mut obj = Vec::with_capacity(sym_ptr as usize + 18 + 4);
    // COFF Header
    obj.extend_from_slice(&0x8664u16.to_le_bytes()); // IMAGE_FILE_MACHINE_AMD64
    obj.extend_from_slice(&1u16.to_le_bytes());      // NumberOfSections
    obj.extend_from_slice(&0u32.to_le_bytes());      // TimeDateStamp
    obj.extend_from_slice(&sym_ptr.to_le_bytes());   // PointerToSymbolTable
    obj.extend_from_slice(&1u32.to_le_bytes());      // NumberOfSymbols
    obj.extend_from_slice(&0u16.to_le_bytes());      // SizeOfOptionalHeader
    obj.extend_from_slice(&0u16.to_le_bytes());      // Characteristics

    // Section Header `.rsrc`
    obj.extend_from_slice(b".rsrc\0\0\0");
    obj.extend_from_slice(&0u32.to_le_bytes());              // VirtualSize
    obj.extend_from_slice(&0u32.to_le_bytes());              // VirtualAddress
    obj.extend_from_slice(&(rsrc.len() as u32).to_le_bytes());
    obj.extend_from_slice(&raw_ptr.to_le_bytes());
    obj.extend_from_slice(&reloc_ptr.to_le_bytes());
    obj.extend_from_slice(&0u32.to_le_bytes());              // PointerToLinenumbers
    obj.extend_from_slice(&(relocs.len() as u16).to_le_bytes());
    obj.extend_from_slice(&0u16.to_le_bytes());              // NumberOfLinenumbers
    obj.extend_from_slice(&0x4000_0040u32.to_le_bytes());    // INITIALIZED_DATA | READ

    // Section raw data
    obj.extend_from_slice(&rsrc);

    // Relocations
    for r_off in relocs {
        obj.extend_from_slice(&r_off.to_le_bytes()); // VirtualAddress within section
        obj.extend_from_slice(&0u32.to_le_bytes());  // SymbolTableIndex (0 = `.rsrc`)
        obj.extend_from_slice(&3u16.to_le_bytes());  // IMAGE_REL_AMD64_ADDR32NB
    }

    // Symbol Table: 18-byte symbol `.rsrc` (SectionNumber = 1, StorageClass = 3 IMAGE_SYM_CLASS_STATIC)
    obj.extend_from_slice(b".rsrc\0\0\0");
    obj.extend_from_slice(&0u32.to_le_bytes()); // Value = 0
    obj.extend_from_slice(&1i16.to_le_bytes()); // SectionNumber = 1
    obj.extend_from_slice(&0u16.to_le_bytes()); // Type
    obj.push(3);                                // StorageClass = STATIC
    obj.push(0);                                // NumberOfAuxSymbols

    // Empty String Table (4 bytes length = 4)
    obj.extend_from_slice(&4u32.to_le_bytes());
    obj
}
