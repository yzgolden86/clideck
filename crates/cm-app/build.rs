//! Pure-Rust zero-dependency Windows .res icon embedder for CliDeck.
//! Embeds assets/clideck.ico as RT_GROUP_ICON ID 1 so Explorer, Taskbar,
//! Alt+Tab, and GPUI's `LoadImageW(..., MAKEINTRESOURCEW(1), IMAGE_ICON, ...)`
//! all display the native multi-resolution CliDeck icon automatically.

use std::{env, fs, path::PathBuf};

fn main() {
    println!("cargo:rerun-if-changed=../../assets/clideck.ico");
    println!("cargo:rerun-if-env-changed=CARGO_PKG_VERSION");
    if env::var("CARGO_CFG_WINDOWS").is_err()
        || env::var("CARGO_CFG_TARGET_ENV").as_deref() != Ok("msvc")
    {
        return;
    }

    let manifest_dir = PathBuf::from(env::var("CARGO_MANIFEST_DIR").expect("CARGO_MANIFEST_DIR"));
    let ico_path = manifest_dir.join("..").join("..").join("assets").join("clideck.ico");
    let ico = fs::read(&ico_path)
        .unwrap_or_else(|e| panic!("failed to read {}: {e}", ico_path.display()));
    let version = env::var("CARGO_PKG_VERSION").expect("CARGO_PKG_VERSION");
    let mut res = build_icon_res(&ico);
    append_version_resource(&mut res, &version);

    let out_dir = PathBuf::from(env::var("OUT_DIR").expect("OUT_DIR"));
    let res_path = out_dir.join("clideck.res");
    fs::write(&res_path, res)
        .unwrap_or_else(|e| panic!("failed to write {}: {e}", res_path.display()));

    println!("cargo:rustc-link-arg-bin=clideck={}", res_path.display());
}

fn build_icon_res(ico: &[u8]) -> Vec<u8> {
    assert!(ico.len() >= 6, "invalid ICO header");
    let reserved = u16::from_le_bytes([ico[0], ico[1]]);
    let icon_type = u16::from_le_bytes([ico[2], ico[3]]);
    let count = u16::from_le_bytes([ico[4], ico[5]]) as usize;
    assert_eq!(reserved, 0, "ICO reserved must be 0");
    assert_eq!(icon_type, 1, "ICO type must be 1");
    assert!(count > 0 && ico.len() >= 6 + count * 16, "truncated ICO directory");

    let mut out = Vec::with_capacity(ico.len() + 512);
    // 32-byte empty resource header required at start of 32-bit .res files
    out.extend_from_slice(&0u32.to_le_bytes()); // DataSize = 0
    out.extend_from_slice(&32u32.to_le_bytes()); // HeaderSize = 32
    out.extend_from_slice(&[0xFF, 0xFF, 0x00, 0x00]); // Type = 0
    out.extend_from_slice(&[0xFF, 0xFF, 0x00, 0x00]); // Name = 0
    out.extend_from_slice(&[0u8; 16]);

    let mut group_data = Vec::with_capacity(6 + count * 14);
    group_data.extend_from_slice(&ico[0..6]);

    for i in 0..count {
        let entry = &ico[6 + i * 16..6 + (i + 1) * 16];
        let bytes_in_res = u32::from_le_bytes([entry[8], entry[9], entry[10], entry[11]]) as usize;
        let image_offset =
            u32::from_le_bytes([entry[12], entry[13], entry[14], entry[15]]) as usize;
        let image_end = checked_icon_image_end(image_offset, bytes_in_res, ico.len())
            .unwrap_or_else(|| panic!("ICO image {i} out of bounds"));
        let id = (i + 1) as u16;
        // RT_ICON = 3
        push_resource(&mut out, 3, id, &ico[image_offset..image_end]);
        // GRPICONDIRENTRY: first 12 bytes of ICONDIRENTRY + 2-byte resource ID
        group_data.extend_from_slice(&entry[0..12]);
        group_data.extend_from_slice(&id.to_le_bytes());
    }

    // RT_GROUP_ICON = 14, Resource ID = 1 (matches GPUI Windows load_icon())
    push_resource(&mut out, 14, 1, &group_data);
    out
}

fn checked_icon_image_end(image_offset: usize, bytes_in_res: usize, ico_len: usize) -> Option<usize> {
    image_offset
        .checked_add(bytes_in_res)
        .filter(|end| *end <= ico_len)
}

fn append_version_resource(out: &mut Vec<u8>, version: &str) {
    let parts = version
        .split(['.', '-', '+'])
        .take(3)
        .map(|part| part.parse::<u16>().expect("numeric package version component"))
        .collect::<Vec<_>>();
    assert!(parts.len() >= 3, "package version must have three components");
    let file_version = [parts[0], parts[1], parts[2], 0];
    let file_ms = u32::from(file_version[0]) << 16 | u32::from(file_version[1]);
    let file_ls = u32::from(file_version[2]) << 16 | u32::from(file_version[3]);

    let mut fixed = Vec::with_capacity(52);
    for value in [
        0xFEEF04BD,
        0x00010000,
        file_ms,
        file_ls,
        file_ms,
        file_ls,
        0x3F,
        0,
        0x00040004,
        1,
        0,
        0,
        0,
    ] {
        fixed.extend_from_slice(&value.to_le_bytes());
    }

    let strings = [
        ("CompanyName", "yzgolden86"),
        ("FileDescription", "CliDeck — Native Multi-Project AI CLI Workspace"),
        ("FileVersion", version),
        ("OriginalFilename", "clideck.exe"),
        ("ProductName", "CliDeck"),
        ("ProductVersion", version),
    ]
    .into_iter()
    .map(|(key, value)| version_string(key, value))
    .collect::<Vec<_>>();
    let table = version_container("040904B0", strings);
    let string_info = version_container("StringFileInfo", vec![table]);
    let translation = version_variable("Translation", &[0x0409u16, 1200u16]);
    let var_info = version_container("VarFileInfo", vec![translation]);
    let mut children = string_info;
    children.extend_from_slice(&var_info);
    let root = version_root("VS_VERSION_INFO", &fixed, &children);
    push_resource(out, 16, 1, &root);
}

