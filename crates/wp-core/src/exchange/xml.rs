//! A small XML reader for office files: a tree of elements with their local names.
//!
//! Prefixes are cut off (`w:p` is `p`); the few names that are then the same in two vocabularies
//! are told apart by where they stand. No entities but the five of XML and character numbers, so
//! there is nothing to expand without end. Depth and size are bounded.

use std::rc::Rc;

const MAX_DEPTH: usize = 200;
/// Elements, attributes and texts of one file. A longer one is refused: half a document would look
/// like a whole one. Some 150 bytes each; a thousand pages have about a million.
const MAX_NODES: usize = 5_000_000;

#[derive(Debug, Clone, Default)]
pub struct Element {
    pub name: Rc<str>,
    pub attributes: Vec<(Rc<str>, String)>,
    pub children: Vec<Node>,
}

#[derive(Debug, Clone)]
pub enum Node {
    Element(Element),
    Text(String),
}

impl Element {
    pub fn attribute(&self, name: &str) -> Option<&str> {
        self.attributes.iter().find(|(n, _)| &**n == name).map(|(_, v)| v.as_str())
    }

    /// The attribute `val`, which most elements of Word have.
    pub fn val(&self) -> Option<&str> {
        self.attribute("val")
    }

    pub fn elements(&self) -> impl Iterator<Item = &Element> {
        self.children.iter().filter_map(|n| match n {
            Node::Element(e) => Some(e),
            Node::Text(_) => None,
        })
    }

    pub fn child(&self, name: &str) -> Option<&Element> {
        self.elements().find(|e| &*e.name == name)
    }

    /// The first element of this name at any depth.
    pub fn find(&self, name: &str) -> Option<&Element> {
        self.elements().find_map(|e| if &*e.name == name { Some(e) } else { e.find(name) })
    }

    pub fn text(&self) -> String {
        let mut out = String::new();
        self.add_text(&mut out);
        out
    }

    fn add_text(&self, out: &mut String) {
        for n in &self.children {
            match n {
                Node::Text(t) => out.push_str(t),
                Node::Element(e) => e.add_text(out),
            }
        }
    }
}

/// UTF-8 or UTF-16 with a byte order mark.
pub fn decode(bytes: &[u8]) -> String {
    let wide = |from: fn([u8; 2]) -> u16| {
        String::from_utf16_lossy(&bytes[2..].chunks_exact(2).map(|c| from([c[0], c[1]])).collect::<Vec<_>>())
    };
    match bytes {
        [0xFF, 0xFE, ..] => wide(u16::from_le_bytes),
        [0xFE, 0xFF, ..] => wide(u16::from_be_bytes),
        [0xEF, 0xBB, 0xBF, rest @ ..] => String::from_utf8_lossy(rest).into_owned(),
        _ => String::from_utf8_lossy(bytes).into_owned(),
    }
}

/// The root element. A file that is cut off or badly nested gives the tree as far as it goes, and
/// one that is too large nothing.
pub fn parse(bytes: &[u8]) -> Option<Element> {
    let text = decode(bytes);
    let src = text.as_str();
    let mut names: std::collections::BTreeMap<String, Rc<str>> = Default::default();
    let mut intern = |raw: &str| -> Rc<str> {
        let local = raw.rsplit(':').next().unwrap_or(raw);
        match names.get(local) {
            Some(n) => n.clone(),
            None => {
                let n: Rc<str> = local.into();
                names.insert(local.to_string(), n.clone());
                n
            }
        }
    };
    let mut open: Vec<Element> = Vec::new();
    let mut root: Option<Element> = None;
    let mut nodes = 0usize;
    let mut at = 0usize;
    // Elements below the deepest level are read past.
    let mut skipped = 0usize;
    let close = |open: &mut Vec<Element>, root: &mut Option<Element>| {
        if let Some(mut e) = open.pop() {
            // Most elements have one child, and a list grows by four.
            e.children.shrink_to_fit();
            e.attributes.shrink_to_fit();
            match open.last_mut() {
                Some(parent) => parent.children.push(Node::Element(e)),
                None if root.is_none() => *root = Some(e),
                None => {}
            }
        }
    };
    while at < src.len() {
        if nodes > MAX_NODES {
            return None;
        }
        let rest = &src[at..];
        if !rest.starts_with('<') {
            let end = rest.find('<').unwrap_or(rest.len());
            if skipped == 0 {
                if let Some(e) = open.last_mut() {
                    e.children.push(Node::Text(unescape(&rest[..end])));
                    nodes += 1;
                }
            }
            at += end;
            continue;
        }
        if let Some(r) = rest.strip_prefix("<!--") {
            at += 4 + r.find("-->").map_or(r.len(), |i| i + 3);
            continue;
        }
        if let Some(r) = rest.strip_prefix("<![CDATA[") {
            let end = r.find("]]>").unwrap_or(r.len());
            if let Some(e) = open.last_mut() {
                e.children.push(Node::Text(r[..end].to_string()));
                nodes += 1;
            }
            at += 9 + (end + 3).min(r.len());
            continue;
        }
        if rest.starts_with("<?") || rest.starts_with("<!") {
            at += rest.find('>').map_or(rest.len(), |i| i + 1);
            continue;
        }
        if let Some(r) = rest.strip_prefix("</") {
            if skipped > 0 {
                skipped -= 1;
            } else {
                close(&mut open, &mut root);
                if open.is_empty() && root.is_some() {
                    break;
                }
            }
            at += 2 + r.find('>').map_or(r.len(), |i| i + 1);
            continue;
        }
        let (e, used, empty) = start_tag(rest, &mut intern);
        at += used;
        nodes += 1 + e.attributes.len();
        if skipped > 0 || open.len() >= MAX_DEPTH {
            skipped += usize::from(!empty);
            continue;
        }
        open.push(e);
        if empty {
            close(&mut open, &mut root);
            if open.is_empty() {
                break;
            }
        }
    }
    while !open.is_empty() {
        close(&mut open, &mut root);
    }
    root
}

