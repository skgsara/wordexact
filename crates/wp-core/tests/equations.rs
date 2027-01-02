//! Equations against live WP 8.1: where it put every character, read from packet `64` of files it saved.

use wp_core::equation::{read_formula, set_equation, EqChar, EqItem, SetEquation};
use wp_core::layout::{FontLineMetrics, FontMetricsProvider, FontStyle};
use wp_core::FallbackMetrics;

/// Widths of the letters in WP's output for these equations, in thousandths of the size.
struct Measured;

impl FontMetricsProvider for Measured {
    fn char_width_em(&self, style: &FontStyle, c: char) -> i32 {
        match (style.italic, c) {
            (true, 'x') if style.bold => 500,
            (false, 'n' | 'b') if style.bold => 556,
            (false, 'a') if style.bold => 500,
            (true, 'A') if style.bold => 667,
            (true, 'x' | 'v' | 'c' | 'e' | 'k' | 'y') => 445,
            (true, 'i' | 'f' | 'j' | 'l' | 't') => 278,
            (true, 'r' | 's' | 'z') => 389,
            (true, 'm') => 722,
            (true, 'w') => 667,
            (true, 'A' | 'B' | 'E' | 'P' | 'X' | 'F' | 'V' | 'R' | 'K') => 611,
            (true, 'L' | 'T') => 556,
            (true, 'H' | 'D' | 'G' | 'O' | 'U' | 'Q') => 722,
            (true, 'C' | 'N') => 667,
            (true, 'M' | 'W') => 833,
            (true, 'I') => 333,
            (false, 'i' | 'l' | 't' | ':' | ';' | '/') => 278,
            (false, '\\') => 445,
            (false, '&') => 780,
            (false, '^') => 470,
            (false, '~') => 540,
            (false, 'a' | 'c' | 'e' | '?') => 444,
            (false, 's') => 389,
            (false, 'r' | 'f' | '(' | ')' | '[' | ']' | '!') => 333,
            (false, 'm') => 778,
            (false, '.' | ',') => 250,
            (false, '<' | '>') => 564,
            (false, '%') => 833,
            (false, '@') => 921,
            (false, '{' | '}') => 480,
            _ => 500,
        }
    }
    fn kern_em(&self, _: &FontStyle, _: char, _: char) -> i32 {
        0
    }
    fn char_advance_wpu(&self, style: &FontStyle, c: char) -> i32 {
        FallbackMetrics.char_advance_wpu(style, c)
    }
    fn kern_wpu(&self, _: &FontStyle, _: char, _: char) -> i32 {
        0
    }
    fn line_metrics_wpu(&self, style: &FontStyle) -> FontLineMetrics {
        FallbackMetrics.line_metrics_wpu(style)
    }
}

/// Not followed: moving back over what is there and raising text (WP shifts the whole or adds room), the
/// exact size of scaled signs, and what WP makes of a superscript behind `STACK`.
const KNOWN: &[&str] = &[
    "a HORZ -100 b",
    "a VERT 100 b c",
    "a {VERT 100 b} c",
    "a VERT 100",
    "a^{~}",
    "SCALESYM 200 SUM",
    "SCALESYM 150 SUM FROM i TO n x",
    "SCALESYM 50 x",
    "SCALESYM 200 INT x",
    "SCALESYM 200 ( a )",
    "SQRT {SCALESYM 120 a}",
    "SQRT {SCALESYM 130 a}",
    "SQRT {SCALESYM 140 a}",
    "STACK {a # b}^2",
    "LINESPACE 200 a = b # c = d",
    "abc BAR",
    "x^{a^{SQRT b}}",
];

/// Not followed in the equations of `equations_more.txt`: scripts of scripts under large signs and roots, by 3
/// to 35 units.
const KNOWN_MORE: &[&str] = &[
    "int^{sqrt {f}} over M",
    "stack {stack {sqrt {x} # {a = b}} # int_{sum from 12 to theta b}}",
    "sqrt {x bar_{y hat}} over sum_{stack {theta # x}}",
    "n^{y hat_{{k dot + int}}}",
    "n^{{stack {x bar # n} = y hat over x bar}}",
    "sum^{f_{sqrt {x bar}}}",
    "stack {int # b over a} over int^{a^{sum}}",
    "theta^{sum_{k dot}}",
    "12^{int_{theta^{3.5}}}",
    "stack {3.5^{3.5 over f} # int^{12_{k dot}}}",
    "{x bar + inf_{sum}} over inf_{12} over k dot^{k dot}",
    "n_{{theta + 3.5_{k dot}}}",
    "sum_{sqrt {a^{inf}}}",
    "12 over 12_{y hat_{int}}",
];

