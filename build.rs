use std::env;
use std::fs;
use std::path::PathBuf;

/// Generates an x86_64 COFF object file containing the Windows `.rsrc` section
/// with RT_ICON, RT_GROUP_ICON, RT_VERSION, and RT_MANIFEST.
fn main() {
    println!("cargo:rerun-if-changed=assets/blurbar.ico");
    println!("cargo:rerun-if-changed=build.rs");

    let ico_bytes = fs::read("assets/blurbar.ico").expect("failed to read assets/blurbar.ico");
    let manifest_xml = br#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<assembly xmlns="urn:schemas-microsoft-com:asm.v1" manifestVersion="1.0">
  <assemblyIdentity version="2.0.0.0" processorArchitecture="*" name="Kartikeya.BlurBar" type="win32"/>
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
    let version_info = build_version_info();
    let obj_bytes = build_coff_rsrc(&icons, &group_icon, &version_info, manifest_xml);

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
    grp.extend_from_slice(&ico[0..6]);

    for i in 0..count {
        let entry = &ico[6 + i * 16..6 + (i + 1) * 16];
        let size = u32::from_le_bytes([entry[8], entry[9], entry[10], entry[11]]) as usize;
        let offset = u32::from_le_bytes([entry[12], entry[13], entry[14], entry[15]]) as usize;
        icons.push(ico[offset..offset + size].to_vec());
        grp.extend_from_slice(&entry[0..12]);
        grp.extend_from_slice(&((i + 1) as u16).to_le_bytes());
    }
    (icons, grp)
}

fn utf16z(s: &str) -> Vec<u8> {
    let mut out = Vec::with_capacity((s.len() + 1) * 2);
    for u in s.encode_utf16() {
        out.extend_from_slice(&u.to_le_bytes());
    }
    out.extend_from_slice(&0u16.to_le_bytes());
    out
}

fn pad4(v: &mut Vec<u8>) {
    while v.len() % 4 != 0 {
        v.push(0);
    }
}

fn ver_block(key: &str, value: Option<&[u8]>, is_text: bool, children: &[Vec<u8>]) -> Vec<u8> {
    let mut b = Vec::new();
    b.extend_from_slice(&0u16.to_le_bytes()); // wLength placeholder
    let w_val_len = match value {
        Some(val) if is_text => (val.len() / 2) as u16,
        Some(val) => val.len() as u16,
        None => 0,
    };
    b.extend_from_slice(&w_val_len.to_le_bytes());
    b.extend_from_slice(&(if is_text { 1u16 } else { 0u16 }).to_le_bytes());
    b.extend_from_slice(&utf16z(key));
    pad4(&mut b);
    if let Some(val) = value {
        b.extend_from_slice(val);
    }
    for ch in children {
        pad4(&mut b);
        b.extend_from_slice(ch);
    }
    let len = b.len() as u16;
    b[0..2].copy_from_slice(&len.to_le_bytes());
    b
}