fn version_string(key: &str, value: &str) -> Vec<u8> {
    let value = value.encode_utf16().chain([0]).collect::<Vec<_>>();
    let mut block = version_header(key, value.len() as u16, 1);
    align_version_block(&mut block);
    for unit in value {
        block.extend_from_slice(&unit.to_le_bytes());
    }
    align_version_block(&mut block);
    set_block_length(&mut block);
    block
}

fn version_variable(key: &str, value: &[u16]) -> Vec<u8> {
    let mut block = version_header(key, (value.len() * 2) as u16, 0);
    align_version_block(&mut block);
    for unit in value {
        block.extend_from_slice(&unit.to_le_bytes());
    }
    align_version_block(&mut block);
    set_block_length(&mut block);
    block
}

fn version_container(key: &str, children: Vec<Vec<u8>>) -> Vec<u8> {
    let mut block = version_header(key, 0, 1);
    align_version_block(&mut block);
    for child in children {
        block.extend_from_slice(&child);
        align_version_block(&mut block);
    }
    set_block_length(&mut block);
    block
}

fn version_root(key: &str, fixed: &[u8], children: &[u8]) -> Vec<u8> {
    let mut block = version_header(key, fixed.len() as u16, 0);
    align_version_block(&mut block);
    block.extend_from_slice(fixed);
    align_version_block(&mut block);
    block.extend_from_slice(children);
    set_block_length(&mut block);
    block
}

fn version_header(key: &str, value_length: u16, value_type: u16) -> Vec<u8> {
    let mut block = vec![0; 6];
    block[2..4].copy_from_slice(&value_length.to_le_bytes());
    block[4..6].copy_from_slice(&value_type.to_le_bytes());
    block.extend(key.encode_utf16().chain([0]).flat_map(u16::to_le_bytes));
    block
}

fn align_version_block(block: &mut Vec<u8>) {
    while block.len() % 4 != 0 {
        block.push(0);
    }
}

fn set_block_length(block: &mut [u8]) {
    let length = u16::try_from(block.len()).expect("version resource block too large");
    block[..2].copy_from_slice(&length.to_le_bytes());
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn icon_bounds_reject_overflow_and_out_of_range_images() {
        assert_eq!(checked_icon_image_end(12, 4, 16), Some(16));
        assert_eq!(checked_icon_image_end(usize::MAX - 1, 4, usize::MAX), None);
        assert_eq!(checked_icon_image_end(12, 5, 16), None);
    }

    #[test]
    fn version_resource_embeds_version_and_product_metadata() {
        let mut resource = Vec::new();
        append_version_resource(&mut resource, "0.4.0");
        assert!(resource
            .windows(8)
            .any(|bytes| bytes == [0xff, 0xff, 16, 0, 0xff, 0xff, 1, 0]));
        for value in [
            "VS_VERSION_INFO",
            "FileVersion",
            "ProductVersion",
            "0.4.0",
            "ProductName",
            "CliDeck",
            "FileDescription",
            "CliDeck — Native Multi-Project AI CLI Workspace",
            "CompanyName",
            "yzgolden86",
            "OriginalFilename",
            "clideck.exe",
        ] {
            let encoded = value.encode_utf16().flat_map(u16::to_le_bytes).collect::<Vec<_>>();
            assert!(resource.windows(encoded.len()).any(|bytes| bytes == encoded), "missing {value}");
        }
    }
}

fn push_resource(out: &mut Vec<u8>, res_type: u16, res_id: u16, data: &[u8]) {
    out.extend_from_slice(&(data.len() as u32).to_le_bytes()); // DataSize
    out.extend_from_slice(&32u32.to_le_bytes()); // HeaderSize
    out.extend_from_slice(&0xFFFFu16.to_le_bytes());
    out.extend_from_slice(&res_type.to_le_bytes());
    out.extend_from_slice(&0xFFFFu16.to_le_bytes());
    out.extend_from_slice(&res_id.to_le_bytes());
    out.extend_from_slice(&0u32.to_le_bytes()); // DataVersion
    out.extend_from_slice(&0x1030u16.to_le_bytes()); // MemoryFlags (MOVEABLE | PURE | DISCARDABLE)
    out.extend_from_slice(&0x0409u16.to_le_bytes()); // LanguageId (en-US)
    out.extend_from_slice(&0u32.to_le_bytes()); // Version
    out.extend_from_slice(&0u32.to_le_bytes()); // Characteristics
    out.extend_from_slice(data);
    while out.len() % 4 != 0 {
        out.push(0);
    }
}
