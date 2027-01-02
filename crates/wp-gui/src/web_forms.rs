//! The commands WP has for a page of the Web only: Format > Monospaced, Custom HTML, Title and Text/Background
//! Colors, and View > View in Web Browser (docs/re/39-editing-selections.md, section 15).

use crate::border_forms::swatch;
use crate::dialogs::show_error_dialog;
use crate::format_forms::Form;
use crate::state::AppState;
use fltk::prelude::*;
use std::cell::RefCell;
use std::rc::Rc;
use wp_core::web_page::WebColors;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WebAction {
    Monospaced,
    CustomHtml,
    Title,
    Colors,
    Browser,
}

/// WP's Title dialog: the title of the page, or its first heading, and the address links start from.
fn title(now: &(Option<String>, String)) -> Option<(Option<String>, String)> {
    let form = Form::new("HTML Document Properties", 300, 190);
    form.frame(6, 18, 288, 84, "Title");
    let rows = [(14, 22, "Custom Title:"), (14, 74, "First Heading")];
    let which = form.radios(&rows, usize::from(now.0.is_none()));
    let mut own = form.text(20, 48, 264, "", now.0.as_deref().unwrap_or_default());
    {
        // Typing a title chooses it.
        let which = which.clone();
        own.set_trigger(fltk::enums::CallbackTrigger::Changed);
        own.set_callback(move |_| which.choose(0));
    }
    form.frame(6, 118, 288, 40, "Advanced");
    let base = form.text(84, 126, 200, "Base URL:", &now.1);
    form.run(168).then(|| {
        let title = own.value();
        (Some(title).filter(|t| which.chosen() == 0 && !t.trim().is_empty()), base.value().trim().to_string())
    })
}

/// WP's Text/Background Colors.
fn colors(now: &WebColors) -> Option<WebColors> {
    let form = Form::new("Text/Background Colors", 272, 260);
    let button = |y: i32, label: &str, rgb: [u8; 3]| {
        form.note(14, y, 190, 18, label);
        let mut b = form.color_button(238, y, "");
        b.set_tooltip(label.trim_end_matches(':'));
        swatch(b, [rgb[0], rgb[1], rgb[2], 100], Rc::default())
    };
    form.frame(6, 18, 260, 34, "Text Color");
    let text = button(26, "Regular Text:", now.text);
    form.frame(6, 68, 260, 90, "Hypertext Color");
    let link = button(76, "Hypertext Link:", now.link);
    let visited = button(102, "Visited Hypertext Link:", now.visited);
    let active = button(128, "Active Hypertext Link:", now.active);
    form.frame(6, 174, 260, 34, "Background Color");
    let background = button(182, "Background Color:", now.background);
    form.run(218).then(|| {
        let rgb = |c: &Rc<std::cell::Cell<[u8; 4]>>| {
            let [r, g, b, _] = c.get();
            [r, g, b]
        };
        WebColors { text: rgb(&text), link: rgb(&link), visited: rgb(&visited), active: rgb(&active), background: rgb(&background) }
    })
}

pub fn run(action: WebAction, state: &Rc<RefCell<AppState>>) -> bool {
    match action {
        WebAction::Monospaced | WebAction::CustomHtml => {
            let mut st = state.borrow_mut();
            let (lo, hi) = st.normalized_selection().unwrap_or_else(|| (st.document().cursor(), st.document().cursor()));
            let html = action == WebAction::CustomHtml;
            st.apply_m1_edit(if html { "Custom HTML" } else { "Monospaced" }, |doc, sel| {
                *sel = None;
                doc.set_web_style(html, lo, hi);
            });
        }
        WebAction::Title => {
            let now = state.borrow().document().web_title();
            let Some((own, base)) = title(&now).filter(|new| *new != now) else { return false };
            state.borrow_mut().apply_m1_edit("Title", |doc, _| doc.set_web_title(own.as_deref(), &base));
        }
        WebAction::Colors => {
            let Some(now) = state.borrow().document().web_colors() else { return false };
            let Some(new) = colors(&now).filter(|new| *new != now) else { return false };
            state.borrow_mut().apply_m1_edit("Text/Background Colors", |doc, _| doc.set_web_colors(&new));
        }
        WebAction::Browser => {
            if let Err(e) = show_in_browser(state) {
                show_error_dialog(&format!("The page could not be shown: {e}"));
            }
        }
    }
    true
}

/// The document as a page in a directory nobody else can read, in the browser of the desktop.
fn show_in_browser(state: &Rc<RefCell<AppState>>) -> Result<(), String> {
    let page = crate::file_actions::private_directory()?.join("page.html");
    wp_core::macro_files::publish_html(state.borrow().document(), &page, None)?;
    let address = format!("file://{}{}", if cfg!(windows) { "/" } else { "" }, page.display().to_string().replace('\\', "/"));
    crate::help::open_in_browser(&address).map_err(|e| e.to_string())
}
