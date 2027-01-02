//! The macro commands for codes that an edit has put into the text: tabs, columns, outlines, styles and the settings
//! of paragraphs and pages. The names are WP's; the macros were played in live WP 8.1
//! (docs/re/10-macros-and-preferences.md, "Recording").

use crate::codes::{CenterPageMode, ColumnType, ColumnWidthSpec, ForcedPage, RawVariableFunction, StyleMarkerKind, TabAction, TabAlign, Token};
use crate::document::Document;
use crate::macro_record::{inches, quoted};

/// The commands for what stands in `new` of `after` in place of `old` of `before`. Font, color, attributes, margins,
/// justification and line spacing are not among them: the window records these itself.
pub(crate) fn commands(before: &Document, old: std::ops::Range<usize>, after: &Document, new: std::ops::Range<usize>) -> Vec<String> {
    let of = |doc: &Document, range: std::ops::Range<usize>| doc.tokens().iter_range(range).filter(|t| !t.is_unseen_mark()).cloned().collect::<Vec<Token>>();
    let (gone, came) = (of(before, old.clone()), of(after, new.clone()));
    let ends_columns = |t: &Token| matches!(t, Token::RawVariable(v) if v.column_def_info() == Some(None));
    if came.iter().any(ends_columns) && !gone.iter().any(ends_columns) {
        return vec!["ColumnsOff ()".into()];
    }
    // A new paragraph has codes of its style; the line end is what was typed.
    if came.iter().any(Token::is_paragraph_end) {
        return Vec::new();
    }
    if let Some(command) = item(&gone, &came) {
        return vec![command];
    }
    if let Some(command) = style(before, after, &gone, &came) {
        return vec![command];
    }
    if came.iter().any(|t| t.to_plain_text().is_some()) {
        return Vec::new();
    }
    let codes: Vec<&RawVariableFunction> = came.iter().filter_map(|t| if let Token::RawVariable(v) = t { Some(v) } else { None }).collect();
    let tabs: Vec<TabAction> = codes.iter().filter(|v| v.group == 0xE0).filter_map(|v| TabAction::from_subgroup(v.subgroup)).collect();
    match tabs[..] {
        [TabAction::LeftIndent, TabAction::BackTab] => return vec!["ParagraphHangingIndent ()".into()],
        [TabAction::LeftIndent] => return vec!["Indent ()".into()],
        [TabAction::DoubleIndent] => return vec!["IndentLeftRight ()".into()],
        [TabAction::BackTab] => return vec!["BackTab ()".into()],
        [TabAction::CenterOnMargins { dot_leader: false }] => return vec!["Center ()".into()],
        [TabAction::FlushRight { dot_leader: false }] => return vec!["FlushRight ()".into()],
        _ => {}
    }
    codes.into_iter().filter(|v| !gone.iter().any(|t| matches!(t, Token::RawVariable(g) if g == *v))).filter_map(setting).collect()
}

fn level_of(tokens: &[Token]) -> Option<u8> {
    tokens.iter().find_map(|t| if let Token::RawVariable(v) = t { v.outline_item_on() } else { None })
}

/// A new item of an outline, or one that has another level now.
fn item(gone: &[Token], came: &[Token]) -> Option<String> {
    let new = level_of(came);
    match (level_of(gone), new) {
        (None, Some(level)) => Some(format!("OutlineParagraphNumber (Level: {level})")),
        (Some(old), Some(new)) if new > old => Some("OutlineParagraphDemote ()".into()),
        (Some(old), Some(new)) if new < old => Some("OutlineParagraphPromote ()".into()),
        _ => None,
    }
}

/// A style that was switched on.
fn style(before: &Document, after: &Document, gone: &[Token], came: &[Token]) -> Option<String> {
    use StyleMarkerKind as K;
    let begins = |tokens: &[Token]| {
        tokens.iter().find_map(|t| match t {
            Token::RawVariable(v) => v.style_marker().filter(|m| matches!(m.0, K::CharBeginOn | K::ParaBeginOn1 | K::OpenOn))?.1,
            _ => None,
        })
    };
    let pid = begins(came)?;
    let packet = after.styles().into_iter().find(|s| s.pid == pid)?;
    // The codes of the same style with other contents: it was edited.
    if begins(gone).is_some_and(|old| before.styles().into_iter().any(|s| s.pid == old && s.name == packet.name)) {
        return None;
    }
    match packet.system_id {
        Some(id @ 0xC4..=0xC8) => Some(format!("StyleSystemOn (Style: Heading{}Style!)", id - 0xC3)),
        Some(_) => None,
        None => Some(format!("StyleOn (Style: {})", quoted(&packet.name))),
    }
}