/// Reads `<name a="b" ...>`: the element, the length of the tag and whether it ends in `/>`.
fn start_tag(src: &str, intern: &mut impl FnMut(&str) -> Rc<str>) -> (Element, usize, bool) {
    let b = src.as_bytes();
    let stop = |i: usize| i >= b.len() || matches!(b[i], b' ' | b'\t' | b'\r' | b'\n' | b'/' | b'>' | b'=');
    let mut i = 1;
    while !stop(i) {
        i += 1;
    }
    let mut e = Element { name: intern(&src[1..i]), ..Element::default() };
    let mut empty = false;
    while i < b.len() {
        match b[i] {
            b'>' => return (e, i + 1, empty),
            b'/' => {
                empty = true;
                i += 1;
            }
            b' ' | b'\t' | b'\r' | b'\n' | b'=' => i += 1,
            _ => {
                let start = i;
                while !stop(i) {
                    i += 1;
                }
                let name = &src[start..i];
                while i < b.len() && matches!(b[i], b' ' | b'\t' | b'\r' | b'\n' | b'=') {
                    i += 1;
                }
                let Some(&quote) = b.get(i).filter(|q| matches!(q, b'"' | b'\'')) else { continue };
                let from = i + 1;
                let to = b[from..].iter().position(|&c| c == quote).map_or(b.len(), |n| from + n);
                e.attributes.push((intern(name), unescape(&src[from..to])));
                i = (to + 1).min(b.len());
            }
        }
    }
    (e, b.len(), true)
}

fn unescape(s: &str) -> String {
    if !s.contains('&') {
        return s.to_string();
    }
    let mut out = String::with_capacity(s.len());
    let mut rest = s;
    while let Some(i) = rest.find('&') {
        out.push_str(&rest[..i]);
        rest = &rest[i..];
        let end = rest.bytes().take(12).position(|b| b == b';');
        let c = end.and_then(|end| match &rest[1..end] {
            "amp" => Some('&'),
            "lt" => Some('<'),
            "gt" => Some('>'),
            "quot" => Some('"'),
            "apos" => Some('\''),
            n => {
                let n = n.strip_prefix('#')?;
                let code = match n.strip_prefix(['x', 'X']) {
                    Some(hex) => u32::from_str_radix(hex, 16).ok()?,
                    None => n.parse().ok()?,
                };
                char::from_u32(code)
            }
        });
        match (c, end) {
            (Some(c), Some(end)) => {
                out.push(c);
                rest = &rest[end + 1..];
            }
            _ => {
                out.push('&');
                rest = &rest[1..];
            }
        }
    }
    out.push_str(rest);
    out
}

/// Text for XML. Characters XML 1.0 does not allow are left out.
pub fn escape(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\t' | '\n' | '\r' => out.push(c),
            c if c < ' ' || c == '\u{FFFE}' || c == '\u{FFFF}' => {}
            c => out.push(c),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_tree_with_local_names() {
        let e = parse(b"<?xml version='1.0'?><w:a x:k='1 &amp; 2'><w:b/>t&#65;<![CDATA[<c>]]></w:a>").unwrap();
        assert_eq!((&*e.name, e.attribute("k"), e.text().as_str()), ("a", Some("1 & 2"), "tA<c>"));
        assert!(e.child("b").is_some());
    }

    #[test]
    fn damaged_files_give_what_they_have() {
        assert_eq!(parse(b"<a><b>text").unwrap().text(), "text");
        assert!(parse(b"").is_none());
        assert!(parse(b"<").is_some());
        let deep = "<a>".repeat(100_000);
        assert!(parse(deep.as_bytes()).is_some());
    }
}
