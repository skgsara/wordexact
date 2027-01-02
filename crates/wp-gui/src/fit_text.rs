//! Room for the text of a dialog, whatever font the machine has.
//!
//! The dialogs are laid out for the narrow letters of WP 8.1's. The system's own font is wider on most
//! machines, so before a dialog is shown everything in it is moved apart as far as its longest text
//! needs: across by one factor, and up and down by another if the letters are higher.

use fltk::enums::Align;
use fltk::prelude::*;
use fltk::window::Window;

/// More than this would not fit on a screen; what is longer then is cut off.
const MOST: f64 = 1.9;

struct Item {
    widget: fltk::widget::Widget,
    place: (i32, i32, i32, i32),
    /// Right side of the group it is in.
    limit: i32,
    left: i32,
    /// It has no children that count.
    leaf: bool,
    /// Pages of a dialog lie over each other; each has a number.
    page: usize,
}

fn collect(group: &impl GroupExt, page: usize, out: &mut Vec<Item>) {
    let (left, limit) = (group.x(), group.x() + group.w());
    let place = |w: &fltk::widget::Widget| (w.x(), w.y(), w.w(), w.h());
    let groups: Vec<_> = (0..group.children()).filter_map(|i| group.child(i)).filter(|w| w.as_group().is_some()).map(|w| place(&w)).collect();
    for i in 0..group.children() {
        let Some(w) = group.child(i) else { continue };
        let inner = w.as_group();
        // Lists, text windows and choices keep their own children in order.
        let whole = inner.is_none() || fltk::browser::Browser::from_dyn_widget(&w).is_some() || is_text(&w);
        let widget = unsafe { fltk::widget::Widget::from_widget_ptr(w.as_widget_ptr()) };
        out.push(Item { place: (w.x(), w.y(), w.w(), w.h()), widget, limit, left, leaf: whole, page });
        if let Some(g) = inner.filter(|_| !whole) {
            let pages = groups.iter().filter(|p| **p == (g.x(), g.y(), g.w(), g.h())).count();
            collect(&g, if pages > 1 { out.len() } else { page }, out);
        }
    }
}

fn is_text(w: &impl WidgetExt) -> bool {
    fltk::text::TextDisplay::from_dyn_widget(w).is_some() || fltk::browser::CheckBrowser::from_dyn_widget(w).is_some()
}

/// How much room the label of `item` has across, and how much it needs.
fn across(item: &Item, items: &[Item]) -> Option<(i32, i32)> {
    let w = &item.widget;
    let label = w.label();
    if label.is_empty() || label.starts_with('@') || !w.visible() {
        return None;
    }
    let (x, y, width, h) = item.place;
    let align = w.align();
    let needs = w.measure_label().0;
    let same_row = |o: &&Item| {
        let (_, oy, ow, oh) = o.place;
        let seen_together = o.page == item.page || o.page == 0 || item.page == 0;
        o.leaf && ow > 0 && seen_together && o.widget.visible() && oy < y + h && y < oy + oh && o.widget.as_widget_ptr() != w.as_widget_ptr()
    };
    let inside = align.contains(Align::Inside) || align == Align::Center;
    if !inside {
        if align.contains(Align::Top) {
            return Some((item.limit - x, needs));
        }
        if align.contains(Align::Left) {
            let before = items.iter().filter(same_row).map(|o| o.place.0 + o.place.2).filter(|r| *r <= x).max();
            return Some((x - before.unwrap_or(item.left).max(item.left), needs + 6));
        }
        return None;
    }
    if align.contains(Align::Wrap) {
        // Wider until the lines have room; what needs more than half as much again gets height.
        let fits = |tenths: &i32| wrapped_height(w, width * tenths / 20) <= h.max(w.label_size() + 2);
        return (20..=30).find(fits).map(|tenths| (20, tenths));
    }
    let is_box = fltk::button::CheckButton::from_dyn_widget(w).is_some() || fltk::button::RadioRoundButton::from_dyn_widget(w).is_some();
    let is_button = fltk::button::Button::from_dyn_widget(w).is_some() || fltk::menu::MenuButton::from_dyn_widget(w).is_some();
    if is_box || !is_button {
        let next = items.iter().filter(same_row).map(|o| o.place.0).filter(|l| *l > x + 8).min();
        let end = next.unwrap_or(item.limit).min(item.limit.max(x + width));
        return Some((end - x, needs + if is_box { h.min(22) + 2 } else { 2 }));
    }
    let arrow = if fltk::button::ReturnButton::from_dyn_widget(w).is_some() || fltk::menu::MenuButton::from_dyn_widget(w).is_some() { 20 } else { 6 };
    Some((width, needs + arrow))
}

