//! WP 8.1's macro commands for the Format menu, with the names, parameters and enumerations of
//! WP's own macro language (read from macros WP recorded and from its command list; see
//! `docs/re/37-format-commands.md`).

use crate::border_styles::{BorderFill, BorderStyle, FillStyle};
use crate::codes::{AdvanceKind, Attribute, NoteKind, NoteNumbering, PageNumberMethod};
use crate::document::Document;
use crate::drop_cap::DropCap;
use crate::line_styles;
use crate::note_options::{NoteOptions, SeparatorPlace};
use crate::prefs::RedlineMethod;
use crate::print::DuplexMode;
use crate::typesetting::PrinterCommand;
use crate::line_number::{LineNumberFont, LineNumbering};
use crate::macro_engine::{MacroHost, MacroValue};
use crate::units::Wpu;

/// Parameters of a command: by name as WP records them, or by place.
pub(crate) struct Args<'a>(pub(crate) &'a [(Option<String>, MacroValue)]);

impl Args<'_> {
    pub(crate) fn get(&self, name: &str, at: usize) -> Option<&MacroValue> {
        let named = self.0.iter().find(|(k, _)| k.as_deref() == Some(name)).map(|(_, v)| v);
        let by_place = || self.0.get(at).filter(|(k, _)| k.is_none()).map(|(_, v)| v);
        named.or_else(by_place).filter(|v| !matches!(v, MacroValue::Empty))
    }

    pub(crate) fn text(&self, name: &str, at: usize) -> Option<String> {
        self.get(name, at).map(MacroValue::as_string)
    }

    pub(crate) fn int(&self, name: &str, at: usize) -> Option<i64> {
        self.get(name, at).map(MacroValue::as_i64)
    }

    /// A measurement. The interpreter gives one with a unit as whole WP units; a whole number below
    /// 12 is taken for inches without a unit, as decimals are.
    pub(crate) fn wpu(&self, name: &str, at: usize) -> Option<i32> {
        self.get(name, at).map(|v| match v {
            MacroValue::Int(n) if !(-11..=11).contains(n) => (*n).clamp(-MOST_WPU, MOST_WPU) as i32,
            v => Wpu::from_inches(v.as_f64().clamp(-1000.0, 1000.0)).0,
        })
    }

    /// One of WP's enumerated values: its number, or the name in `names`, which are in the order
    /// of the numbers.
    pub(crate) fn choice(&self, name: &str, at: usize, names: &[&str]) -> Option<usize> {
        let value = self.get(name, at)?;
        if let MacroValue::Int(n) = value {
            return usize::try_from(*n).ok();
        }
        let word = value.as_string().trim_end_matches('!').to_ascii_lowercase();
        names.iter().position(|n| *n == word)
    }

    /// Whether the second of two enumerated values was given.
    pub(crate) fn flag(&self, name: &str, at: usize, names: [&str; 2]) -> Option<bool> {
        let on = self.choice(name, at, &names);
        on.map(|n| n != 0).or_else(|| self.get(name, at).map(MacroValue::as_bool))
    }

    fn is_on(&self) -> bool {
        self.flag("state", 0, ["off", "on"]).unwrap_or(true)
    }

    fn rgb(&self, at: usize) -> Option<[u8; 3]> {
        let part = |name: &str, i: usize| self.int(name, i).map(|n| n.clamp(0, 255) as u8);
        Some([part("red", at)?, part("green", at + 1)?, part("blue", at + 2)?])
    }
}

/// Larger than any length on a page.
const MOST_WPU: i64 = 1_200_000;

/// What commands between a Create or Begin command and its End work on.
#[derive(Debug, Clone)]
pub(crate) enum Draft {
    /// `TextBorderCreate`: 0 page, 1 paragraph.
    Border(usize, BorderFill),
    /// `DropCapBegin`, with the name of a font and the styles of border and fill.
    DropCap(DropCap, Option<String>, BorderFill),
}

/// WP's names for its own border styles in macros, by their numbers.
const BORDER_NAMES: [&str; 13] = [
    "spacingonly", "singleborder", "doubleborder", "dashedborder", "dottedborder", "thickborder",
    "extrathickborder", "thinthickborder", "thickthinborder", "thicktopbottomborder", "buttonborder",
    "columnborderbetween", "columnborderall",
];

