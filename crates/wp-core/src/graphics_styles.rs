//! Format > Graphics Styles: the styles of boxes, lines, borders and fills of a document, WP's own
//! and those made here, as WP 8.1 stores them (docs/re/38-graphics.md).
//!
//! A style is a packet with a name field: the number of one of WP's own styles, or a name. WP's own
//! ones are in a document only when something uses them or when they were changed.

use crate::border_styles::{BorderStyle, FillStyle, BORDER_STYLES, FILL_STYLES};
use crate::document::Document;
use crate::fill::{FillKind, GradientShape};
use crate::line_styles;
use crate::native_graphics::{
    border_data, box_style_name, ensure_border, ensure_box_style, ensure_packet, line_style_data, name_field,
    read_border, read_fill, read_line_style, style_name, style_packet, style_sections, Border, BoxSpec, LineStyle,
    BOX_STYLES, PACKET_BORDER, PACKET_BOX_STYLE, PACKET_FILL, PACKET_LINE_STYLE, STYLE_CUSTOM,
};
use crate::wpd::prefix::WpdPrefix;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StyleSort {
    Box,
    Line,
    Border,
    Fill,
}

impl StyleSort {
    pub const ALL: [Self; 4] = [Self::Box, Self::Line, Self::Border, Self::Fill];

    fn packet(self) -> u8 {
        match self {
            Self::Box => PACKET_BOX_STYLE,
            Self::Line => PACKET_LINE_STYLE,
            Self::Border => PACKET_BORDER,
            Self::Fill => PACKET_FILL,
        }
    }

    /// The names of WP's own list.
    fn names(self) -> Vec<&'static str> {
        match self {
            Self::Box => BOX_STYLES.iter().map(|s| s.1).collect(),
            Self::Line => line_styles::names().collect(),
            Self::Border => BORDER_STYLES.iter().map(|s| s.name).collect(),
            Self::Fill => FILL_STYLES.iter().map(|s| s.name).collect(),
        }
    }
}

/// Colors and pattern of a fill style.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FillLook {
    /// Foreground and background with their shade in percent.
    pub colors: [[u8; 4]; 2],
    pub kind: Option<FillKind>,
}

/// The name in the name field of a style packet that is stored by name.
fn stored_name(prefix: &WpdPrefix, pid: u16) -> Option<String> {
    let letters: Vec<u16> =
        style_name(prefix, pid)?.get(4..)?.as_chunks::<2>().0.iter().map(|c| u16::from_le_bytes(*c)).collect();
    (!letters.is_empty()).then(|| String::from_utf16_lossy(&letters))
}

fn name_of(prefix: &WpdPrefix, sort: StyleSort, pid: u16) -> Option<String> {
    let own = match sort {
        StyleSort::Box => box_style_name(BoxSpec::from_style(prefix, pid)?.style),
        StyleSort::Line => line_styles::name_of(prefix, pid),
        StyleSort::Border => BorderStyle::of_packet(prefix, pid).map(|s| s.name),
        StyleSort::Fill => FillStyle::of_packet(prefix, pid).map(|s| s.name),
    };
    own.map(str::to_string).or_else(|| stored_name(prefix, pid))
}

/// Styles wordexact makes for a single box, which are not for the list.
fn is_unnamed(name: &str) -> bool {
    let mut parts = name.split(' ');
    matches!(parts.next(), Some("Border" | "Line" | "Fill"))
        && parts.next().is_some_and(|n| n.len() >= 6 && n.bytes().all(|b| b.is_ascii_hexdigit()))
        && parts.next().is_none()
}

fn rest_of_fill(look: &FillLook) -> Vec<u8> {
    match look.kind {
        Some(FillKind::Gradient { shape, steps, degrees, center }) => {
            let shape = match shape {
                GradientShape::Linear => 0,
                GradientShape::Radial => 1,
                GradientShape::Rectangular => 2,
            };
            let mut d = vec![1, 0x0B, 0, shape];
            d.extend(steps.to_le_bytes());
            d.extend([0, 0]);
            d.extend(degrees.to_le_bytes());
            d.extend(center.0.to_le_bytes());
            d.extend(center.1.to_le_bytes());
            d
        }
        Some(FillKind::Pattern(n)) => vec![0, 2, 0, 0, n],
        None => vec![0, 2, 0, 0, 0],
    }
}

