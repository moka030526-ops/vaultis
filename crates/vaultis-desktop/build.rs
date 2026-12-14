//! Windows (MSVC) only: builds packaging/icons/vaultis-locked.ico into vaultis-gui.exe as
//! its icon resource, the icon Explorer shows for the file. Microsoft's linker takes a
//! compiled resource file (.res) as input, and an icon's .res is a plain re-packing of the
//! .ico, so it is written here: no resource compiler and no extra crate. Other targets get
//! nothing. scripts/check-windows-exe.ps1 fails CI and the release without the icon.

use std::{env, fs, path::PathBuf};

const ICON: &str = "../../packaging/icons/vaultis-locked.ico";

fn main() {
    println!("cargo:rerun-if-changed={ICON}");
    if env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows")
        || env::var("CARGO_CFG_TARGET_ENV").as_deref() != Ok("msvc")
    {
        return;
    }
    let manifest = PathBuf::from(env::var_os("CARGO_MANIFEST_DIR").expect("cargo sets CARGO_MANIFEST_DIR"));
    let ico = fs::read(manifest.join(ICON)).expect("read the icon");
    let res = PathBuf::from(env::var_os("OUT_DIR").expect("cargo sets OUT_DIR")).join("vaultis-gui.res");
    fs::write(&res, icon_res(&ico)).expect("write the icon resource");
    println!("cargo:rustc-link-arg-bin=vaultis-gui={}", res.display());
}

/// The .ico's images as icon resources 1..=n (RT_ICON) and its directory as icon group 1
/// (RT_GROUP_ICON), in the layout of Microsoft's "Resource File Formats".
fn icon_res(ico: &[u8]) -> Vec<u8> {
    let u16_at = |i: usize| u16::from_le_bytes([ico[i], ico[i + 1]]);
    let u32_at = |i: usize| u32::from_le_bytes([ico[i], ico[i + 1], ico[i + 2], ico[i + 3]]);
    assert!(ico.len() >= 6 && u16_at(0) == 0 && u16_at(2) == 1, "{ICON} is not an .ico file");
    let count = u16_at(4);
    let mut res = Vec::new();
    // An empty first entry marks the file as a 32-bit .res.
    entry(&mut res, 0, 0, 0, &[]);
    let mut group = vec![0, 0, 1, 0];
    group.extend_from_slice(&count.to_le_bytes());
    for id in 1..=count {
        let e = 6 + 16 * usize::from(id - 1);
        let (size, offset) = (u32_at(e + 8) as usize, u32_at(e + 12) as usize);
        entry(&mut res, 3, id, 0x1010, &ico[offset..offset + size]);
        // Width, height, colours, reserved, planes, bits per pixel and size, as in the
        // .ico; then the image's resource id where the .ico has its file offset.
        group.extend_from_slice(&ico[e..e + 12]);
        group.extend_from_slice(&id.to_le_bytes());
    }
    entry(&mut res, 14, 1, 0x1030, &group);
    res
}

/// One resource: a 32-byte header naming its type and id by number, language neutral,
/// then the data, padded to four bytes.
fn entry(res: &mut Vec<u8>, kind: u16, id: u16, flags: u16, data: &[u8]) {
    let len = u32::try_from(data.len()).expect("a resource fits in 4 GiB");
    res.extend_from_slice(&len.to_le_bytes());
    res.extend_from_slice(&32u32.to_le_bytes());
    for number in [kind, id] {
        res.extend_from_slice(&[0xFF, 0xFF]);
        res.extend_from_slice(&number.to_le_bytes());
    }
    res.extend_from_slice(&0u32.to_le_bytes()); // data version
    res.extend_from_slice(&flags.to_le_bytes()); // memory flags
    res.extend_from_slice(&0u16.to_le_bytes()); // language
    res.extend_from_slice(&0u32.to_le_bytes()); // version
    res.extend_from_slice(&0u32.to_le_bytes()); // characteristics
    res.extend_from_slice(data);
    res.resize(res.len().next_multiple_of(4), 0);
}