/// A border style: its number, WP's name for the number, or the name in the list.
fn border_style(args: &Args, name: &str, at: usize) -> Option<&'static BorderStyle> {
    match args.get(name, at)? {
        MacroValue::Int(n) => BorderStyle::by_macro_number(*n),
        v => {
            let word = v.as_string();
            let plain = word.trim_end_matches('!').to_ascii_lowercase();
            match BORDER_NAMES.iter().position(|n| *n == plain) {
                Some(n) => BorderStyle::by_macro_number(n as i64),
                None => BorderStyle::by_name(&word),
            }
        }
    }
}

fn fill_style(args: &Args, name: &str, at: usize) -> Option<&'static FillStyle> {
    match args.get(name, at)? {
        MacroValue::Int(n) => FillStyle::by_macro_number(*n),
        v => {
            let word = v.as_string();
            let plain = word.trim_end_matches('!').to_ascii_lowercase();
            match plain.strip_prefix("fill") {
                Some("button") => FillStyle::by_macro_number(10),
                Some(percent) => percent.parse::<i64>().ok().and_then(|p| FillStyle::by_macro_number(p / 10 - 1)),
                None => FillStyle::by_name(&word),
            }
        }
    }
}

/// Run a command between `TextBorderCreate` or `DropCapBegin` and its End. `None` for others.
fn run_draft(
    draft: &mut Option<Draft>,
    command: &str,
    args: &Args,
    host: &mut dyn MacroHost,
    attribute: fn(&MacroValue) -> Option<Attribute>,
) -> Option<()> {
    let shaded = |prefix: &str, at: usize| {
        let part = |name: &str, i: usize| args.int(&format!("{prefix}{name}"), at + i).map(|n| n.clamp(0, 255) as u8);
        Some([part("red", 1)?, part("green", 2)?, part("blue", 3)?, part("shade", 4).unwrap_or(100).min(100)])
    };
    match (draft.as_mut()?, command) {
        (Draft::Border(_, choice), "bordercolor") => choice.border_color = shaded("", 0),
        (Draft::Border(_, choice), "fillcolors") => {
            let own = choice.fill.map(FillStyle::colors).unwrap_or_default();
            let given = [shaded("fore", 0).unwrap_or(own[0]), shaded("back", 5).unwrap_or(own[1])];
            choice.fill_colors = Some(given).filter(|c| *c != own);
        }
        (Draft::Border(_, choice), "bordersetspacing") => {
            // With Automatic Spacing WP forgets what was set before.
            let automatic = args.flag("state", 0, ["no", "yes"]).unwrap_or(true);
            choice.spacing = if automatic { Default::default() } else { crate::border_styles::BorderSpacing { automatic: Some(false), ..choice.spacing } };
        }
        (Draft::Border(_, choice), "borderinsidespacing" | "borderoutsidespacing") => {
            let inside = command == "borderinsidespacing";
            // WP puts the four values into its places for left, right, top and bottom as they come,
            // although it calls those of the inside bottom, left, right and top.
            let names = if inside { ["bottom", "left", "right", "top"] } else { ["left", "right", "top", "bottom"] };
            let values = [0, 1, 2, 3].map(|i| args.wpu(names[i], i).unwrap_or(0).clamp(0, 0xFFFF) as u16);
            *(if inside { &mut choice.spacing.inside } else { &mut choice.spacing.outside }) = Some(values);
        }
        (Draft::Border(_, choice), "textborderstyle") => choice.border = border_style(args, "style", 0),
        (Draft::Border(_, choice), "textborderfillstyle") => choice.fill = fill_style(args, "fillname", 0),
        (Draft::Border(..), "textborderend") => {
            let Some(Draft::Border(kind, choice)) = draft.take() else { return None };
            if args.flag("state", 0, ["cancel", "save"]) == Some(false) {
                return Some(());
            }
            // With a selection WP frames the paragraphs in it alone, as its dialog does. A page
            // border goes on from this page also then.
            let anchor = host.selection_anchor();
            let doc = host.document_mut();
            if kind == 0 {
                let start = doc.hard_page_start();
                doc.set_page_border(&choice, start, false);
            } else if let Some(anchor) = anchor.filter(|a| *a != doc.cursor() && (choice.border.is_some() || choice.fill.is_some())) {
                let lo = anchor.min(doc.cursor());
                let lo = doc.set_border_of_block(&choice, lo, anchor.max(doc.cursor()));
                host.set_selection_anchor(Some(lo));
            } else {
                doc.set_paragraph_border(&choice, anchor.is_some());
            }
        }
        (Draft::DropCap(cap, font, looks), command) => match command {
            "dropcapcharacters" => cap.characters = args.int("number", 0)?.clamp(0, 255) as u8,
            "dropcapcharactersize" => cap.lines = args.int("size", 0)?.clamp(1, 99) as u8,
            "dropcapverticaladjustment" => cap.text_down = args.int("adjustment", 0)?.clamp(0, 99) as u8,
            "dropcaphorizontaladjustment" => {
                cap.set_margin_percent(args.int("adjustment", 0)?.clamp(0, 100) as u8);
            }
            "dropcapnowrap" => cap.no_wrap = args.flag("state", 0, ["no", "yes"])?,
            "dropcapincludedescender" => cap.allow_descender = args.flag("state", 0, ["no", "yes"])?,
            "dropcapincludediacritic" => cap.allow_diacritic = args.flag("state", 0, ["no", "yes"])?,
            "dropcapborderstyle" => looks.border = border_style(args, "borderstylename", 0),
            "dropcapfillstyle" => looks.fill = fill_style(args, "fillstylename", 0),
            "font" => *font = args.text("name", 0),
            "textcolor" => cap.color = args.rgb(0).map(|rgb| (rgb, 100)),
            "attributeappearanceon" | "attributeappearanceoff" => {
                for attribute in args.0.iter().filter_map(|(_, v)| attribute(v)) {
                    cap.set_attribute(attribute, command.ends_with("on"));
                }
            }
            "dropcapend" => {
                let Some(Draft::DropCap(mut cap, font, looks)) = draft.take() else { return None };
                if args.flag("state", 0, ["cancel", "save"]) == Some(false) {
                    return Some(());
                }
                let doc = host.document_mut();
                if let Some(font) = font {
                    cap.font_pid = doc.font_packet_for(&font);
                }
                cap.set_looks(doc, &looks);
                doc.set_drop_cap(Some(&cap));
            }
            _ => return None,
        },
        _ => return None,
    }
    Some(())
}