fn build_version_info() -> Vec<u8> {
    // VS_FIXEDFILEINFO (52 bytes)
    let mut ffi = Vec::with_capacity(52);
    ffi.extend_from_slice(&0xFEEF_04BDu32.to_le_bytes()); // dwSignature
    ffi.extend_from_slice(&0x0001_0000u32.to_le_bytes()); // dwStrucVersion
    ffi.extend_from_slice(&0x0002_0000u32.to_le_bytes()); // dwFileVersionMS (2.0)
    ffi.extend_from_slice(&0x0000_0000u32.to_le_bytes()); // dwFileVersionLS (0.0)
    ffi.extend_from_slice(&0x0002_0000u32.to_le_bytes()); // dwProductVersionMS (2.0)
    ffi.extend_from_slice(&0x0000_0000u32.to_le_bytes()); // dwProductVersionLS (0.0)
    ffi.extend_from_slice(&0x0000_003Fu32.to_le_bytes()); // dwFileFlagsMask
    ffi.extend_from_slice(&0u32.to_le_bytes());           // dwFileFlags
    ffi.extend_from_slice(&0x0004_0004u32.to_le_bytes()); // VOS_NT_WINDOWS32
    ffi.extend_from_slice(&1u32.to_le_bytes());           // VFT_APP
    ffi.extend_from_slice(&0u32.to_le_bytes());           // dwFileSubtype
    ffi.extend_from_slice(&0u32.to_le_bytes());           // dwFileDateMS
    ffi.extend_from_slice(&0u32.to_le_bytes());           // dwFileDateLS

    let strings = [
        ("CompanyName", "Kartikeya"),
        ("FileDescription", "BlurBar Screen Privacy Overlay"),
        ("FileVersion", "2.0.0.0"),
        ("InternalName", "BlurBar"),
        ("OriginalFilename", "BlurBar.exe"),
        ("ProductName", "BlurBar"),
        ("ProductVersion", "2.0.0"),
    ];
    let str_blocks: Vec<Vec<u8>> = strings
        .iter()
        .map(|(k, v)| {
            let vz = utf16z(v);
            ver_block(k, Some(&vz), true, &[])
        })
        .collect();
    let str_table = ver_block("040904B0", None, true, &str_blocks);
    let sfi = ver_block("StringFileInfo", None, true, &[str_table]);

    let trans = [0x09u8, 0x04, 0xB0, 0x04];
    let var = ver_block("Translation", Some(&trans), false, &[]);
    let vfi = ver_block("VarFileInfo", None, true, &[var]);

    ver_block("VS_VERSION_INFO", Some(&ffi), false, &[sfi, vfi])
}