impl Document {
    /// The packet of the style `name`, if the document has it.
    fn style_packet_of(&self, sort: StyleSort, name: &str) -> Option<u16> {
        let prefix = self.wpd_prefix()?;
        let all = prefix.packets.iter().filter(|p| p.packet_type == sort.packet());
        all.map(|p| p.id).find(|&pid| name_of(prefix, sort, pid).is_some_and(|n| n.eq_ignore_ascii_case(name.trim())))
    }

    /// The names of the styles: WP's, then those of the document.
    pub fn graphics_style_names(&self, sort: StyleSort) -> Vec<String> {
        let mut out: Vec<String> = sort.names().into_iter().map(str::to_string).collect();
        if let Some(prefix) = self.wpd_prefix() {
            for p in prefix.packets.iter().filter(|p| p.packet_type == sort.packet()) {
                let name = name_of(prefix, sort, p.id).filter(|n| !is_unnamed(n) && !out.contains(n));
                out.extend(name);
            }
        }
        out
    }

    /// Whether the style is one of the document's own, and not of WP's list.
    pub fn is_own_graphics_style(&self, sort: StyleSort, name: &str) -> bool {
        !sort.names().iter().any(|n| n.eq_ignore_ascii_case(name.trim()))
    }

    /// The settings a box style gives.
    pub fn box_style_look(&self, name: &str) -> Option<BoxSpec> {
        let stored = self.style_packet_of(StyleSort::Box, name);
        stored.and_then(|pid| BoxSpec::from_style(self.wpd_prefix()?, pid)).or_else(|| {
            let own = BOX_STYLES.iter().find(|s| s.1.eq_ignore_ascii_case(name.trim()))?;
            Some(BoxSpec::system(own.0))
        })
    }

    pub fn line_style_look(&self, name: &str) -> Option<LineStyle> {
        let stored = self.style_packet_of(StyleSort::Line, name);
        stored
            .and_then(|pid| read_line_style(self.wpd_prefix()?, pid))
            .or_else(|| line_styles::look(line_styles::by_name(name)?))
    }

    pub fn border_style_look(&self, name: &str) -> Option<Border> {
        if let Some(pid) = self.style_packet_of(StyleSort::Border, name) {
            return read_border(self.wpd_prefix()?, pid);
        }
        let mut scratch = WpdPrefix::minimal_wp81().0;
        let pid = BorderStyle::by_name(name)?.packet(&mut scratch);
        read_border(&scratch, pid)
    }

    pub fn fill_style_look(&self, name: &str) -> Option<FillLook> {
        let read = |prefix: &WpdPrefix, pid: u16| {
            let body = style_sections(prefix.packet_by_id(pid)?)?.1.nth(1)?;
            let colors = [*body.get(1..)?.first_chunk()?, *body.get(5..)?.first_chunk()?];
            Some(FillLook { colors, kind: read_fill(prefix, pid)?.1.map(|p| p.kind) })
        };
        if let Some(pid) = self.style_packet_of(StyleSort::Fill, name) {
            return read(self.wpd_prefix()?, pid);
        }
        let mut scratch = WpdPrefix::minimal_wp81().0;
        let pid = FillStyle::by_name(name)?.packet(&mut scratch);
        read(&scratch, pid)
    }

    /// Put `data` into the packet of a style, or make one. All that uses the style changes with it.
    fn store_style(&mut self, sort: StyleSort, name: &str, make: impl FnOnce(&mut WpdPrefix, Vec<u8>) -> Vec<u8>) -> u16 {
        let old = self.style_packet_of(sort, name);
        let prefix = self.wpd_prefix_for_edit();
        let field = old.and_then(|pid| style_name(prefix, pid).map(<[u8]>::to_vec)).unwrap_or_else(|| {
            let number = match sort {
                StyleSort::Box => BOX_STYLES.iter().find(|s| s.1.eq_ignore_ascii_case(name.trim())).map(|s| s.0),
                _ => None,
            };
            name_field(number.filter(|n| *n <= 0), name.trim())
        });
        let data = make(prefix, field);
        let pid = match old.and_then(|pid| prefix.packets.iter_mut().find(|p| p.id == pid)) {
            Some(p) => {
                p.data = data;
                p.id
            }
            None => ensure_packet(prefix, sort.packet(), 0x09, data),
        };
        self.note_prefix_mutated();
        pid
    }