/// Take over what a command for notes says, without the `Footnote` or `Endnote` of its name.
fn read_note_options(command: &str, args: &Args, o: &mut NoteOptions) {
    let numbering = |o: &mut NoteOptions, characters: &str| {
        let Some(n) = args.choice("numberingmethod", 0, &METHOD_NAMES) else { return };
        let chosen = match PageNumberMethod::from_wpd_code(n as u8).filter(|_| n < 5) {
            Some(method) => Some(method.into()),
            None => NoteNumbering::characters(args.text(characters, 1).unwrap_or_default().chars()),
        };
        o.numbering = chosen.unwrap_or(o.numbering);
    };
    match command {
        "options" => {
            numbering(o, "characters");
            o.space_wpu = args.wpu("betweenspacing", 2).unwrap_or(o.space_wpu);
            o.keep_together_wpu = args.wpu("minimumheight", 3).unwrap_or(o.keep_together_wpu);
            o.restart_each_page = args.flag("restart", 4, ["off", "on"]).unwrap_or(o.restart_each_page);
            o.continued_message = args.flag("printcontinued", 5, ["no", "yes"]).unwrap_or(o.continued_message);
            // WP's recorder writes BottomOfPage! for notes below the text, and WP plays it so.
            let below = args.flag("footnoteposition", 6, ["aftertext", "bottomofpage"]);
            o.below_text = below.unwrap_or(o.below_text);
        }
        "numbermethod" => numbering(o, "character"),
        "minimum" => {
            let wpu = args.wpu("width", 0).or_else(|| args.wpu("size", 0));
            o.keep_together_wpu = wpu.unwrap_or(o.keep_together_wpu);
        }
        "position" => {
            o.below_text = args.flag("position", 0, ["bottomofpage", "aftertext"]).unwrap_or(o.below_text);
        }
        "restarteachpage" => o.restart_each_page = args.flag("state", 0, ["no", "yes"]).unwrap_or(false),
        "continuedmessage" => o.continued_message = args.flag("state", 0, ["no", "yes"]).unwrap_or(false),
        "spacebetween" => o.space_wpu = args.wpu("space", 0).unwrap_or(o.space_wpu),
        "sspacebetween" => o.space_wpu = args.wpu("width", 0).unwrap_or(o.space_wpu),
        "separatorline" => {
            let s = &mut o.separator;
            s.style = match args.get("style", 0) {
                Some(MacroValue::Int(n)) => line_styles::by_number(*n),
                Some(v) => {
                    let word = v.as_string();
                    (0..12).filter_map(line_styles::by_number).find(|n| line_styles::macro_name(n).eq_ignore_ascii_case(&word))
                        .or_else(|| line_styles::by_name(&word))
                }
                None => s.style,
            };
            s.above_wpu = args.wpu("spaceaboveline", 1).unwrap_or(s.above_wpu);
            s.below_wpu = args.wpu("spacebelowline", 2).unwrap_or(s.below_wpu);
            s.width_wpu = args.wpu("width", 4).unwrap_or(s.width_wpu);
            let at = args.wpu("position", 5).unwrap_or(0).clamp(0, 0xFFFF) as u16;
            let places = ["left", "full", "center", "right", "setposition"];
            if let Some(n) = args.choice("alignment", 3, &places) {
                s.place = SeparatorPlace::from_code(n.min(4) as u8, at);
            }
        }
        _ => {}
    }
}

