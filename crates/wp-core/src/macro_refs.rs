//! WP 8.1's macro commands for Tools > Reference, Define Outline and master documents, with the
//! names, parameters and enumerations of WP's own macro language (`docs/re/40-tools-menu.md`).

use crate::codes::{CrossRefKind, DefToc, TocPageFormat, Token};
use crate::document::Document;
use crate::macro_engine::{MacroHost, MacroValue};
use crate::macro_format::Args;
use crate::outline::OutlineStylePacket;
use crate::reference_tools::{page_format_from_names, StoredDefinition};
use crate::refs::{DefinitionOptions, RefDefinition};

const MODES: [&str; 5] = ["defnone", "deffollows", "defparentheses", "defflushright", "defleader"];
const BOXES: [&str; 5] = ["figurebox", "tablebox", "textbox", "userbox", "equationbox"];

/// What commands between `OutlineStyleEditBegin` and `OutlineStyleEditEnd` change.
#[derive(Debug, Clone)]
pub(crate) struct OutlineDraft {
    pid: Option<u16>,
    templates: [String; 8],
    name: String,
    description: String,
    numbers_only: bool,
    styles: [u16; 8],
}

fn mode(args: &Args, name: &str, at: usize) -> Option<TocPageFormat> {
    if args.get(name, at).is_some_and(|v| v.as_string().to_ascii_lowercase().starts_with("deffollowspar")) {
        return Some(TocPageFormat::FollowsEntryParens);
    }
    TocPageFormat::from_u8(args.choice(name, at, &MODES)? as u8)
}

/// A style: the name of one of the document, or WP's name for one of its own.
fn style_name(value: &MacroValue) -> String {
    let word = value.as_string();
    let plain = word.trim_end_matches('!').to_ascii_lowercase();
    let Some(base) = plain.strip_suffix("style").filter(|_| word.ends_with('!') || matches!(value, MacroValue::Enum(_))) else {
        return word;
    };
    let level = base.chars().last().and_then(|c| c.to_digit(10));
    match (base, level) {
        ("list", _) => "List".into(),
        ("toa", _) => "TableOfAuth".into(),
        (b, Some(n)) if b.starts_with("toc") => format!("TableOfCont{n}"),
        (b, Some(n)) if b.starts_with("index") => format!("Index{n}"),
        (b, Some(n)) if b.starts_with("heading") => format!("Heading {n}"),
        (b, Some(n)) if b.starts_with("level") => format!("Level {n}"),
        _ => String::new(),
    }
}

fn page_format(args: &Args, names: [&str; 2], at: usize) -> Option<String> {
    let text = args.text(names[0], at).or_else(|| args.text(names[1], at))?;
    Some(page_format_from_names(&text)).filter(|t| !t.is_empty())
}

fn captions(args: &Args, name: &str, at: usize) -> Option<u8> {
    args.choice(name, at, &BOXES).filter(|n| *n < 5).map(|n| 0x81 + n as u8)
}

/// The stored list or section `name`, or a new one.
fn definition(doc: &Document, name: &str, authorities: bool) -> StoredDefinition {
    let found = doc.named_definitions().into_iter().find(|d| {
        matches!(d.definition, RefDefinition::Toa(_)) == authorities && d.name().eq_ignore_ascii_case(name.trim())
    });
    found.unwrap_or_else(|| {
        let mut new = if authorities { StoredDefinition::new_section() } else { StoredDefinition::new_list() };
        match &mut new.definition {
            RefDefinition::List(d) => d.name = name.trim().to_string(),
            RefDefinition::Toa(d) => d.section = name.trim().to_string(),
            _ => {}
        }
        new
    })
}

fn store(doc: &mut Document, d: &StoredDefinition) {
    let old = Some(d.pid).filter(|p| *p != 0);
    doc.change_definition(old, &d.definition, &d.options);
}