fn on_off(on: bool) -> &'static str {
    if on { "On!" } else { "Off!" }
}

fn setting(v: &RawVariableFunction) -> Option<String> {
    let nd = v.non_deletable_and_deletable()?.0;
    let size = || Some(i32::from(i16::from_le_bytes([*nd.first()?, *nd.get(1)?])));
    let first = nd.first().copied();
    Some(match (v.group, v.subgroup) {
        (0xD3, 0x04) => {
            let set = v.tab_set_def()?;
            // The places count from the left edge of the paper.
            let origin = if set.relative { i32::from(set.origin_wpu) } else { 0 };
            let stops = set.stops.iter().map(|s| {
                let kind = match s.align {
                    TabAlign::Left => "TabLeft",
                    TabAlign::Center => "TabCenter",
                    TabAlign::Right => "TabRight",
                    TabAlign::Decimal => "TabDecimal",
                };
                format!("Position: {}; TabType: {kind}{}!", inches(i32::from(s.pos_wpu) + origin * i32::from(set.relative)), if s.dot_leader { "Dot" } else { "" })
            });
            format!("TabSet (Origin: {}; {{{}}})", if set.relative { "Relative!" } else { "Absolute!" }, stops.collect::<Vec<_>>().join("; "))
        }
        (0xD3, 0x06) => format!("Hyphenation (State: {})", on_off(first? & 1 != 0)),
        (0xD3, 0x0A) => format!("ParagraphSpacing (AmtSpc: {:.2})", f64::from(u32::from_le_bytes(*nd.first_chunk()?)) / 65_536.0),
        (0xD3, 0x0B) => format!("FirstLineIndent (Width: {})", inches(size()?)),
        (0xD3, 0x0C) => format!("MarginAdjustLeft (AmtToAdjust: {})", inches(size()?)),
        (0xD3, 0x0D) => format!("MarginAdjustRight (AmtToAdjust: {})", inches(size()?)),
        (0xD3, 0x13) => {
            let word = [(0, ForcedPage::Even), (1, ForcedPage::Odd), (2, ForcedPage::New)].into_iter().find(|f| Some(f.0) == first)?.1;
            format!("ForcePage (EvenOddNew: {word:?}!)")
        }
        (0xD1, 0x04 | 0x05) => match v.center_page_mode()? {
            CenterPageMode::CurrentOn => "CenterCurrentPage (State: On!)".into(),
            CenterPageMode::CurrentOff => "CenterCurrentPage (State: Off!)".into(),
            CenterPageMode::PagesOn => "CenterPages (State: On!)".into(),
            CenterPageMode::PagesOff => "CenterPages (State: Off!)".into(),
        },
        (0xD1, 0x06) => format!("WidowOrphan (State: {})", on_off(first? & 1 != 0)),
        (0xD2, 0x02) => match v.column_def_info()? {
            None => "ColumnsOff ()".into(),
            Some(def) => {
                let kind = match def.col_type {
                    ColumnType::Newspaper => "Newspaper!",
                    ColumnType::BalancedNewspaper => "NewspaperBalanced!",
                    ColumnType::Parallel => "Parallel!",
                    ColumnType::ParallelBlockProtect => "ParallelBlockProtect!",
                };
                let widths = def.specs.iter().map(|s| match s {
                    ColumnWidthSpec::FixedWpu(w) => format!("Spacing: {}; SpacingDef: Fixed!", inches(*w)),
                    ColumnWidthSpec::Proportional(part) => format!("Spacing: {:.4}; SpacingDef: NotFixed!", (f64::from(*part) / 65_536.0).max(0.0001)),
                });
                let lines = f64::from(def.row_spacing_fp16) / 65_536.0;
                format!("ColumnsDefinition (ColumnsType: {kind}; VerticalSpacing: {lines:.2}; {{{}}})", widths.collect::<Vec<_>>().join("; "))
            }
        },
        _ => return None,
    })
}