const METHOD_NAMES: [&str; 6] =
    ["numbers", "lowerletters", "upperletters", "lowerroman", "upperroman", "characters"];

const METHODS: [&str; 5] = ["numbers", "lowerletters", "upperletters", "lowerroman", "upperroman"];

fn method(args: &Args, name: &str) -> Option<PageNumberMethod> {
    args.choice(name, 0, &METHODS).and_then(|n| PageNumberMethod::from_wpd_code(n as u8))
}

/// Macros give font sizes in WP units (200 for 12 points) or as points with a `p`.
fn size_50pt(units: i64) -> u16 {
    (units.clamp(1, 10_000) * 3) as u16
}

fn line_numbering(args: &Args, doc: &mut Document, attribute: fn(&MacroValue) -> Option<Attribute>) {
    let old = doc.line_numbering_at_cursor().unwrap_or_default();
    let mut new = LineNumbering { on: args.is_on(), ..old };
    let set = |to: &mut bool, name: &str, at: usize, names: [&str; 2]| {
        if let Some(v) = args.flag(name, at, names) {
            *to = v;
        }
    };
    set(&mut new.restart_each_page, "restartatnewpage", 1, ["dontrestartnumberseachpage", "restartnumberseachpage"]);
    set(&mut new.count_blank_lines, "countblanklines", 2, ["dontcountblanklines", "countblanklines"]);
    set(&mut new.all_columns, "numbercolumns", 3, ["dontnumberallnewspapercolumns", "numberallnewspapercolumns"]);
    // The names say the opposite of what WP writes for them; the numbers and WP's own recordings
    // are followed here.
    set(
        &mut new.from_margin,
        "positionrelativetoleftedge",
        4,
        ["posnumberfromleftedgeofpaper", "posnumberfromleftmargin"],
    );
    if let Some(wpu) = args.wpu("position", 5) {
        new.position_wpu = wpu.clamp(0, 0xFFFF) as u16;
    }
    if let Some(n) = args.int("firstprintingnumber", 6) {
        new.first = n.clamp(1, 0xFFFF) as u16;
    }
    if let Some(n) = args.int("numberinterval", 7) {
        new.interval = n.clamp(1, 0xFF) as u8;
    }
    match args.flag("default", 8, ["usedefaultvalues", "dontusedefaultvalues"]) {
        Some(true) => {
            let face_pid = args.text("fontface", 9).map_or(0, |f| doc.font_packet_for(&f));
            let attributes = args.0.iter().skip(15).filter_map(|(_, v)| attribute(v));
            new.font = Some(LineNumberFont {
                face_pid,
                size_50pt: args.int("fontsize", 10).map_or(600, size_50pt),
                attributes: attributes.fold(0, |bits, a| bits | 1 << a.to_wpd_code()),
                rgb: args.rgb(11).unwrap_or_default(),
                shade_pct: args.int("shading", 14).unwrap_or(100).clamp(0, 100) as u8,
            });
        }
        Some(false) => new.font = None,
        None => {}
    }
    doc.set_line_numbering(&new);
}