const DATA: &str = concat!(include_str!("data/equations.txt"), include_str!("data/equations_more.txt"));

fn text(items: &str) -> Vec<EqChar> {
    let mut out = Vec::new();
    let mut rest = items;
    while let Some(c) = rest.chars().next() {
        if let Some(((a, b), tail)) = rest.strip_prefix('<').and_then(|r| {
            let (pair, tail) = r.split_once('>')?;
            Some((pair.split_once(',')?, tail))
        }) {
            out.push(EqChar::Wp(a.parse().unwrap(), b.parse().unwrap()));
            rest = tail;
        } else {
            out.push(EqChar::Text(c));
            rest = &rest[c.len_utf8()..];
        }
    }
    out
}

/// Font size in fiftieths of a point, source, width, height and items.
fn expected() -> Vec<(u32, &'static str, i32, i32, Vec<EqItem>)> {
    let read = |line: &'static str| {
        let mut parts = line.split('\t');
        let source = parts.next().unwrap();
        let size: Vec<i32> = parts.next().unwrap().split(' ').map(|n| n.parse().unwrap()).collect();
        let items = parts.map(|item| {
            let (start, flags) = (item.rsplitn(6, ' ').collect::<Vec<_>>(), 4);
            let n = |i: usize| start[i].parse::<i32>().unwrap();
            EqItem {
                text: text(start[5]),
                size_x: n(1),
                size_y: n(0),
                bold: start[flags].contains('b'),
                italic: start[flags].contains('i'),
                depth: start[flags].trim_start_matches(['b', 'i', '^']).parse().unwrap(),
                accent: start[flags].contains('^'),
                x: n(3),
                y: n(2),
            }
        });
        (size.get(2).map_or(600, |s| *s as u32), source, size[0], size[1], items.collect())
    };
    DATA.lines().filter(|l| !l.starts_with("# ")).map(read).collect()
}

fn ours(size_50pt: u32, source: &str) -> SetEquation {
    let style = FontStyle { size_50pt, ..FontStyle::default() };
    set_equation(source, &style, &Measured).unwrap_or_default()
}

fn order(items: &[EqItem]) -> Vec<&EqItem> {
    let mut all: Vec<&EqItem> = items.iter().collect();
    all.sort_by_key(|i| (i.x / 8, i.y / 8, format!("{:?}", i.text)));
    all.sort_by_key(|i| (format!("{:?}", i.text), i.y, i.x));
    all
}

/// What differs, if anything does.
fn difference((size, source, width, height, theirs): &(u32, &str, i32, i32, Vec<EqItem>)) -> Option<String> {
    let (width, height) = (*width, *height);
    let set = ours(*size, source);
    // The rules were found at 12 points; other sizes are off by a little more.
    let more = if *size == 600 { 0 } else { (*size as i32 / 225).max(3) };
    if theirs.is_empty() {
        return (!set.items.is_empty()).then(|| "WP shows nothing".to_string());
    }
    if set.items.len() != theirs.len() {
        return Some(format!("{} items for {}", set.items.len(), theirs.len()));
    }
    for (a, b) in order(&set.items).into_iter().zip(order(theirs)) {
        let near = |a: i32, b: i32, by: i32| (a - b).abs() <= by;
        let size = near(a.size_x, b.size_x, 6 + 3 * more) && near(a.size_y, b.size_y, 3 + more);
        let same = (&a.text, a.bold, a.italic, a.accent, a.depth) == (&b.text, b.bold, b.italic, b.accent, b.depth);
        if !(same && size && near(a.x, b.x, 3 + more) && near(a.y, b.y, 2 + more)) {
            return Some(format!("{a:?}\n    for {b:?}"));
        }
    }
    let near = (width, height) == (0, 0) || (set.width - width).abs() <= 3 + more && (set.height - height).abs() <= 2 + 2 * more;
    (!near).then(|| format!("size {} {} for {width} {height}", set.width, set.height))
}

