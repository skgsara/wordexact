//! Upgrade of private codes written by wordexact before native outline encoding.
//!
//! Early versions stored outlines, bullets and counters as `0xDC 0x50..=0x55`, footnote options
//! as `0xD4 0x60` and private `WEO1`/`WEC1` packets. WP 8.1 hangs on some of them and drops text
//! after others, so they are replaced while loading and can never be written again.
//! See `docs/re/18-native-outline-encoding.md`. The merge codes `0xDB 0x90..=0x9B` are replaced here too.

use super::legacy_refs::{has_legacy_refs, upgrade_refs};
use super::legacy_tables::{is_legacy_table_code, upgrade_table_codes};
use super::prefix::{
    CounterPacketDef, OutlineStylePacket, PrefixPacket, WpdPrefix, PACKET_COUNTERS_DATA, PACKET_GRAPHICS_DATA,
    PACKET_OUTLINE_STYLE, PACKET_SUBDOCUMENT,
};
use crate::codes::{
    Attribute, CounterCode, FootnoteOptions, InlineNumberKind, NoteKind, PageNumberMethod,
    RawVariableFunction, Token,
};
use crate::merge_codes::upgrade_legacy_merge_code;
use crate::outline::{outline_item_tokens, CounterState, OutlinePreset, OutlineState};
use std::collections::BTreeMap;

enum LegacyCode {
    FootnoteOptions(FootnoteOptions),
    OutlineDefine(u16, OutlinePreset),
    Item { level: u8, is_bullet: bool },
    CounterDefine(u16),
    CounterAction { action: u8, level: u8, value: u32, name: String },
    End,
}

fn legacy_code(rv: &RawVariableFunction) -> Option<LegacyCode> {
    let (nd, deletable) = match (rv.group, rv.subgroup) {
        (0xD4, 0x60) | (0xDC, 0x50..=0x55) => rv.non_deletable_and_deletable()?,
        _ => return None,
    };
    if !deletable.is_empty() {
        return None;
    }
    let word = |i: usize| i32::from(u16::from_le_bytes([nd[i], nd[i + 1]]));
    let pid = rv.prefix_ids().first().copied();
    Some(match (rv.group, rv.subgroup, nd.len()) {
        // WP 8.1's own 0xD4 0x60 is a Named Region and refers to a prefix packet.
        (0xD4, 0x60, 5) if pid.is_none() => LegacyCode::FootnoteOptions(FootnoteOptions {
            restart_each_page: nd[0] != 0,
            separator_width_wpu: word(1),
            space_between_notes_wpu: word(3),
            ..FootnoteOptions::default()
        }),
        (0xDC, 0x50, 1) => LegacyCode::OutlineDefine(pid?, OutlinePreset::from_u8(nd[0])?),
        (0xDC, 0x51, 2) => LegacyCode::Item {
            level: nd[0].clamp(1, 8),
            is_bullet: nd[1] != 0,
        },
        (0xDC, 0x53, 1) => LegacyCode::CounterDefine(pid?),
        (0xDC, 0x54, 8..) => LegacyCode::CounterAction {
            action: nd[0],
            level: nd[1].clamp(1, 5),
            value: u32::from_le_bytes(nd[2..6].try_into().ok()?),
            name: String::from_utf8_lossy(nd.get(8..8 + word(6) as usize)?).into_owned(),
        },
        (0xDC, 0x52 | 0x55, 0) => LegacyCode::End,
        _ => return None,
    })
}

/// Decode a private `WEC1` counter packet.
fn legacy_counter(pkt: &PrefixPacket) -> Option<CounterPacketDef> {
    let d = &pkt.data;
    if pkt.packet_type != PACKET_COUNTERS_DATA || d.len() < 32 || !d.starts_with(b"WEC1") {
        return None;
    }
    Some(CounterPacketDef {
        name: utf16_name(&d[30..]),
        levels: d[4].clamp(1, 5),
        methods: std::array::from_fn(|i| {
            PageNumberMethod::from_wpd_code(d[5 + i]).unwrap_or_default()
        }),
        initial_values: std::array::from_fn(|i| {
            let o = 10 + i * 4;
            u32::from_le_bytes([d[o], d[o + 1], d[o + 2], d[o + 3]])
        }),
    })
}