/// Run `command` (in lower case) if it is one of the commands of this module.
pub(crate) fn run(
    draft: &mut Option<Draft>,
    command: &str,
    args: &[(Option<String>, MacroValue)],
    host: &mut dyn MacroHost,
    attribute: fn(&MacroValue) -> Option<Attribute>,
) -> bool {
    let args = Args(args);
    if run_draft(draft, command, &args, host, attribute).is_some() {
        return true;
    }
    let selection = host.selection_anchor();
    let doc = host.document_mut();
    match command {
        "textbordercreate" | "textborderedit" => {
            let create = command == "textbordercreate";
            let (at, name) = if create { (2, "borderfunction") } else { (0, "bordertype") };
            let kind = args.choice(name, at, &["pageborder", "paragraphborder", "columnborder"]);
            let kind = kind.or_else(|| args.choice(name, at, &["page", "paragraph", "column"])).unwrap_or(1);
            if kind > 1 {
                return false;
            }
            let choice = match (create, kind) {
                (true, _) => BorderFill {
                    border: border_style(&args, "style", 0),
                    fill: fill_style(&args, "fillname", 1),
                    ..BorderFill::default()
                },
                (false, 0) => doc.page_border_at_cursor(),
                (false, _) => doc.paragraph_border_at_cursor(),
            };
            *draft = Some(Draft::Border(kind, choice));
        }
        "dropcapbegin" => {
            let cap = doc.drop_cap_at_cursor().map(|(_, cap)| cap).unwrap_or_default();
            let looks = BorderFill::of_pids(doc, [cap.border_pid, cap.fill_pid], None);
            *draft = Some(Draft::DropCap(cap, None, looks));
        }
        "hiddentext" | "fonthiddentoggle" => {
            let cursor = doc.cursor();
            let (from, to) = selection.map_or((cursor, cursor), |a| (a.min(cursor), a.max(cursor)));
            let wanted = if command == "hiddentext" { args.is_on() } else { doc.hidden_text_at(from).is_none() };
            if wanted != doc.hidden_text_at(from).is_some() {
                let code = crate::codes::RawVariableFunction::hidden_text_code(wanted);
                if from == to {
                    doc.insert_token(crate::codes::Token::RawVariable(code));
                } else {
                    doc.set_hidden_text(from, to, wanted);
                }
            }
        }
        "hiddentextshowall" => doc.show_hidden_text(args.is_on()),
        "showhiddentext" => doc.show_hidden_text(!doc.shows_hidden_text()),
        "overstrikecreate" => doc.insert_overstrike(&args.text("ovrstrkstrg", 0).unwrap_or_default()),
        "overstrikeedit" => {
            if let Some(at) = doc.overstrike_from(doc.cursor(), true) {
                doc.replace_overstrike(at, &args.text("ovrstrkstrg", 0).unwrap_or_default());
            }
        }
        "printercommand" => {
            if let Some(text) = args.text("command", 1) {
                let command = match args.flag("flag", 0, ["file", "command"]) {
                    Some(false) => PrinterCommand::File(text),
                    _ => PrinterCommand::Text(text),
                };
                doc.insert_printer_command(&command);
            }
        }
        "printerpause" => doc.insert_printer_command(&PrinterCommand::Pause),
        "kerning" => doc.set_kerning(args.is_on()),
        "kerningspacing" => {
            let wpu = args.wpu("kerningspacingvalue", 0).unwrap_or(0);
            let kind = if wpu < 0 { AdvanceKind::Left } else { AdvanceKind::Right };
            if wpu != 0 {
                doc.insert_advance(kind, wpu.abs());
            }
        }
        "wordletterspacing" => {
            let old = doc.letter_word_spacing_at_cursor();
            let percent = |name: &str, at: usize, old: u16| match args.get(name, at) {
                Some(MacroValue::Int(n)) => (*n).clamp(0, 999) as u16,
                Some(v) if v.as_string().eq_ignore_ascii_case("normal") => 0,
                Some(v) if v.as_string().eq_ignore_ascii_case("optimal") => 100,
                _ => old,
            };
            doc.set_letter_word_spacing(percent("characterwidth", 0, old.0), percent("spacewidth", 1, old.1));
        }
        "wordspacingjustificationlimits" => {
            let old = doc.justification_limits_at_cursor();
            let number = |name: &str, at: usize, old: u16| args.int(name, at).map_or(old, |n| n.clamp(0, 9999) as u16);
            doc.set_justification_limits(number("compression", 0, old.0), number("expansion", 1, old.1));
        }
        "leading" => doc.set_leading(args.wpu("adjustment", 0).unwrap_or(0).clamp(-9999, 9999) as i16),
        "baselineplacement" => doc.set_baseline_placement(args.is_on()),
        "docinitialfont" => {
            let (family, size) = doc.wpd_prefix().and_then(|p| p.initial_font()).unwrap_or_else(|| {
                (crate::layout::DEFAULT_FONT_FAMILY.into(), crate::layout::DEFAULT_FONT_SIZE_50PT)
            });
            // Sizes are in WP units, 200 for 12 points.
            let size = args.wpu("pointsize", 1).map_or(size, |w| (w.clamp(17, 20_000) * 3) as u32);
            doc.set_initial_font(&args.text("name", 0).unwrap_or(family), size.min(60_000) as u16);
        }
        "redlinemethod" => {
            let names = ["printerdependent", "leftmargin", "alternating", "rightmargin"];
            let method = match args.choice("redlinemethod", 0, &names) {
                Some(1) => RedlineMethod::MarkLeftMargin,
                Some(2) => RedlineMethod::MarkAlternatingMargins,
                Some(3) => RedlineMethod::MarkRightMargin,
                _ => RedlineMethod::PrinterDependent,
            };
            doc.set_redline_method(method, doc.redline_method().1);
        }
        "redlinecharacter" => {
            if let Some(c) = args.text("character", 0).and_then(|t| t.chars().next()) {
                doc.set_redline_method(doc.redline_method().0, c);
            }
        }
        "binding" | "doublesidedprint" => {
            let start = doc.hard_page_start();
            let mut new = doc.two_sided_at(start);
            if command == "binding" {
                let edges = ["leftedge", "rightedge", "topedge", "bottomedge"];
                new.edge = args.choice("edge", 0, &edges).unwrap_or(0).min(3) as u8;
                new.offset_wpu = args.wpu("offset", 1).unwrap_or(0).clamp(0, 0xFFFF) as u16;
            } else {
                new.duplex = match args.choice("flags", 0, &["none", "longedge", "shortedge"]) {
                    Some(1) => DuplexMode::LongEdge,
                    Some(2) => DuplexMode::ShortEdge,
                    _ => DuplexMode::Simplex,
                };
            }
            doc.set_two_sided(new, start);
        }
        "footnotenumberincrement" => doc.step_note_number(NoteKind::Footnote, true),
        "footnotenumberdecrement" => doc.step_note_number(NoteKind::Footnote, false),
        "endnotenumberincrement" => doc.step_note_number(NoteKind::Endnote, true),
        "endnotenumberdecrement" => doc.step_note_number(NoteKind::Endnote, false),
        "footnotenewnumber" | "endnotenewnumber" => {
            let (kind, name) = match command {
                "footnotenewnumber" => (NoteKind::Footnote, "footnotenumber"),
                _ => (NoteKind::Endnote, "endnotenumber"),
            };
            let number = args.text(name, 0).and_then(|t| t.trim().parse::<u16>().ok());
            if let Some(n) = number.filter(|n| *n > 0) {
                doc.set_note_number(kind, n);
            }
        }
        "footnoteoptions" | "footnoteminimum" | "footnotenumbermethod" | "footnoteposition"
        | "footnoterestarteachpage" | "footnoteseparatorline" | "footnotespacebetween" | "footnotecontinuedmessage"
        | "endnoteoptions" | "endnoteminimum" | "endnotenumbermethod" | "endnotesspacebetween" => {
            let kind = if command.starts_with("foot") { NoteKind::Footnote } else { NoteKind::Endnote };
            let mut options = doc.note_options_at_cursor(kind);
            read_note_options(&command[if kind == NoteKind::Footnote { 8 } else { 7 }..], &args, &mut options);
            let start = doc.hard_page_start();
            doc.set_note_options(kind, &options, start);
        }
        "linenumbering" => line_numbering(&args, doc, attribute),
        "linenumberingmethod" => {
            if let Some(m) = method(&args, "numberingmethod") {
                doc.set_line_number_method(m);
            }
        }
        "linenumberset" => {
            if let Some(n) = args.int("number", 0) {
                doc.set_line_number(n.clamp(1, 0xFFFF) as u16);
            }
        }
        _ => return false,
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::macro_engine::{execute_macro, HeadlessMacroHost, DEFAULT_MAX_MACRO_STEPS};

    fn played(source: &str) -> Document {
        let mut doc = Document::new();
        doc.insert_str("one\ntwo");
        let mut host = HeadlessMacroHost::new(&mut doc);
        execute_macro(source, &mut host, DEFAULT_MAX_MACRO_STEPS).unwrap();
        drop(host);
        doc
    }

    #[test]
    fn line_numbering_reads_wps_parameters() {
        let doc = played(
            "LineNumbering (State: On!; RestartAtNewPage: DontRestartNumbersEachPage!; CountBlankLines: \
             DontCountBlankLines!; NumberColumns: NumberAllNewspaperColumns!; PositionRelativeToLeftEdge: 1; \
             Position: 0.5\"; FirstPrintingNumber: 2; NumberInterval: 5; Default: UseDefaultValues!)\n\
             LineNumberingMethod (LowerRoman!)\nLineNumberSet (Number: 9)",
        );
        assert!(doc.reveal_codes_string().ends_with("[HRt][Ln Num: On][Ln Num Meth][Ln Num Set]two"));
        let got = doc.line_numbering_at_cursor().unwrap();
        let want = LineNumbering {
            on: true,
            restart_each_page: false,
            count_blank_lines: false,
            all_columns: true,
            from_margin: true,
            position_wpu: 600,
            first: 2,
            interval: 5,
            font: None,
        };
        assert_eq!(got, want);
        assert_eq!(doc.line_number_method_at_cursor(), PageNumberMethod::LowerRoman);
        let doc = played("LineNumbering (1; 1; 1; 0; 0; 0.6\"; 1; 1; DontUseDefaultValues!; \"Courier\"; 150; 255; 0; 0; 80; Bold!)\nLineNumbering (Off!)");
        let off = doc.line_numbering_at_cursor().unwrap();
        let font = off.font.unwrap();
        assert!(!off.on && font.has(Attribute::Bold) && font.face_pid != 0);
        assert_eq!((font.size_50pt, font.rgb, font.shade_pct), (450, [255, 0, 0], 80));
    }

    /// Commands WP recorded for its own dialogs.
    #[test]
    fn borders_and_drop_caps_are_made_from_recorded_macros() {
        let doc = played(
            "TextBorderCreate (Style: \"Triple\"; FillName: Fill20!; BorderFunction: ParagraphBorder!)\n\
             FillColors (ForeRed: 255; ForeGreen: 0; ForeBlue: 0; ForeShade: 50; BackRed: 255; BackGreen: 255; \
             BackBlue: 0; BackShade: 100)\nTextBorderEnd (State: Save!)\n\
             TextBorderCreate (13; NoFill!; PageBorder!)\nTextBorderEnd (Save!)\n\
             TextBorderCreate (SingleBorder!; NoFill!; PageBorder!)\nTextBorderEnd (Cancel!)",
        );
        let paragraph = doc.paragraph_border_at_cursor();
        assert_eq!(paragraph.border.map(|b| b.name), Some("Triple"));
        assert_eq!(paragraph.fill.map(|f| f.name), Some("20% Fill"));
        assert_eq!(paragraph.fill_colors, Some([[255, 0, 0, 50], [255, 255, 0, 100]]));
        assert_eq!(doc.page_border_at_cursor().border.map(|b| b.name), Some("Heavy"));
        let doc = played(
            "DropCapBegin ()\nDropCapHorizontalAdjustment (Adjustment: 50)\nDropCapVerticalAdjustment (Adjustment: 1)\n\
             DropCapCharacterSize (Size: 4)\nDropCapEnd (State: Save!)\nDropCapBegin ()\n\
             DropCapCharacters (Number: 3)\nDropCapNoWrap (State: Yes!)\nFont (Name: \"Helve-WP\"; Family: 4367)\n\
             AttributeAppearanceOn ({Attrib: Bold!})\nTextColor (Red: 255; Green: 0; Blue: 0)\n\
             DropCapBorderStyle (BorderStyleName: \"Shadow\")\nDropCapFillStyle (FillStyleName: Fill20!)\n\
             DropCapEnd (State: Save!)",
        );
        let (_, cap) = doc.drop_cap_at_cursor().unwrap();
        assert_eq!((cap.characters, cap.lines, cap.text_down, cap.margin_percent()), (3, 4, 1, 50));
        assert!(cap.no_wrap && cap.font_pid != 0 && cap.attributes == 0x1000);
        assert_eq!(cap.color, Some(([255, 0, 0], 100)));
        let looks = BorderFill::of_pids(&doc, [cap.border_pid, cap.fill_pid], None);
        assert_eq!(looks.border.map(|b| b.name), Some("Shadow"));
        assert_eq!(doc.reveal_codes_string().matches("Dropcap").count(), 1);
    }

    #[test]
    fn typesetting_and_hidden_text_commands_write_their_codes() {
        let mut doc = played(
            "Kerning (On!)\nWordLetterSpacing (120; Normal!)\nWordSpacingJustificationLimits (50; 300)\n\
             Leading (0.1\")\nBaselinePlacement (On!)\nOverstrikeCreate (\"a/\")\nPosCharPrevious ()\n\
             OverstrikeEdit (\"o-\")\nPrinterCommand (Command!; \"<27>E\")\nKerningSpacing (-0.05\")\n\
             HiddenTextShowAll (On!)\nHiddenText (On!)\nType (\"x\")\nHiddenText (Off!)",
        );
        assert!(doc.baseline_placement() && doc.shows_hidden_text());
        let codes = doc.reveal_codes_string();
        // `PosCharPrevious` stops behind "two", in front of the codes there, as in live WP 8.1.
        let want = "[Leading Adj]two[Ptr Cmnd][Adv Left:60][Hidden On]x[Hidden Off][Kern][Wrd/Ltr Spacing][Just Lim][Ovrstk]";
        assert!(codes.ends_with(want), "{codes}");
        doc.set_cursor(doc.tokens().len());
        assert_eq!(doc.letter_word_spacing_at_cursor(), (120, 0));
    }
    /// The commands WP recorded for its Footnote Options, Two-Sided Printing and other dialogs.
    #[test]
    fn note_options_and_document_settings_are_played() {
        let doc = played(
            "FootnoteOptions (NumberingMethod: LowerLetters!; Characters: \"\"; BetweenSpacing: 0.3\"; \
             MinimumHeight: 0.7\"; Restart: On!; PrintContinued: Yes!; FootnotePosition: BottomOfPage!)\n\
             FootnoteSeparatorLine (Style: \"Triple\"; SpaceAboveLine: 0.1\"; SpaceBelowLine: 0.3\"; \
             Alignment: SetPosition!; Width: 2.0\"; Position: 3.0\")\nFootnoteNumberIncrement ()\n\
             EndnoteOptions (UpperRoman!; \"\"; 0.25\"; 1.0\")\nBinding (TopEdge!; 0.25\")\n\
             DoubleSidedPrint (Flags: ShortEdge!)\nRedlineMethod (Alternating!)\nRedlineCharacter (\"*\")\n\
             DocInitialFont (\"Helve-WP\"; 280)",
        );
        let notes = doc.note_options_at_cursor(NoteKind::Footnote);
        assert!(notes.below_text && notes.restart_each_page && notes.continued_message);
        assert_eq!((notes.space_wpu, notes.keep_together_wpu), (360, 840));
        assert_eq!((notes.separator.style, notes.separator.place), (Some("Triple"), SeparatorPlace::At(3600)));
        assert_eq!(doc.note_options_at_cursor(NoteKind::Endnote).keep_together_wpu, 1200);
        let sides = doc.two_sided_at(doc.hard_page_start());
        assert_eq!((sides.edge, sides.offset_wpu, sides.duplex), (2, 300, DuplexMode::ShortEdge));
        assert_eq!(doc.redline_method(), (RedlineMethod::MarkAlternatingMargins, '*'));
        assert_eq!(doc.wpd_prefix().and_then(|p| p.initial_font()), Some(("Helve-WP".into(), 840)));
    }
}