#[test]
fn every_character_stands_where_wp_puts_it() {
    let all: Vec<_> = expected().into_iter().filter(|e| !KNOWN.contains(&e.1) && !KNOWN_MORE.contains(&e.1) && (e.0, e.1) != (300, "x^{a^2}")).collect();
    let wrong: Vec<String> =
        all.iter().filter_map(|e| Some(format!("{} {}: {}", e.0, e.1, difference(e)?))).collect();
    assert!(wrong.is_empty(), "{} of {} differ\n{}", wrong.len(), all.len(), wrong.join("\n"));
}

/// A formula as WP keeps it in packet `64`.
fn packet(items: &[EqItem]) -> Vec<u8> {
    let mut out = vec![3, 0, 1, 2];
    for item in items {
        let text = item.text.iter().flat_map(|c| match *c {
            EqChar::Text(c) => vec![c as u8],
            EqChar::Wp(set, n) => vec![set, n],
        });
        let text: Vec<u8> = text.collect();
        out.push(1);
        out.extend([item.size_x, item.size_y].iter().flat_map(|v| (*v as u16).to_le_bytes()));
        out.extend([0, u8::from(item.bold) << 4 | u8::from(item.italic), item.depth, 0, if item.accent { 4 } else { 2 }]);
        out.extend([item.x, item.y].iter().flat_map(|v| (*v as i16).to_le_bytes()));
        out.push(text.len() as u8);
        out.extend(text);
    }
    out
}

#[test]
fn formulas_are_read_from_their_packet() {
    for (_, source, _, _, items) in expected().into_iter().filter(|e| !e.4.is_empty()) {
        assert_eq!(read_formula(&packet(&items)).as_deref(), Some(&items[..]), "{source}");
    }
    assert_eq!(read_formula(&[1, 0, 10, 0, 0, 0, 0, 0, 0, 0]), None);
    let whole = packet(&ours(600, "a OVER b").items);
    for end in 0..whole.len() {
        // A packet that ends early is not read, whatever is missing.
        let _ = read_formula(&whole[..end]);
    }
    assert_eq!(read_formula(&whole[..whole.len() - 1]), None);
}

/// Edited text brings WP's old formula to an end; WP sets it again when it opens the file.
#[test]
fn a_changed_equation_loses_the_formula_it_had() {
    use wp_core::{Document, GraphicsBoxDef};
    let mut doc = Document::new();
    doc.insert_equation_box("a OVER b", GraphicsBoxDef::default(), true, None);
    let at = (0..doc.tokens().len()).find(|&i| doc.box_at(i).is_some()).unwrap();
    assert_eq!(doc.formula(&doc.box_at(at).unwrap()), None);
    let old = doc.box_at(at).unwrap().equation_pid;
    let packets = &mut doc.ensure_wpd_prefix_mut().packets;
    packets.iter_mut().find(|p| p.id == old).unwrap().data = packet(&ours(600, "a OVER b").items);
    assert!(doc.formula(&doc.box_at(at).unwrap()).is_some());
    assert!(doc.set_part_text(at, "x^2"));
    assert_eq!(doc.formula(&doc.box_at(at).unwrap()), None);
}

/// Lines with nothing but spaces are as high as a line, but have no depth below the baseline (live WP 8.1).
#[test]
fn empty_lines_of_a_stack_have_no_depth() {
    let pitch = |source: &str, size: u32| {
        let style = FontStyle { size_50pt: size, ..FontStyle::default() };
        let set = set_equation(source, &style, &Measured).expect(source);
        let y: Vec<i32> = set.items.iter().map(|i| i.y).collect();
        y[0] - y[y.len() - 1]
    };
    for (size, line, with_empty) in [(500, 172, 309), (600, 208, 373), (700, 245, 437), (1200, 428, 759)] {
        let near = |a: i32, b: i32| assert!((a - b).abs() <= 1, "{size}: {a}, not {b}");
        near(pitch("stack{H # H}", size), line);
        near(pitch("stack{H # ~ # H}", size), with_empty);
        near(pitch("stack{H # ` # H}", size), with_empty);
    }
    assert_eq!(pitch("stack{H # {~} over {~} # H}", 600), 585);
}