/// Lines of a wrapped text at a width.
fn wrapped_height(w: &fltk::widget::Widget, width: i32) -> i32 {
    fltk::draw::set_font(w.label_font(), w.label_size());
    let (_, h) = fltk::draw::measure(&w.label().replace('@', ""), false);
    let line = fltk::draw::height().max(1);
    let mut rows = 0;
    for part in w.label().lines() {
        let mut room = 0;
        rows += 1;
        for word in part.split_whitespace() {
            let size = fltk::draw::width(word) as i32;
            let space = if room == 0 { 0 } else { fltk::draw::width(" ") as i32 };
            if room + space + size > width && room > 0 {
                rows += 1;
                room = size;
            } else {
                room += space + size;
            }
        }
    }
    (rows * line).max(h)
}

/// Move the parts of `win` apart so that no text is cut off.
pub fn make_room(win: &mut Window) {
    let mut items = Vec::new();
    collect(win, 0, &mut items);
    let mut k = 1.0f64;
    for item in &items {
        if let Some((room, needs)) = across(item, &items) {
            if needs > room {
                k = k.max(f64::from(needs) / f64::from(room.max(8)) + 0.001);
            }
        }
    }
    let k = k.min(MOST);
    // Wrapped text and the height of a line.
    let mut v = 1.0f64;
    for item in &items {
        let w = &item.widget;
        if w.label().is_empty() || w.label().starts_with('@') || !w.visible() {
            continue;
        }
        if w.align().contains(Align::Wrap) && w.align().contains(Align::Inside) {
            let needs = wrapped_height(w, (f64::from(item.place.2) * k) as i32);
            v = v.max(f64::from(needs) / f64::from(item.place.3.max(8)));
        } else if item.leaf && !w.align().contains(Align::Top) {
            v = v.max(f64::from(w.label_size() + 2) / f64::from(item.place.3.max(8)));
        }
    }
    let v = v.min(MOST);
    if k <= 1.0 && v <= 1.0 {
        return;
    }
    let by = |n: i32, f: f64| (f64::from(n) * f).round() as i32;
    let (w, h) = (by(win.w(), k), by(win.h(), v));
    // A group moves its children along when it is resized; they get their places afterwards.
    win.set_size(w, h);
    for item in &mut items {
        let (x, y, w, h) = item.place;
        item.widget.resize(by(x, k), by(y, v), by(x + w, k) - by(x, k), by(y + h, v) - by(y, v));
    }
}

/// Return on a check mark or a radio button answers the dialog. The group around them would take the key to
/// go to the next one.
fn return_answers(win: &Window) {
    use fltk::button::{CheckButton, RadioRoundButton, ReturnButton};
    let mut items = Vec::new();
    collect(win, 0, &mut items);
    let leaves = || items.iter().filter(|i| i.leaf).map(|i| &i.widget);
    let Some(answer) = leaves().find_map(|w| ReturnButton::from_dyn_widget(w).filter(|b| b.visible())) else { return };
    let press = move |event| {
        let enter = matches!(fltk::app::event_key(), fltk::enums::Key::Enter | fltk::enums::Key::KPEnter);
        let pressed = event == fltk::enums::Event::KeyDown && enter && answer.active_r();
        if pressed {
            answer.clone().do_callback();
        }
        pressed
    };
    for item in &items {
        // The field of a counter keeps the key, and the group it is in goes on to the next control.
        let Some(mut counter) = fltk::misc::Spinner::from_dyn_widget(&item.widget) else { continue };
        let field = counter.as_group().and_then(|g| g.child(0)).and_then(|f| fltk::input::Input::from_dyn_widget(&f));
        if let Some(mut field) = field {
            field.set_trigger(fltk::enums::CallbackTrigger::Changed | fltk::enums::CallbackTrigger::Release);
        }
        let press = press.clone();
        counter.handle(move |_, event| press(event));
    }
    for w in leaves() {
        let press = press.clone();
        if let Some(mut b) = CheckButton::from_dyn_widget(w) {
            b.handle(move |_, event| press(event));
        } else if let Some(mut b) = RadioRoundButton::from_dyn_widget(w) {
            b.handle(move |_, event| press(event));
        }
    }
}

/// Make room in a dialog and show it.
pub fn show(win: &mut Window) {
    make_room(win);
    return_answers(win);
    win.show();
}
