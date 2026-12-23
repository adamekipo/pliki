use std::{env, fs, path::PathBuf};

// Builds a .res file directly, so embedding the icon needs neither rc.exe nor
// a build dependency. Layout: RESOURCEHEADER entries aligned to four bytes.
fn resource(out: &mut Vec<u8>, kind: u16, id: u16, data: &[u8]) {
    out.extend((data.len() as u32).to_le_bytes());
    out.extend(32u32.to_le_bytes());
    for value in [0xffff, kind, 0xffff, id, 0, 0, 0x1010, 0, 0, 0, 0, 0] {
        out.extend(u16::to_le_bytes(value));
    }
    out.extend(data);
    out.resize(out.len().next_multiple_of(4), 0);
}

// One block of VERSIONINFO: sizes, name, value and inner blocks.
fn block(name: &str, text: bool, value: &[u8], inner: &[Vec<u8>]) -> Vec<u8> {
    let count = if text { value.len() / 2 } else { value.len() };
    let mut out = vec![0, 0];
    out.extend((count as u16).to_le_bytes());
    out.extend((text as u16).to_le_bytes());
    out.extend(wide(name));
    out.resize(out.len().next_multiple_of(4), 0);
    out.extend(value);
    for part in inner {
        out.resize(out.len().next_multiple_of(4), 0);
        out.extend(part);
    }
    let size = (out.len() as u16).to_le_bytes();
    out[..2].copy_from_slice(&size);
    out
}
fn wide(text: &str) -> Vec<u8> {
    let units = text.encode_utf16().chain([0]);
    units.flat_map(u16::to_le_bytes).collect()
}
// Tells Windows and people what this file is.
fn version() -> Vec<u8> {
    let version = env::var("CARGO_PKG_VERSION").unwrap();
    let n: Vec<u32> = version.split('.').map(|n| n.parse().unwrap()).collect();
    let (high, low) = (n[0] << 16 | n[1], n[2] << 16);
    let mut fixed = Vec::new();
    for value in [
        0xfeef04bd, 0x10000, high, low, high, low, 0x3f, 0, 0x40004, 1, 0, 0, 0,
    ] {
        fixed.extend(u32::to_le_bytes(value));
    }
    let strings = [
        ("CompanyName", "Projekt własny"),
        ("FileDescription", "Pliki"),
        ("FileVersion", &version),
        ("InternalName", "Pliki"),
        ("OriginalFilename", "Pliki.exe"),
        ("ProductName", "Pliki"),
        ("ProductVersion", &version),
    ]
    .map(|(name, value)| block(name, true, &wide(value), &[]));
    let table = block("041504b0", true, &[], &strings);
    let language = block("Translation", false, &[0x15, 0x04, 0xb0, 0x04], &[]);
    let inner = [
        block("StringFileInfo", true, &[], &[table]),
        block("VarFileInfo", true, &[], &[language]),
    ];
    block("VS_VERSION_INFO", false, &fixed, &inner)
}

fn main() {
    println!("cargo:rerun-if-changed=app.manifest");
    println!("cargo:rerun-if-changed=assets/pliki.ico");
    println!("cargo:rustc-link-arg=/MANIFEST:EMBED");
    println!("cargo:rustc-link-arg=/MANIFESTINPUT:app.manifest");

    let ico = fs::read("assets/pliki.ico").expect("assets/pliki.ico");
    let number = |at: usize| u32::from_le_bytes(ico[at..at + 4].try_into().unwrap()) as usize;
    let mut res = Vec::new();
    resource(&mut res, 0, 0, &[]);
    let mut group = ico[..6].to_vec();
    for i in 0..u16::from_le_bytes([ico[4], ico[5]]) {
        let entry = 6 + 16 * i as usize;
        let (size, offset) = (number(entry + 8), number(entry + 12));
        resource(&mut res, 3, i + 1, &ico[offset..offset + size]);
        group.extend(&ico[entry..entry + 12]);
        group.extend((i + 1).to_le_bytes());
    }
    resource(&mut res, 14, 1, &group);
    resource(&mut res, 16, 1, &version());
    let path = PathBuf::from(env::var_os("OUT_DIR").unwrap()).join("pliki.res");
    fs::write(&path, res).unwrap();
    println!("cargo:rustc-link-arg={}", path.display());
}