/// Run `ToCDefine`, whose list holds a style and a mode for each level.
pub(crate) fn define_contents(args: &[(Option<String>, MacroValue)], levels: &[MacroValue], host: &mut dyn MacroHost) {
    let args = Args(args);
    let mut def = DefToc { num_levels: 0, ..DefToc::default() };
    let mut options = DefinitionOptions { page_format: page_format(&args, ["numberingformat", "format"], 1), ..Default::default() };
    for pair in levels.chunks(2).take(5) {
        let mode = pair.get(1).map(|v| [(None, v.clone())]);
        let format = mode.as_ref().and_then(|m| self::mode(&Args(m), "numbering", 0));
        def.formats[usize::from(def.num_levels)] = format.unwrap_or(TocPageFormat::FlushRightDotLeader);
        def.num_levels += 1;
        options.styles.push(style_name(&pair[0]));
    }
    def.num_levels = def.num_levels.max(1);
    def.wrap_last_level = args.flag("wraplastlevel", 0, ["no", "yes"]).unwrap_or(false);
    host.document_mut().insert_definition_with(&RefDefinition::Toc(def), &options);
}

/// Run `name` if it is one of these commands.
pub(crate) fn run(
    draft: &mut Option<OutlineDraft>,
    name: &str,
    args: &[(Option<String>, MacroValue)],
    host: &mut dyn MacroHost,
) -> bool {
    let args = Args(args);
    let text = |name: &str, at: usize| args.text(name, at).unwrap_or_default();
    if matches!(name, "masterdocexpand" | "masterdoccondense") {
        let dir = host.doc_path().and_then(|p| std::path::Path::new(p).parent()).map(std::path::Path::to_path_buf).unwrap_or_default();
        let one = vec![text("filename", 0)];
        let only = (!one[0].is_empty()).then_some(&one[..]);
        let doc = host.document_mut();
        let done = match name {
            "masterdocexpand" => crate::generate::expand_subdocuments(doc, &dir, only),
            _ => {
                let save_subdocs = args.choice("action", 1, &["skipsub", "", "savesub"]) == Some(2);
                let options = crate::generate::CondenseOptions { save_subdocs, ..Default::default() };
                crate::generate::condense_subdocuments(doc, &dir, options, only)
            }
        };
        match done {
            Ok(report) => {
                let left = if name == "masterdocexpand" { &report.missing_paths } else { &report.problems };
                left.iter().for_each(|p| host.log_message(&format!("{name}: {p}")));
            }
            Err(e) => host.log_message(&format!("{name}: {e}")),
        }
        return true;
    }
    let doc = host.document_mut();
    match name {
        "indexdefinition" => {
            let def = RefDefinition::Index {
                format: mode(&args, "nummode", 2).unwrap_or(TocPageFormat::FlushRightDotLeader),
                combine: args.flag("pgcombine", 3, ["nocombine", "combine"]).unwrap_or(true),
            };
            let options = DefinitionOptions {
                styles: vec![
                    args.get("heading", 0).map(style_name).unwrap_or_default(),
                    args.get("subheading", 1).map(style_name).unwrap_or_default(),
                ],
                concordance: text("concordance", 4),
                page_format: page_format(&args, ["page numberformat", "pagenumberformat"], 5),
                captions: None,
            };
            doc.insert_definition_with(&def, &options);
        }
        "listdefinition" | "toadefinition" | "toadefinitioncreate" => {
            let toa = name != "listdefinition";
            let mut d = definition(doc, &if toa { text("sectionname", 0) } else { text("listname", 0) }, toa);
            if let Some(style) = args.get("style", 1) {
                d.options.styles = vec![style_name(style)];
            }
            let new_mode = mode(&args, "numbering", 2);
            match &mut d.definition {
                RefDefinition::List(l) => {
                    l.format = new_mode.unwrap_or(l.format);
                    d.options.captions = captions(&args, "counter", 3).or(d.options.captions);
                }
                RefDefinition::Toa(t) => {
                    t.format = new_mode.unwrap_or(t.format);
                    t.underlining_allowed =
                        args.flag("underline", 3, ["notoaunderline", "toaunderline"]).unwrap_or(t.underlining_allowed);
                    t.combine = args.flag("pagecombine", 4, ["nocombine", "combine"]).unwrap_or(t.combine);
                }
                _ => {}
            }
            let at = if toa { 5 } else { 4 };
            d.options.page_format = page_format(&args, ["numberingformat", "format"], at).or(d.options.page_format);
            if name == "toadefinitioncreate" {
                store(doc, &d);
            } else {
                doc.insert_definition_with(&d.definition, &d.options);
            }
        }
        "listdefinitioncreate" => {
            let d = definition(doc, &text("listname", 0), false);
            store(doc, &d);
        }
        "listdefinitionmode" | "listdefinitionstyle" | "listdefinitioneditbox" | "listdefinitionrename"
        | "toadefinitionmode" | "toadefinitionstyle" | "toadefinitioncombine" | "toadefinitionunderline"
        | "toadefinitionrename" => {
            let toa = name.starts_with("toa");
            let key = ["listname", "sectionname", "section", "oldname", "name"].into_iter().find_map(|k| args.text(k, 99));
            let mut d = definition(doc, &key.unwrap_or_else(|| text("", 0)), toa);
            let value = |name: &str| mode(&args, name, 1);
            match &mut d.definition {
                _ if name.ends_with("style") => {
                    d.options.styles = args.get("style", 1).map(style_name).into_iter().collect();
                }
                _ if name.ends_with("editbox") => d.options.captions = captions(&args, "boxname", 1),
                RefDefinition::List(l) => match name {
                    "listdefinitionmode" => l.format = value("numbering").unwrap_or(l.format),
                    _ => l.name = text("newname", 1),
                },
                RefDefinition::Toa(t) => match name {
                    "toadefinitionmode" => t.format = value("numbering").unwrap_or(t.format),
                    "toadefinitioncombine" => {
                        t.combine = args.flag("combine", 1, ["nocombine", "combine"]).unwrap_or(t.combine);
                    }
                    "toadefinitionunderline" => {
                        t.underlining_allowed =
                            args.flag("action", 1, ["notoaunderline", "toaunderline"]).unwrap_or(t.underlining_allowed);
                    }
                    _ => t.section = text("newname", 1),
                },
                _ => {}
            }
            store(doc, &d);
        }
        "listdefinitiondelete" | "toadefinitiondelete" => {
            let toa = name.starts_with("toa");
            let d = definition(doc, &if toa { text("sectionname", 0) } else { text("listname", 0) }, toa);
            if !doc.delete_definition(&d.definition) {
                host.log_message(&format!("{name}: {} is used in the text and stays", d.name()));
            }
        }
        "listdefinitionretrieve" | "toadefinitionretrieve" => {
            let path = text("filename", 0);
            match std::fs::read(&path).ok().and_then(|b| Document::from_wpd_bytes(&b).ok()) {
                Some(from) => drop(doc.retrieve_definitions(&from, name.starts_with("toa"))),
                None => host.log_message(&format!("{name}: {path} cannot be read")),
            }
        }
        "toamark" => {
            let (short, section) = (text("shortform", 0), text("sectionname", 1));
            let cursor = doc.cursor();
            let Some(anchor) = host.selection_anchor() else { return true };
            let doc = host.document_mut();
            let marked: Vec<Token> =
                doc.tokens().iter_range(anchor.min(cursor)..anchor.max(cursor)).filter(|t| t.to_plain_text().is_some() || matches!(t, Token::AttrOn(_) | Token::AttrOff(_))).cloned().collect();
            doc.set_cursor(anchor.min(cursor));
            doc.insert_toa_full(&section, &short, &marked);
            host.set_selection_anchor(None);
        }
        "toaeditshortform" | "toaeditsection" => {
            let (old, new) = (text("oldname", 0), text("newname", 1));
            for form in doc.full_forms() {
                let (short, section) = match name {
                    "toaeditsection" if form.section.eq_ignore_ascii_case(&old) => (&form.short_form, &new),
                    "toaeditshortform" if form.short_form.eq_ignore_ascii_case(&old) => (&new, &form.section),
                    _ => continue,
                };
                doc.rename_full_form(form.at, short, section);
            }
        }
        "crossrefmarkreference" => {
            const KINDS: [&str; 9] = [
                "refpage", "refsecondarypage", "refchapter", "refvolume", "refparagraph", "reffootnote", "refendnote",
                "refbox", "refcounter",
            ];
            const COUNTERS: [&str; 6] =
                ["none", "figurecounter", "tableboxcounter", "textboxcounter", "userboxcounter", "equationcounter"];
            let counter = || match args.choice("countername", 2, &COUNTERS) {
                Some(n) if n > 0 => format!("System Counter {n}"),
                Some(_) => String::new(),
                None => text("countername", 2),
            };
            let kind = match args.choice("reftype", 1, &KINDS).unwrap_or(0) {
                0 => CrossRefKind::Page,
                1 => CrossRefKind::SecondaryPage,
                2 => CrossRefKind::Chapter,
                3 => CrossRefKind::Volume,
                4 => CrossRefKind::ParagraphNumber,
                5 => CrossRefKind::FootnoteNumber,
                6 => CrossRefKind::EndnoteNumber,
                7 => CrossRefKind::Box(String::new()),
                _ => CrossRefKind::Counter(counter()),
            };
            doc.insert_cross_ref(&kind, &text("targetname", 0));
        }
        // These only change a list in WP's bars.
        "markcrossref" | "markcrossrefupdatelist" | "marktoaupdatelist" => {}
        "subdocinclude" => doc.insert_subdoc_link(&text("documentname", 0)),
        _ if name.starts_with("outline") => return outline(draft, name, &args, host),
        _ => return false,
    }
    true
}