    /// The name of the style of the box at `at`.
    pub fn box_style_of(&self, at: usize) -> Option<String> {
        name_of(self.wpd_prefix()?, StyleSort::Box, self.box_at(at)?.style_pid)
    }

    /// The packet of a style of WP's list, which is added with WP's settings if need be.
    fn packet_for_edit(&mut self, sort: StyleSort, name: &str) -> Option<u16> {
        if let Some(pid) = self.style_packet_of(sort, name) {
            return Some(pid);
        }
        let prefix = self.wpd_prefix_for_edit();
        match sort {
            StyleSort::Box => {
                let own = BOX_STYLES.iter().find(|s| s.1.eq_ignore_ascii_case(name.trim()))?;
                Some(ensure_box_style(prefix, own.0))
            }
            StyleSort::Line => line_styles::packet(prefix, name),
            StyleSort::Border => Some(BorderStyle::by_name(name)?.packet(prefix)),
            StyleSort::Fill => Some(FillStyle::by_name(name)?.packet(prefix)),
        }
    }

    pub fn save_line_style(&mut self, name: &str, style: &LineStyle) -> u16 {
        self.packet_for_edit(StyleSort::Line, name);
        self.store_style(StyleSort::Line, name, |_, field| line_style_data(style, field))
    }

    pub fn save_border_style(&mut self, name: &str, border: &Border) -> u16 {
        self.packet_for_edit(StyleSort::Border, name);
        self.store_style(StyleSort::Border, name, |prefix, field| border_data(prefix, border, field))
    }

    pub fn save_fill_style(&mut self, name: &str, look: &FillLook) -> u16 {
        self.packet_for_edit(StyleSort::Fill, name);
        self.store_style(StyleSort::Fill, name, |_, field| {
            let mut body = vec![0];
            body.extend(look.colors.iter().flatten());
            body.extend(rest_of_fill(look));
            style_packet(&[], &[field, body])
        })
    }

    /// Change a box style, or make a new one from the settings of `look`.
    pub fn save_box_style(&mut self, name: &str, look: &BoxSpec) -> u16 {
        let pid = self.packet_for_edit(StyleSort::Box, name);
        let prefix = self.wpd_prefix_for_edit();
        let start = pid.unwrap_or_else(|| ensure_box_style(prefix, if look.style == STYLE_CUSTOM { 0 } else { look.style }));
        let border = match (look.border_pid, &look.border) {
            (_, None) => 0,
            (0, Some(b)) => ensure_border(prefix, b),
            (pid, _) => pid,
        };
        let Some(packet) = prefix.packet_by_id(start) else { return 0 };
        let Some((mut kids, sections)) = style_sections(packet) else { return 0 };
        let mut fields: Vec<Vec<u8>> = sections.map(<[u8]>::to_vec).collect();
        // What `BoxSpec::from_style` needs is there; the rest may be too short in a damaged file.
        let least = [0, 0, 1, 3, 7, 1, 1, 0, 0];
        if fields.len() < least.len() {
            return 0;
        }
        for (field, least) in fields.iter_mut().zip(least) {
            field.resize(field.len().max(least), 0);
        }
        let word = |v: u16| v.to_le_bytes();
        let mut position = vec![fields[2][0], look.general, look.h_flags];
        position.extend(look.h_offset.to_le_bytes());
        position.extend(look.columns);
        position.push(look.v_flags);
        position.extend(look.v_offset.to_le_bytes());
        for (kind, size) in [look.width, look.height] {
            position.push(kind);
            position.extend(word(size));
        }
        fields[2] = position;
        fields[3][1] = look.content;
        fields[3][2] = look.content_align;
        fields[4][1] = look.caption_flags;
        fields[4][2] = look.caption_width.0 | look.caption_turns << 2;
        fields[4][3..5].copy_from_slice(&word(look.caption_width.1));
        fields[4][5..7].copy_from_slice(&look.caption_offset.to_le_bytes());
        fields[7] = vec![0, look.wrap];
        // The packets of the border and the fill come last.
        let is = |pid: u16, kind: u8| prefix.packet_by_id(pid).is_some_and(|p| p.packet_type == kind);
        let named = look.style > 0 || kids.contains(&0);
        let old_fill = kids.iter().copied().find(|&k| is(k, PACKET_FILL)).unwrap_or(0);
        if named {
            // WP 8's styles keep an empty place for what they lack.
            kids.truncate(3);
        } else {
            kids.retain(|&k| !is(k, PACKET_BORDER) && !is(k, PACKET_FILL));
        }
        let fill = match (look.fill_pid, look.fill) {
            (_, None) => 0,
            (0, Some(_)) => old_fill,
            (pid, _) => pid,
        };
        for (at, pid) in [(5, border), (6, fill)] {
            if named || pid != 0 {
                kids.push(pid);
            }
            fields[at][0] = u8::from(named || pid != 0);
        }
        if fields[5].len() > 5 && look.border.as_ref().is_none_or(|b| !b.exact_spacing) || pid.is_none() {
            fields[5] = vec![fields[5][0], 2, 0, 0, 0];
        }
        self.store_style(StyleSort::Box, name, |_, field| {
            fields[0] = field;
            style_packet(&kids, &fields)
        })
    }

