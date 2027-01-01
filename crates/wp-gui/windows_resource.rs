//! The resources of `wp-gui.exe`: icon, version and manifest, written as a `.res` file that the
//! linker takes as it is. Part of the build script; no resource compiler is needed.

const RT_ICON: u16 = 3;
const RT_GROUP_ICON: u16 = 14;
const RT_VERSION: u16 = 16;
const RT_MANIFEST: u16 = 24;
const US_ENGLISH: u16 = 0x0409;

/// Started as the person who starts it, never through an elevation prompt or the redirection of
/// old programs, and allowed to use long paths.
const MANIFEST: &str = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<assembly xmlns="urn:schemas-microsoft-com:asm.v1" manifestVersion="1.0">
  <trustInfo xmlns="urn:schemas-microsoft-com:asm.v3"><security><requestedPrivileges>
    <requestedExecutionLevel level="asInvoker" uiAccess="false"/>
  </requestedPrivileges></security></trustInfo>
  <compatibility xmlns="urn:schemas-microsoft-com:compatibility.v1"><application>
    <supportedOS Id="{8e0f7a12-bfb3-4fe8-b9a5-48fd50a15a9a}"/>
  </application></compatibility>
  <application xmlns="urn:schemas-microsoft-com:asm.v3"><windowsSettings>
    <longPathAware xmlns="http://schemas.microsoft.com/SMI/2016/WindowsSettings">true</longPathAware>
  </windowsSettings></application>
</assembly>
"#;

fn pad4(out: &mut Vec<u8>) {
    out.resize(out.len().next_multiple_of(4), 0);
}

fn words(out: &mut Vec<u8>, values: &[u16]) {
    values.iter().for_each(|v| out.extend(v.to_le_bytes()));
}

fn resource(out: &mut Vec<u8>, kind: u16, id: u16, data: &[u8]) {
    out.extend((data.len() as u32).to_le_bytes());
    out.extend(32u32.to_le_bytes());
    // Type and name as numbers, data version, flags (movable, pure), language, version, notes.
    words(out, &[0xFFFF, kind, 0xFFFF, id, 0, 0, 0x30, US_ENGLISH, 0, 0, 0, 0]);
    out.extend(data);
    pad4(out);
}

/// One block of the version resource: length, value length, type, name, value, children.
fn block(name: &str, value: &[u8], value_len: u16, text: bool, children: &[Vec<u8>]) -> Vec<u8> {
    let mut b = vec![0u8; 2];
    words(&mut b, &[value_len, u16::from(text)]);
    words(&mut b, &name.encode_utf16().chain(Some(0)).collect::<Vec<_>>());
    pad4(&mut b);
    b.extend(value);
    for c in children {
        pad4(&mut b);
        b.extend(c);
    }
    let len = b.len() as u16;
    b[..2].copy_from_slice(&len.to_le_bytes());
    b
}

fn version_info(version: &str, strings: &[(&str, &str)]) -> Vec<u8> {
    let mut n = version.split(['.', '-']).map(|p| p.parse::<u32>().unwrap_or(0));
    let mut next = || n.next().unwrap_or(0);
    let (high, low) = ((next() << 16) | next(), next() << 16);
    let fixed: Vec<u8> = [
        0xFEEF_04BD, 0x0001_0000, high, low, high, low,
        0x3F, 0, 0x0004_0004, // no flags; for 32-bit Windows
        1, 0, 0, 0, // a program
    ]
    .iter()
    .flat_map(|v: &u32| v.to_le_bytes())
    .collect();
    let texts: Vec<Vec<u8>> = strings
        .iter()
        .map(|(k, v)| {
            let mut value = Vec::new();
            words(&mut value, &v.encode_utf16().chain(Some(0)).collect::<Vec<_>>());
            block(k, &value, (value.len() / 2) as u16, true, &[])
        })
        .collect();
    let table = block("040904b0", &[], 0, true, &texts);
    let string_info = block("StringFileInfo", &[], 0, true, &[table]);
    let translation = block("Translation", &[0x09, 0x04, 0xB0, 0x04], 4, false, &[]);
    let var_info = block("VarFileInfo", &[], 0, true, &[translation]);
    block("VS_VERSION_INFO", &fixed, fixed.len() as u16, false, &[string_info, var_info])
}

/// The whole `.res` file. `ico` is an icon file; its first picture gets number 1.
pub fn build(ico: &[u8], version: &str, strings: &[(&str, &str)]) -> Vec<u8> {
    let mut out = Vec::new();
    // An empty entry marks the 32-bit format.
    out.extend([0, 0, 0, 0, 0x20, 0, 0, 0, 0xFF, 0xFF, 0, 0, 0xFF, 0xFF, 0, 0]);
    out.resize(32, 0);
    let u16_at = |i: usize| u16::from_le_bytes([ico[i], ico[i + 1]]);
    let u32_at = |i: usize| u32::from_le_bytes(ico[i..i + 4].try_into().unwrap()) as usize;
    let count = u16_at(4);
    // The group lists the pictures as the icon file does, with a number in place of the offset.
    let mut group = ico[..6].to_vec();
    for n in 0..count {
        let entry = 6 + usize::from(n) * 16;
        group.extend(&ico[entry..entry + 12]);
        words(&mut group, &[n + 1]);
        let (len, at) = (u32_at(entry + 8), u32_at(entry + 12));
        resource(&mut out, RT_ICON, n + 1, &ico[at..at + len]);
    }
    resource(&mut out, RT_GROUP_ICON, 1, &group);
    resource(&mut out, RT_VERSION, 1, &version_info(version, strings));
    resource(&mut out, RT_MANIFEST, 1, MANIFEST.as_bytes());
    out
}