/// Decode a private `WEO1` outline packet.
fn legacy_outline(pkt: &PrefixPacket) -> Option<OutlineStylePacket> {
    if pkt.packet_type != PACKET_OUTLINE_STYLE || !pkt.data.starts_with(b"WEO1") {
        return None;
    }
    let preset = OutlinePreset::from_u8(*pkt.data.get(4)?)?;
    let name = utf16_name(pkt.data.get(6..)?);
    Some(OutlineStylePacket::from_preset(
        preset,
        if name.is_empty() { preset.display_name() } else { &name },
    ))
}

fn utf16_name(bytes: &[u8]) -> String {
    let units: Vec<u16> = bytes
        .as_chunks::<2>()
        .0
        .iter()
        .map(|c| u16::from_le_bytes(*c))
        .take_while(|&u| u != 0)
        .collect();
    String::from_utf16_lossy(&units)
}

/// Replace every private code and packet of an opened file with WP 8.1's own encoding.
pub(crate) fn upgrade_legacy_codes(prefix: &mut WpdPrefix, mut tokens: Vec<Token>) -> Vec<Token> {
    for packet in prefix.packets.iter_mut().filter(|p| p.packet_type == PACKET_GRAPHICS_DATA) {
        crate::wpg2::repair_start_record(&mut packet.data);
    }
    crate::native_table::repair_table_positions(&mut tokens);
    let mut counters = BTreeMap::new();
    for pkt in &mut prefix.packets {
        if let Some(def) = legacy_counter(pkt) {
            pkt.data = PrefixPacket::make_counter_data(&def);
            counters.insert(pkt.id, def);
        } else if let Some(def) = legacy_outline(pkt) {
            pkt.flags = 0x09;
            pkt.data = PrefixPacket::make_outline_style(&def);
        }
    }
    for i in 0..prefix.packets.len() {
        let pkt = &prefix.packets[i];
        if pkt.packet_type != PACKET_SUBDOCUMENT {
            continue;
        }
        let pid = pkt.id;
        let Some(sub) = prefix.subdocument_tokens(pid).filter(|t| has_legacy(t)) else {
            continue;
        };
        let sub = complete_paragraph_styles(sub);
        let sub = upgrade_stream(prefix, &counters, sub);
        let sub = upgrade_refs(prefix, sub);
        prefix.update_subdocument_packet(pid, &sub);
    }
    let tokens = complete_paragraph_styles(tokens);
    if has_legacy(&tokens) {
        let tokens = upgrade_stream(prefix, &counters, tokens);
        crate::native_graphics::number_captions(prefix, &tokens);
        upgrade_refs(prefix, tokens)
    } else {
        tokens
    }
}

/// Tokens behind which the second pair of start codes of a paragraph style (`0xDD 0x06`, `0x07`)
/// is missing, with its style packet and hash. Early versions of wordexact left it out, and an edit
/// between the two pairs can separate them. Such a heading can hang WP 8.1.
pub(crate) fn incomplete_paragraph_styles<'a>(
    tokens: impl IntoIterator<Item = &'a Token>,
) -> Vec<(usize, u16, u16)> {
    incomplete_paragraph_styles_at(tokens.into_iter().enumerate())
}

/// `incomplete_paragraph_styles` for tokens given with their places; characters may be left out.
pub(crate) fn incomplete_paragraph_styles_at<'a>(
    tokens: impl Iterator<Item = (usize, &'a Token)>,
) -> Vec<(usize, u16, u16)> {
    let mut found = Vec::new();
    // Style and, once seen, the end of its first pair of codes.
    let mut open: Option<(u16, u16, Option<usize>)> = None;
    let mut undo_depth = 0usize;
    for (i, tok) in tokens {
        let rv = match tok {
            Token::RawFixed { code: 0xF1, payload } => {
                match payload.first() {
                    Some(0) => undo_depth += 1,
                    Some(1) => undo_depth = undo_depth.saturating_sub(1),
                    _ => {}
                }
                continue;
            }
            _ if undo_depth > 0 => continue,
            Token::RawVariable(rv) if rv.group == 0xDD => rv,
            _ => continue,
        };
        match rv.subgroup {
            0x04 => open = rv.style_pid_and_hash().map(|(pid, hash)| (pid, hash, None)),
            0x05 => {
                if let Some(o) = &mut open {
                    o.2 = Some(i);
                }
            }
            0x06 => open = None,
            0x08 => {
                if let Some((pid, hash, Some(at))) = open.take() {
                    found.push((at, pid, hash));
                }
            }
            _ => {}
        }
    }
    found
}