    /// Take a style out of the document: one of its own if nothing uses it, or the changes of one of
    /// WP's. `false` if it stays.
    pub fn delete_graphics_style(&mut self, sort: StyleSort, name: &str) -> bool {
        let Some(pid) = self.style_packet_of(sort, name) else { return false };
        if self.is_own_graphics_style(sort, name) {
            let text: Vec<_> = self.tokens().iter().map(|t| t.clone()).collect();
            if self.wpd_prefix().is_none_or(|prefix| prefix.is_used(pid, &text)) {
                return false;
            }
            self.wpd_prefix_for_edit().clear_packet(pid);
            self.note_prefix_mutated();
            return true;
        }
        // WP's own settings, as a document without the style gets them.
        let plain = Document::new();
        match sort {
            StyleSort::Box => {
                let Some(look) = plain.box_style_look(name) else { return false };
                let look = BoxSpec { border_pid: 0, fill_pid: 0, ..look };
                self.save_box_style(name, &look);
            }
            StyleSort::Line => {
                let Some(look) = plain.line_style_look(name) else { return false };
                self.save_line_style(name, &look);
            }
            StyleSort::Border => {
                let Some(look) = plain.border_style_look(name) else { return false };
                self.save_border_style(name, &look);
            }
            StyleSort::Fill => {
                let Some(look) = plain.fill_style_look(name) else { return false };
                self.save_fill_style(name, &look);
            }
        }
        true
    }

    /// Copy a graphics style under another name.
    pub fn copy_graphics_style(&mut self, sort: StyleSort, name: &str, new: &str) -> bool {
        let from = self.clone();
        self.copy_graphics_style_of(&from, sort, name, new)
    }

    fn copy_graphics_style_of(&mut self, from: &Document, sort: StyleSort, name: &str, new: &str) -> bool {
        match sort {
            StyleSort::Box => {
                let Some(mut look) = from.box_style_look(name) else { return false };
                let looks = from.looks_of(&look);
                (look.border_pid, look.fill_pid) = (0, 0);
                // Borders and fills by the names of their styles; those without one keep their lines.
                let known = |sort, n: &Option<String>| n.as_ref().is_some_and(|n| self.graphics_style_names(sort).contains(n));
                let (border, fill) = (known(StyleSort::Border, &looks.border), known(StyleSort::Fill, &looks.fill));
                if border {
                    self.border_into(&mut look, looks.border.as_deref());
                }
                if fill {
                    self.fill_into(&mut look, looks.fill.as_deref());
                } else {
                    look.fill = None;
                }
                self.save_box_style(new, &look);
            }
            StyleSort::Line => {
                let Some(look) = from.line_style_look(name) else { return false };
                self.save_line_style(new, &look);
            }
            StyleSort::Border => {
                let Some(look) = from.border_style_look(name) else { return false };
                self.save_border_style(new, &look);
            }
            StyleSort::Fill => {
                let Some(look) = from.fill_style_look(name) else { return false };
                self.save_fill_style(new, &look);
            }
        }
        self.note_prefix_mutated();
        true
    }

    /// Give a graphics style of the document another name. What uses it stays as it is.
    pub fn rename_graphics_style(&mut self, sort: StyleSort, name: &str, new: &str) -> bool {
        let Some(pid) = self.style_packet_of(sort, name).filter(|_| self.is_own_graphics_style(sort, name)) else { return false };
        let field = name_field(None, new);
        let prefix = self.wpd_prefix_for_edit();
        let Some(packet) = prefix.packets.iter_mut().find(|p| p.id == pid) else { return false };
        let Some((kids, sections)) = style_sections(packet) else { return false };
        let mut fields: Vec<Vec<u8>> = sections.map(<[u8]>::to_vec).collect();
        let Some(first) = fields.first_mut() else { return false };
        *first = field;
        packet.data = style_packet(&kids, &fields);
        self.note_prefix_mutated();
        true
    }