fn build_coff_rsrc(icons: &[Vec<u8>], group_icon: &[u8], version: &[u8], manifest: &[u8]) -> Vec<u8> {
    const RT_ICON: u32 = 3;
    const RT_GROUP_ICON: u32 = 14;
    const RT_VERSION: u32 = 16;
    const RT_MANIFEST: u32 = 24;
    const LANG_EN_US: u32 = 0x0409;

    let dir_hdr = 16usize;
    let dir_ent = 8usize;
    let data_ent = 16usize;

    let n_types = 4usize;
    let n_icons = icons.len();
    let total_leaf_items = n_icons + 3;

    let off_root = 0usize;
    let off_type_icon = off_root + dir_hdr + n_types * dir_ent;
    let off_type_group = off_type_icon + dir_hdr + n_icons * dir_ent;
    let off_type_version = off_type_group + dir_hdr + dir_ent;
    let off_type_manifest = off_type_version + dir_hdr + dir_ent;

    let off_langs_start = off_type_manifest + dir_hdr + dir_ent;
    let lang_dir_sz = dir_hdr + dir_ent;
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
    for p in [group_icon, version, manifest] {
        cursor = (cursor + 3) & !3;
        payload_offsets.push(cursor);
        payloads.push(p);
        cursor += p.len();
    }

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

    write_dir_hdr(&mut rsrc, off_root, 4);
    write_dir_ent(&mut rsrc, off_root + dir_hdr, RT_ICON, 0x8000_0000 | off_type_icon as u32);
    write_dir_ent(&mut rsrc, off_root + dir_hdr + dir_ent, RT_GROUP_ICON, 0x8000_0000 | off_type_group as u32);
    write_dir_ent(&mut rsrc, off_root + dir_hdr + 2 * dir_ent, RT_VERSION, 0x8000_0000 | off_type_version as u32);
    write_dir_ent(&mut rsrc, off_root + dir_hdr + 3 * dir_ent, RT_MANIFEST, 0x8000_0000 | off_type_manifest as u32);

    write_dir_hdr(&mut rsrc, off_type_icon, n_icons as u16);
    for i in 0..n_icons {
        let lang_off = off_langs_start + i * lang_dir_sz;
        write_dir_ent(&mut rsrc, off_type_icon + dir_hdr + i * dir_ent, (i + 1) as u32, 0x8000_0000 | lang_off as u32);
    }

    write_dir_hdr(&mut rsrc, off_type_group, 1);
    write_dir_ent(&mut rsrc, off_type_group + dir_hdr, 1, 0x8000_0000 | (off_langs_start + n_icons * lang_dir_sz) as u32);

    write_dir_hdr(&mut rsrc, off_type_version, 1);
    write_dir_ent(&mut rsrc, off_type_version + dir_hdr, 1, 0x8000_0000 | (off_langs_start + (n_icons + 1) * lang_dir_sz) as u32);

    write_dir_hdr(&mut rsrc, off_type_manifest, 1);
    write_dir_ent(&mut rsrc, off_type_manifest + dir_hdr, 1, 0x8000_0000 | (off_langs_start + (n_icons + 2) * lang_dir_sz) as u32);

    for i in 0..total_leaf_items {
        let lang_off = off_langs_start + i * lang_dir_sz;
        let de_off = off_data_entries + i * data_ent;
        write_dir_hdr(&mut rsrc, lang_off, 1);
        write_dir_ent(&mut rsrc, lang_off + dir_hdr, LANG_EN_US, de_off as u32);

        let p_off = payload_offsets[i];
        let p = payloads[i];
        rsrc[de_off..de_off + 4].copy_from_slice(&(p_off as u32).to_le_bytes());
        rsrc[de_off + 4..de_off + 8].copy_from_slice(&(p.len() as u32).to_le_bytes());
        relocs.push(de_off as u32);
        rsrc[p_off..p_off + p.len()].copy_from_slice(p);
    }

    let raw_ptr = 20u32 + 40u32;
    let reloc_ptr = raw_ptr + rsrc.len() as u32;
    let sym_ptr = reloc_ptr + (relocs.len() as u32) * 10;

    let mut obj = Vec::with_capacity(sym_ptr as usize + 18 + 4);
    obj.extend_from_slice(&0x8664u16.to_le_bytes());
    obj.extend_from_slice(&1u16.to_le_bytes());
    obj.extend_from_slice(&0u32.to_le_bytes());
    obj.extend_from_slice(&sym_ptr.to_le_bytes());
    obj.extend_from_slice(&1u32.to_le_bytes());
    obj.extend_from_slice(&0u16.to_le_bytes());
    obj.extend_from_slice(&0u16.to_le_bytes());

    obj.extend_from_slice(b".rsrc\0\0\0");
    obj.extend_from_slice(&0u32.to_le_bytes());
    obj.extend_from_slice(&0u32.to_le_bytes());
    obj.extend_from_slice(&(rsrc.len() as u32).to_le_bytes());
    obj.extend_from_slice(&raw_ptr.to_le_bytes());
    obj.extend_from_slice(&reloc_ptr.to_le_bytes());
    obj.extend_from_slice(&0u32.to_le_bytes());
    obj.extend_from_slice(&(relocs.len() as u16).to_le_bytes());
    obj.extend_from_slice(&0u16.to_le_bytes());
    obj.extend_from_slice(&0x4000_0040u32.to_le_bytes());

    obj.extend_from_slice(&rsrc);
    for r_off in relocs {
        obj.extend_from_slice(&r_off.to_le_bytes());
        obj.extend_from_slice(&0u32.to_le_bytes());
        obj.extend_from_slice(&3u16.to_le_bytes());
    }

    obj.extend_from_slice(b".rsrc\0\0\0");
    obj.extend_from_slice(&0u32.to_le_bytes());
    obj.extend_from_slice(&1i16.to_le_bytes());
    obj.extend_from_slice(&0u16.to_le_bytes());
    obj.push(3);
    obj.push(0);
    obj.extend_from_slice(&4u32.to_le_bytes());
    obj
}
