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
    let path = PathBuf::from(env::var_os("OUT_DIR").unwrap()).join("pliki.res");
    fs::write(&path, res).unwrap();
    println!("cargo:rustc-link-arg={}", path.display());
}