    /// Bring in the graphics styles that `other` has made itself: lines and fills first, which the others use.
    /// Returns how many came.
    pub fn take_graphics_styles(&mut self, other: &Document) -> usize {
        let mut count = 0;
        for sort in [StyleSort::Line, StyleSort::Fill, StyleSort::Border, StyleSort::Box] {
            for name in other.graphics_style_names(sort).into_iter().filter(|n| other.is_own_graphics_style(sort, n)) {
                count += usize::from(self.copy_graphics_style_of(other, sort, &name, &name));
            }
        }
        count
    }

    /// Insert an empty box of the style `name`. Returns the place of its code.
    pub fn insert_box_named(&mut self, name: &str) -> Option<usize> {
        let pid = self.packet_for_edit(StyleSort::Box, name)?;
        Some(self.insert_box_of_style(pid))
    }

    /// Give the box at `at` the style `name`.
    pub fn set_box_style_named(&mut self, at: usize, name: &str) -> bool {
        match self.packet_for_edit(StyleSort::Box, name) {
            Some(pid) => self.set_box_style_packet(at, pid),
            None => false,
        }
    }
}

/// What a box uses of the border and fill styles, by name.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct BoxLooks {
    pub border: Option<String>,
    pub fill: Option<String>,
    /// Colors in place of those of the fill style.
    pub fill_colors: Option<[[u8; 4]; 2]>,
}

impl Document {
    /// Give the box at `at` a border and fill by the names of the styles. `false` if a name is not known.
    pub fn set_box_looks(&mut self, at: usize, looks: &BoxLooks) -> bool {
        let packet = |doc: &mut Self, sort, name: &Option<String>| match name {
            Some(name) => doc.packet_for_edit(sort, name),
            None => Some(0),
        };
        let Some(border) = packet(self, StyleSort::Border, &looks.border) else { return false };
        let Some(fill) = packet(self, StyleSort::Fill, &looks.fill) else { return false };
        let colors = looks.fill_colors.filter(|_| fill != 0);
        self.use_looks(at, border, fill, colors)
    }

    /// Use a border and fill, by the names of their styles, in a description of a box.
    pub fn looks_into(&mut self, spec: &mut BoxSpec, looks: &BoxLooks) -> bool {
        let border = self.border_into(spec, looks.border.as_deref());
        self.fill_into(spec, looks.fill.as_deref()) && border
    }

    /// The border alone; no name is no border. `false` if there is no style of this name.
    pub fn border_into(&mut self, spec: &mut BoxSpec, name: Option<&str>) -> bool {
        let pid = name.and_then(|n| self.packet_for_edit(StyleSort::Border, n)).unwrap_or(0);
        let Some(prefix) = self.wpd_prefix() else { return false };
        (spec.border_pid, spec.border) = (pid, read_border(prefix, pid));
        pid != 0 || name.is_none()
    }

    /// The same for the fill.
    pub fn fill_into(&mut self, spec: &mut BoxSpec, name: Option<&str>) -> bool {
        let pid = name.and_then(|n| self.packet_for_edit(StyleSort::Fill, n)).unwrap_or(0);
        let Some(prefix) = self.wpd_prefix() else { return false };
        let shown = read_fill(prefix, pid);
        (spec.fill_pid, spec.fill_colors) = (pid, None);
        (spec.fill, spec.fill_pattern) = (shown.map(|f| f.0), shown.and_then(|f| f.1));
        pid != 0 || name.is_none()
    }

    /// The border and fill that a description of a box names. Those made for a single box have names that
    /// [`graphics_style_names`](Self::graphics_style_names) does not list.
    pub fn looks_of(&self, spec: &BoxSpec) -> BoxLooks {
        let name = |sort, pid| name_of(self.wpd_prefix()?, sort, pid);
        BoxLooks {
            border: name(StyleSort::Border, spec.border_pid),
            fill: name(StyleSort::Fill, spec.fill_pid),
            fill_colors: spec.fill_colors,
        }
    }

    /// The border and fill of the box at `at`.
    pub fn box_looks(&self, at: usize) -> Option<BoxLooks> {
        Some(self.looks_of(&self.box_at(at)?))
    }
}