fn complete_paragraph_styles(tokens: Vec<Token>) -> Vec<Token> {
    let missing = incomplete_paragraph_styles(&tokens);
    if missing.is_empty() {
        return tokens;
    }
    let mut missing = missing.into_iter().peekable();
    let mut out = Vec::with_capacity(tokens.len() + 2 * missing.len());
    for (i, tok) in tokens.into_iter().enumerate() {
        out.push(tok);
        if let Some((_, pid, hash)) = missing.next_if(|m| m.0 == i) {
            out.extend(RawVariableFunction::para_style_second_codes(pid, hash, &[]));
        }
    }
    out
}

pub(crate) fn has_legacy_tables(tokens: &[Token]) -> bool {
    tokens.iter().any(|t| matches!(t, Token::RawVariable(rv) if is_legacy_table_code(rv)))
}

fn has_legacy(tokens: &[Token]) -> bool {
    has_legacy_tables(tokens) || has_legacy_refs(tokens) || !incomplete_paragraph_styles(tokens).is_empty() || tokens.iter().enumerate().any(|(i, t)| {
        matches!(t, Token::RawVariable(rv)
            if legacy_code(rv).is_some() || upgrade_legacy_merge_code(rv).is_some() || rv.graphics_box_full().is_some() || bare_note_ref(&tokens[i..]).is_some())
    })
}

/// Match a note reference written without WP 8.1's reference-number style.
fn bare_note_ref(tokens: &[Token]) -> Option<NoteKind> {
    let Some(
        [Token::RawVariable(on), Token::AttrOn(Attribute::Superscript), Token::RawVariable(num), Token::RawVariable(num_off), Token::AttrOff(Attribute::Superscript), Token::RawVariable(off)],
    ) = tokens.first_chunk::<6>()
    else {
        return None;
    };
    let (kind, _) = on.note_on()?;
    let number: InlineNumberKind = kind.inline_number();
    (num.inline_number_on() == Some(number)
        && num_off.inline_number_off() == Some(number)
        && off.note_off() == Some(kind))
    .then_some(kind)
}