fn outline(draft: &mut Option<OutlineDraft>, name: &str, args: &Args, host: &mut dyn MacroHost) -> bool {
    let doc = host.document_mut();
    let text = |name: &str, at: usize| args.text(name, at).unwrap_or_default();
    // WP's own definitions have names of their own in macros.
    let wanted = || {
        let given = text("style", 0);
        match given.trim_end_matches('!').to_ascii_lowercase().as_str() {
            "paragraphoutlnstyle" => "Paragraph".into(),
            "outlinestyle" => "Outline".into(),
            "legaloutlnstyle" => "Legal".into(),
            "legal_2outlnstyle" => "Legal 2".into(),
            "bulletsoutlnstyle" => "Bullets".into(),
            "headingsoutlnstyle" => "Headings".into(),
            "numbersoutlnstyle" => "Numbers".to_string(),
            _ => given,
        }
    };
    let found = |doc: &Document, name: &str| {
        doc.outline_definitions().into_iter().find(|(_, d)| d.name.eq_ignore_ascii_case(name.trim()))
    };
    match name {
        "outlinestylecreate" => {
            let name = wanted();
            if found(doc, &name).is_none() {
                let standard = OutlineStylePacket::from_preset(Default::default(), &name).templates;
                doc.store_outline_definition(&OutlineStylePacket::custom(&name, "", &standard, true), None);
            }
        }
        "outlinestyleeditbegin" => {
            let old = found(doc, &wanted());
            let preset = crate::outline::OutlinePreset::from_name(&wanted()).unwrap_or_default();
            let (pid, def) = match old {
                Some((pid, def)) => (Some(pid), def),
                None => (None, OutlineStylePacket { name: wanted(), ..OutlineStylePacket::of_wp(preset) }),
            };
            *draft = Some(OutlineDraft {
                pid,
                numbers_only: !def.uses_level_styles() && !def.is_system(),
                templates: def.templates,
                name: def.name,
                description: def.description,
                styles: def.styles,
            });
        }
        "outlinestyleeditend" => {
            let Some(d) = draft.take().filter(|_| args.flag("state", 0, ["cancel", "save"]).unwrap_or(true)) else { return true };
            let mut def = OutlineStylePacket::custom(&d.name, &d.description, &d.templates, !d.numbers_only);
            def.styles = d.styles;
            doc.store_outline_definition(&def, d.pid);
        }
        "outlinestylenumberformat" | "outlinestyledescription" | "outlinestylerename" | "outlinestylenumbersonly" | "outlinestylelevel" => {
            let Some(d) = draft.as_mut() else { return true };
            let level = args.int("level", 0).unwrap_or(1).clamp(1, 8) as usize - 1;
            match name {
                "outlinestylenumberformat" => d.templates[level] = text("format", 1),
                "outlinestyledescription" => d.description = text("description", 0),
                "outlinestylerename" => d.name = text("name", 0),
                "outlinestylenumbersonly" => d.numbers_only = args.flag("state", 0, ["no", "yes"]).unwrap_or(true),
                _ => {
                    let style = args.get("style", 1).map(style_name).unwrap_or_default();
                    let known = doc.styles().into_iter().find(|s| s.name.eq_ignore_ascii_case(&style));
                    d.styles[level] = known.filter(|s| s.system_id.is_none()).map_or(0, |s| s.pid);
                }
            }
        }
        "outlinebeginnew" | "outlinestyleselect" => {
            let style = wanted();
            let pid = match found(doc, &style) {
                Some((pid, _)) => pid,
                None => {
                    let preset = crate::outline::OutlinePreset::from_name(&style).unwrap_or_default();
                    doc.store_outline_definition(&OutlineStylePacket::of_wp(preset), None)
                }
            };
            // An item that is there stays; the new outline starts behind it.
            if doc.outline_item_level().is_some() {
                doc.insert_token(Token::HardReturn);
            }
            // Text that is there keeps its place: the code goes to the start of the paragraph.
            let behind = doc.tokens().len() - doc.cursor();
            if name == "outlinestyleselect" {
                let start = doc.line_token_bounds(doc.cursor()).0;
                doc.set_cursor(start);
            }
            doc.begin_outline(pid, true);
            if name == "outlinestyleselect" {
                doc.set_cursor(doc.tokens().len() - behind);
            }
            // The paragraph becomes the first item.
            if name == "outlinebeginnew" {
                doc.insert_outline_item(1, false, "");
            }
        }
        "outlinefamilydemote" | "outlineparagraphdemote" => drop(doc.demote_outline_at_cursor()),
        "outlinefamilypromote" | "outlineparagraphpromote" => drop(doc.promote_outline_at_cursor()),
        "outlinechangetobodytext" => drop(doc.outline_item_to_text()),
        "outlinestyledelete" => {
            if let Some((pid, _)) = found(doc, &wanted()) {
                doc.delete_outline_definition(pid);
            }
        }
        "outlinestylecopy" => {
            if let Some((_, mut def)) = found(doc, &wanted()) {
                def.name = text("newname", 3);
                def = OutlineStylePacket { styles: def.styles, ..OutlineStylePacket::custom(&def.name, &def.description, &def.templates, def.uses_level_styles()) };
                doc.store_outline_definition(&def, None);
            }
        }
        "outlinestyleretrieve" => {
            let path = text("filename", 0);
            match std::fs::read(&path).ok().and_then(|b| Document::from_wpd_bytes(&b).ok()) {
                Some(from) => drop(doc.retrieve_outline_definitions(&from)),
                None => host.log_message(&format!("{name}: {path} cannot be read")),
            }
        }
        _ => return false,
    }
    true
}
