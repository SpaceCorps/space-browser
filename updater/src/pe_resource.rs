use crate::{Error, Result, SETUP_MAX};
use semver::Version;
use std::collections::BTreeMap;
fn u16_at(b: &[u8], p: usize) -> Result<u16> {
    Ok(u16::from_le_bytes(
        b.get(p..p.checked_add(2).ok_or(Error::Signature)?)
            .ok_or(Error::Signature)?
            .try_into()
            .unwrap(),
    ))
}
fn u32_at(b: &[u8], p: usize) -> Result<u32> {
    Ok(u32::from_le_bytes(
        b.get(p..p.checked_add(4).ok_or(Error::Signature)?)
            .ok_or(Error::Signature)?
            .try_into()
            .unwrap(),
    ))
}
fn aligned(n: usize) -> Result<usize> {
    Ok(n.checked_add(3).ok_or(Error::Signature)? & !3)
}
fn slice(b: &[u8], p: usize, n: usize) -> Result<&[u8]> {
    b.get(p..p.checked_add(n).ok_or(Error::Signature)?)
        .ok_or(Error::Signature)
}
fn version_resource(data: &[u8]) -> Result<&[u8]> {
    if data.len() < 256 || data.len() > SETUP_MAX || &data[..2] != b"MZ" {
        return Err(Error::Signature);
    }
    let pe = u32_at(data, 60)? as usize;
    if pe < 64 || slice(data, pe, 4)? != b"PE\0\0" || u16_at(data, pe + 4)? != 0x14c {
        return Err(Error::Signature);
    }
    let sections = u16_at(data, pe + 6)? as usize;
    let opt_len = u16_at(data, pe + 20)? as usize;
    let opt = pe + 24;
    if sections == 0
        || sections > 96
        || opt_len < 120
        || u16_at(data, opt)? != 0x10b
        || u32_at(data, opt + 92)? < 3
    {
        return Err(Error::Signature);
    }
    let resource_rva = u32_at(data, opt + 96 + 16)?;
    let resource_len = u32_at(data, opt + 96 + 20)? as usize;
    if resource_rva == 0 || resource_len == 0 || resource_len > 4 * 1024 * 1024 {
        return Err(Error::Signature);
    }
    let sec = opt + opt_len;
    slice(data, sec, sections * 40)?;
    let map = |rva: u32, len: usize| -> Result<&[u8]> {
        let mut found = None;
        for i in 0..sections {
            let s = sec + 40 * i;
            let va = u32_at(data, s + 12)?;
            let raw = u32_at(data, s + 16)? as usize;
            let off = u32_at(data, s + 20)? as usize;
            let Some(delta) = rva.checked_sub(va).map(|d| d as usize) else {
                continue;
            };
            if delta.checked_add(len).is_some_and(|x| x <= raw) {
                let bytes = slice(data, off.checked_add(delta).ok_or(Error::Signature)?, len)?;
                if found.replace(bytes).is_some() {
                    return Err(Error::Signature);
                }
            }
        }
        found.ok_or(Error::Signature)
    };
    let resource = map(resource_rva, resource_len)?;
    // Exact RT_VERSION (16), resource ID 1, US English LANGID 1033. No external MUI.
    let entry = |dir: usize, id: u32, is_dir: bool| -> Result<usize> {
        let named = u16_at(resource, dir + 12)? as usize;
        let ids = u16_at(resource, dir + 14)? as usize;
        let count = named.checked_add(ids).ok_or(Error::Signature)?;
        if count > 256 {
            return Err(Error::Signature);
        }
        slice(resource, dir + 16, count * 8)?;
        let mut found = None;
        for i in 0..count {
            let off = dir + 16 + i * 8;
            let key = u32_at(resource, off)?;
            let value = u32_at(resource, off + 4)?;
            if key == id {
                if (value & 0x80000000 != 0) != is_dir
                    || found.replace((value & 0x7fffffffu32) as usize).is_some()
                {
                    return Err(Error::Signature);
                }
            }
        }
        found.ok_or(Error::Signature)
    };
    let type_dir = entry(0, 16, true)?;
    let name_dir = entry(type_dir, 1, true)?;
    let leaf = entry(name_dir, 1033, false)?;
    let rva = u32_at(resource, leaf)?;
    let len = u32_at(resource, leaf + 4)? as usize;
    if len == 0 || len > 65536 {
        return Err(Error::Signature);
    }
    map(rva, len)
}
struct Node<'a> {
    key: String,
    value: &'a [u8],
    children: &'a [u8],
    len: usize,
    kind: u16,
}
fn parse_node(b: &[u8]) -> Result<Node<'_>> {
    let len = u16_at(b, 0)? as usize;
    let count = u16_at(b, 2)? as usize;
    let kind = u16_at(b, 4)?;
    if len < 8 || len > b.len() || kind > 1 {
        return Err(Error::Signature);
    }
    let b = &b[..len];
    let mut key = Vec::new();
    let mut pos = 6;
    loop {
        let c = u16_at(b, pos)?;
        pos += 2;
        if c == 0 {
            break;
        }
        if key.len() >= 128 {
            return Err(Error::Signature);
        }
        key.push(c);
    }
    let key = String::from_utf16(&key).map_err(|_| Error::Signature)?;
    let value_at = aligned(pos)?;
    let size = count
        .checked_mul(if kind == 1 { 2 } else { 1 })
        .ok_or(Error::Signature)?;
    let value = slice(b, value_at, size)?;
    let child_at = aligned(value_at.checked_add(size).ok_or(Error::Signature)?)?.min(len);
    Ok(Node {
        key,
        value,
        children: &b[child_at..],
        len,
        kind,
    })
}
fn children(mut b: &[u8]) -> Result<Vec<Node<'_>>> {
    let mut out = Vec::new();
    while !b.is_empty() {
        if b.iter().all(|x| *x == 0) {
            break;
        }
        if out.len() >= 64 {
            return Err(Error::Signature);
        }
        let node = parse_node(b)?;
        let next = aligned(node.len)?;
        if next > b.len() && node.len != b.len() {
            return Err(Error::Signature);
        }
        b = &b[next.min(b.len())..];
        out.push(node);
    }
    Ok(out)
}
pub fn validate_setup_metadata(data: &[u8], version: &Version) -> Result<()> {
    let r = version_resource(data)?;
    let root = parse_node(r)?;
    if root.key != "VS_VERSION_INFO" || root.kind != 0 || root.value.len() != 52 {
        return Err(Error::Signature);
    }
    let v = root.value;
    let ms = u32_at(v, 8)?;
    let ls = u32_at(v, 12)?;
    if u32_at(v, 0)? != 0xfeef04bd
        || [
            u64::from(ms >> 16),
            u64::from(ms & 65535),
            u64::from(ls >> 16),
            u64::from(ls & 65535),
        ] != [version.major, version.minor, version.patch, 0]
        || u32_at(v, 16)? != ms
        || u32_at(v, 20)? != ls
    {
        return Err(Error::Signature);
    }
    let mut tables = 0;
    let mut strings = BTreeMap::new();
    for n in children(root.children)? {
        if n.key != "StringFileInfo" {
            continue;
        }
        for table in children(n.children)? {
            if !table.key.eq_ignore_ascii_case("040904B0")
                && !table.key.eq_ignore_ascii_case("040904E4")
            {
                return Err(Error::Signature);
            }
            tables += 1;
            if tables != 1 {
                return Err(Error::Signature);
            }
            for s in children(table.children)? {
                if s.kind != 1 || s.value.len() % 2 != 0 || s.value.len() > 512 {
                    return Err(Error::Signature);
                }
                let mut val = s
                    .value
                    .chunks_exact(2)
                    .map(|p| u16::from_le_bytes([p[0], p[1]]))
                    .collect::<Vec<_>>();
                if val.pop() != Some(0) || val.contains(&0) {
                    return Err(Error::Signature);
                }
                let value = String::from_utf16(&val).map_err(|_| Error::Signature)?;
                if strings.insert(s.key, value).is_some() {
                    return Err(Error::Signature);
                }
            }
        }
    }
    if tables != 1 {
        return Err(Error::Signature);
    }
    for (key, expected) in [
        ("ProductName", "Space Browser"),
        ("FileDescription", "Space Browser Developer Preview Setup"),
        ("CompanyName", "SpaceCorps"),
        ("ProductVersion", &version.to_string()),
    ] {
        if strings.get(key).map(String::as_str) != Some(expected) {
            return Err(Error::Signature);
        }
    }
    Ok(())
}