fn upgrade_stream(
    prefix: &mut WpdPrefix,
    legacy_counters: &BTreeMap<u16, CounterPacketDef>,
    tokens: Vec<Token>,
) -> Vec<Token> {
    let tokens = if has_legacy_tables(&tokens) {
        upgrade_table_codes(prefix, tokens)
    } else {
        tokens
    };
    let mut out: Vec<Token> = Vec::with_capacity(tokens.len());
    let mut outline = OutlineState::default();
    let mut values = CounterState::new();
    let mut i = 0;
    while i < tokens.len() {
        let tok = &tokens[i];
        let Token::RawVariable(rv) = tok else {
            out.push(tok.clone());
            i += 1;
            continue;
        };
        if let Some(kind) = bare_note_ref(&tokens[i..]) {
            let style = prefix.ensure_note_ref_style(kind);
            out.push(tok.clone());
            out.push(Token::RawVariable(RawVariableFunction::note_ref_style_on(kind, style)));
            out.extend_from_slice(&tokens[i + 1..i + 5]);
            out.push(Token::RawVariable(RawVariableFunction::note_ref_style_off()));
            out.push(tokens[i + 5].clone());
            i += 6;
            continue;
        }
        if let Some(codes) = upgrade_legacy_merge_code(rv) {
            out.extend(codes);
            i += 1;
            continue;
        }
        if let Some(code) = crate::native_graphics::upgrade_box(prefix, rv) {
            out.push(Token::RawVariable(code));
            i += 1;
            continue;
        }
        let Some(code) = legacy_code(rv) else {
            // Codes of an already upgraded file edited by an older version still count.
            outline.apply(rv);
            if let Some((pid, op)) = rv.counter_op() {
                if let Some(def) = prefix.counter_by_pid(pid) {
                    values.apply(&def, &op);
                }
            }
            out.push(tok.clone());
            i += 1;
            continue;
        };
        i += 1;
        // Cached text up to the matching end code; never runs past the line.
        let cached_len = |end: u8| {
            tokens[i..]
                .iter()
                .take_while(|t| !t.is_line_break())
                .position(|t| {
                    matches!(t, Token::RawVariable(r) if r.group == 0xDC && r.subgroup == end)
                })
                .map(|n| n + 1)
                .unwrap_or(0)
        };
        match code {
            LegacyCode::FootnoteOptions(opts) => {
                let line = prefix.add_default_table_border_packet();
                out.extend(
                    RawVariableFunction::footnote_options_codes(opts, line).map(Token::RawVariable),
                );
            }
            LegacyCode::OutlineDefine(pid, preset) => {
                let (pid, style) = match prefix.outline_style_by_pid(pid) {
                    Some(style) => (pid, style),
                    None => {
                        let style = OutlineStylePacket::from_preset(preset, preset.display_name());
                        (prefix.add_outline_style_packet(&style), style)
                    }
                };
                push_outline_define(&mut out, &mut outline, pid, &style);
            }
            LegacyCode::Item { level, is_bullet } => {
                i += cached_len(0x52);
                if is_bullet {
                    let style = prefix.ensure_bullet_style(level);
                    out.extend(RawVariableFunction::para_style_on_tokens(&style));
                    // The bullet style brings its own indent.
                    if tokens.get(i).is_some_and(Token::is_tab) {
                        i += 1;
                    }
                    continue;
                }
                let style = match outline.pid.and_then(|p| prefix.outline_style_by_pid(p)) {
                    Some(style) => style,
                    None => {
                        // Older versions numbered undefined outlines I. A. 1.
                        let preset = OutlinePreset::Outline;
                        let style = OutlineStylePacket::from_preset(preset, preset.display_name());
                        let pid = prefix.add_outline_style_packet(&style);
                        push_outline_define(&mut out, &mut outline, pid, &style);
                        style
                    }
                };
                crate::outline::advance_outline_counts(&mut outline.counts, level);
                out.extend(outline_item_tokens(&outline, &style, level));
            }
            LegacyCode::CounterDefine(pid) => {
                let Some(def) = prefix.counter_by_pid(pid) else { continue };
                let initial = legacy_counters.get(&pid).unwrap_or(&def).initial_values;
                push_counter(&mut out, &mut values, pid, &def, CounterCode::set(def.levels, &initial));
            }
            LegacyCode::CounterAction { action, level, value, name } => {
                let known = prefix.counter_by_name(&name);
                let (pid, def) = match known {
                    Some((pid, def)) if level <= def.levels => (pid, def),
                    _ => {
                        let mut def = known.map(|k| k.1).unwrap_or_else(|| CounterPacketDef {
                            name: crate::outline::counter_name(&name),
                            levels: level,
                            methods: Default::default(),
                            initial_values: [0; 5],
                        });
                        def.levels = def.levels.max(level);
                        (prefix.add_counter_packet(&def), def)
                    }
                };
                if !values.entries.contains_key(&def.name) {
                    // Counters used without a definition started at 0 in older versions.
                    push_counter(&mut out, &mut values, pid, &def, CounterCode::set(def.levels, &[0; 5]));
                }
                match action {
                    0 => {
                        values.set(&def.name, level, value);
                        let set = CounterCode::set(def.levels, &values.entries[&def.name].values);
                        push_counter(&mut out, &mut values, pid, &def, set);
                    }
                    1 | 4 => {
                        push_counter(&mut out, &mut values, pid, &def, CounterCode::Increase(level))
                    }
                    2 => push_counter(&mut out, &mut values, pid, &def, CounterCode::Decrease(level)),
                    _ => {}
                }
                if matches!(action, 3 | 4) {
                    i += cached_len(0x55);
                    out.extend(RawVariableFunction::counter_display_tokens(
                        pid,
                        level,
                        &values.display(&def.name, level),
                    ));
                }
            }
            LegacyCode::End => {}
        }
    }
    out
}

fn push_outline_define(
    out: &mut Vec<Token>,
    outline: &mut OutlineState,
    pid: u16,
    style: &OutlineStylePacket,
) {
    for code in RawVariableFunction::outline_start_codes(pid, style) {
        outline.apply(&code);
        out.push(Token::RawVariable(code));
    }
}

fn push_counter(
    out: &mut Vec<Token>,
    values: &mut CounterState,
    pid: u16,
    def: &CounterPacketDef,
    op: CounterCode,
) {
    values.apply(def, &op);
    out.push(Token::RawVariable(RawVariableFunction::counter_code(pid, &op)));
}
