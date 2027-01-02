//! Dialogs that a macro makes: `XDialogDefine`, the `XDialogAdd...` commands, `XDialogDisplay` and
//! `GetString`. The commands are those of WP 8.1's macro language; what they give back was read
//! from macros played in the live program (docs/re/40-tools-menu.md).

use crate::macro_engine::MacroValue;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// What a control is.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ControlKind {
    Text,
    Edit { lines: bool },
    Check,
    Radio,
    /// A frame with a title; controls can be placed inside it.
    Group,
    List,
    /// A list behind a button (`true`), or one whose text can be typed too.
    Choice { only: bool },
    Counter { low: i64, high: i64, step: i64 },
    FileName,
    Line,
    Push { default: bool },
}

/// One control, its place counted from the corner of the dialog in WP's dialog units.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Control {
    /// The name or number the macro gave it.
    pub name: String,
    pub kind: ControlKind,
    /// Left, top, width, height. A width or height of 0 was not given.
    pub place: [i32; 4],
    /// The text that is shown on or beside it.
    pub text: String,
    pub items: Vec<String>,
    /// Value of its variable: text, a number, or `1` and `0` for a box that is checked or not.
    pub value: String,
    /// Longest text; 0 without a limit.
    pub limit: usize,
}

/// A dialog and what a person has done with it.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct MacroDialog {
    pub name: String,
    pub title: String,
    pub size: [i32; 2],
    /// WP's own OK and Cancel below the controls.
    pub ok: bool,
    pub cancel: bool,
    pub controls: Vec<Control>,
    /// The control that gets the keyboard first.
    pub first: String,
}

/// The answer of a person, prepared for a macro that nobody watches: the button, and the values of
/// controls by their names. What is not named stays as the macro has set it.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct DialogAnswer {
    #[serde(default)]
    pub button: String,
    #[serde(default)]
    pub values: BTreeMap<String, String>,
}

/// The value of `MacroDialogResult` for OK, and for Cancel and the closing of the window.
pub const OK: &str = "1";
pub const CANCEL: &str = "2";

impl MacroDialog {
    /// Fill in a prepared answer. Returns the name of the button.
    pub fn apply(&mut self, answer: &DialogAnswer) -> String {
        for (name, value) in &answer.values {
            let radio = self.controls.iter().position(|c| c.name.eq_ignore_ascii_case(name));
            let Some(at) = radio else { continue };
            if self.controls[at].kind == ControlKind::Radio && value != "0" {
                self.choose_radio(at);
            } else {
                self.controls[at].value = value.clone();
            }
        }
        match &answer.button.to_ascii_lowercase()[..] {
            "" | "ok" if self.ok || !self.has(&answer.button) => OK.into(),
            "cancel" if !self.has("cancel") => CANCEL.into(),
            _ => answer.button.clone(),
        }
    }

    fn has(&self, name: &str) -> bool {
        self.controls.iter().any(|c| c.name.eq_ignore_ascii_case(name))
    }

    /// Radio buttons that stand in the same group with no other control between belong together.
    pub fn radio_group(&self, at: usize) -> std::ops::Range<usize> {
        let same = |i: &usize| self.controls[*i].kind == ControlKind::Radio;
        let from = (0..at).rev().take_while(same).last().unwrap_or(at);
        let to = (at..self.controls.len()).take_while(same).last().unwrap_or(at);
        from..to + 1
    }

    pub fn choose_radio(&mut self, at: usize) {
        for i in self.radio_group(at) {
            self.controls[i].value = if i == at { "1" } else { "0" }.into();
        }
    }
}

/// A variable, or with a key an element of an array.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Target {
    pub name: String,
    pub key: Option<String>,
}

/// A dialog while the macro builds it.
#[derive(Debug, Clone, Default)]
pub(crate) struct Draft {
    pub dialog: MacroDialog,
    /// The place and the variable of each control.
    targets: Vec<Option<Target>>,
    /// Corners of the groups, by their names.
    groups: BTreeMap<String, [i32; 2]>,
}

/// The arguments of a command: their values, and the variables that stand there.
pub(crate) struct Given<'a> {
    pub variables: Vec<Option<Target>>,
    pub values: &'a [(Option<String>, MacroValue)],
}

impl Given<'_> {
    fn at(&self, names: &[&str], pos: usize) -> Option<usize> {
        let named = self.values.iter().position(|(n, _)| n.as_deref().is_some_and(|n| names.contains(&n)));
        named.or_else(|| (pos < self.values.len() && self.values[pos].0.is_none()).then_some(pos))
    }

    fn value(&self, names: &[&str], pos: usize) -> Option<&MacroValue> {
        self.at(names, pos).map(|i| &self.values[i].1).filter(|v| !matches!(v, MacroValue::Empty))
    }

    pub fn text(&self, names: &[&str], pos: usize) -> String {
        self.value(names, pos).map(MacroValue::as_string).unwrap_or_default()
    }

    fn number(&self, names: &[&str], pos: usize) -> i64 {
        self.value(names, pos).map_or(0, MacroValue::as_i64)
    }

    /// The variable in this place, whose value may be empty.
    pub fn target(&self, names: &[&str], pos: usize) -> Option<Target> {
        self.variables.get(self.at(names, pos)?)?.clone()
    }

    /// Styles as a number, or as WP's words with `|` between them.
    fn style(&self, pos: usize, words: &[(&str, i64)]) -> i64 {
        match self.value(&["style"], pos) {
            Some(v @ (MacroValue::Enum(_) | MacroValue::Str(_))) => {
                let text = v.as_string().to_ascii_lowercase();
                let known = text.split(['|', '+']).filter_map(|w| words.iter().find(|x| x.0 == w.trim().trim_end_matches('!')));
                known.map(|x| x.1).sum()
            }
            Some(v) => v.as_i64(),
            None => 0,
        }
    }
}

impl Draft {
    /// `XDialogDefine (Dialog; Left; Top; Width; Height; Style; Caption)`.
    pub fn define(given: &Given) -> Self {
        let style = given.style(5, &[("ok", 1), ("cancel", 2), ("modeless", 8), ("percent", 16), ("sizeable", 128), ("enter2hrtn", 512)]);
        let size = [3, 4].map(|i| given.number(&[["width", "height"][i - 3]], i).clamp(0, 2000) as i32);
        Self {
            dialog: MacroDialog {
                name: given.text(&["dialog"], 0),
                title: given.text(&["caption"], 6),
                size,
                ok: style & 1 != 0,
                cancel: style & 2 != 0,
                ..MacroDialog::default()
            },
            ..Self::default()
        }
    }

    /// Whether controls for `name` belong here: the dialog itself or one of its groups.
    pub fn is(&self, name: &str) -> bool {
        self.dialog.name.eq_ignore_ascii_case(name) || self.groups.contains_key(&name.to_ascii_lowercase())
    }

    /// One of the `XDialogAdd...` commands; `what` is the rest of its name. `false` if it is none.
    pub fn add(&mut self, what: &str, given: &Given) -> bool {
        let name = given.text(&["control"], 1);
        if what == "listitem" {
            if let Some(c) = self.dialog.controls.iter_mut().find(|c| c.name.eq_ignore_ascii_case(&name)) {
                c.items.push(given.text(&["item"], 2));
            }
            return true;
        }
        let corner = self.groups.get(&given.text(&["dialog"], 0).to_ascii_lowercase()).copied().unwrap_or([0, 0]);
        let number = |name: &str, at: usize| given.number(&[name], at).clamp(-2000, 2000) as i32;
        let (left, top) = (corner[0] + number("left", 2), corner[1] + number("top", 3));
        let mut place = [left, top, number("width", 4).max(0), number("height", 5).max(0)];
        let var = ["macrovar"];
        let (mut text, mut target, mut value, mut limit) = (String::new(), None, None, 0);
        let mut take = |at: usize| (target, value) = (given.target(&var, at), given.value(&var, at));
        let kind = match what {
            "text" => {
                text = given.text(&["text"], 7);
                ControlKind::Text
            }
            "editbox" => {
                take(7);
                limit = given.number(&["limittext"], 8).clamp(0, 100_000) as usize;
                let style = given.style(6, &[("wpchars", 32), ("multiline", 64), ("wordwrap", 1024)]);
                // The size is in letters and lines.
                place[2] *= 5;
                place[3] = if style & 64 != 0 { place[3] * 12 } else { 14 };
                ControlKind::Edit { lines: style & 64 != 0 }
            }
            "checkbox" | "radiobutton" => {
                text = given.text(&["text", "buttontext"], 6);
                take(7);
                if what == "checkbox" { ControlKind::Check } else { ControlKind::Radio }
            }
            "groupbox" => {
                text = given.text(&["title"], 6);
                self.groups.insert(name.to_ascii_lowercase(), [left, top]);
                ControlKind::Group
            }
            "listbox" => {
                take(7);
                place[3] *= 12;
                ControlKind::List
            }
            "combobox" => {
                take(7);
                limit = given.number(&["limittext"], 8).clamp(0, 100_000) as usize;
                place[2] *= 5;
                place[3] = 14;
                ControlKind::Choice { only: false }
            }
            "popupbutton" => {
                take(6);
                ControlKind::Choice { only: true }
            }
            "counter" => {
                take(7);
                let [low, high, step] = [("countmin", 8), ("countmax", 9), ("countstep", 10)].map(|(n, i)| given.number(&[n], i));
                ControlKind::Counter { low, high: high.max(low), step: step.max(1) }
            }
            "filenamebox" => {
                take(7);
                place[2] = 130;
                ControlKind::FileName
            }
            "hline" => ControlKind::Line,
            "pushbutton" => {
                text = given.text(&["buttontext"], 7);
                let style = given.style(6, &[("defaultbttn", 1), ("nondefaultbttn", 0)]);
                ControlKind::Push { default: style & 1 != 0 }
            }
            _ => return false,
        };
        let value = value.map(MacroValue::as_string).unwrap_or_default();
        let value = match kind {
            ControlKind::Check | ControlKind::Radio => if value.parse::<i64>().unwrap_or(0) > 0 { "1" } else { "0" }.to_string(),
            _ => value,
        };
        self.dialog.controls.push(Control { name, kind, place, text, items: Vec::new(), value, limit });
        self.targets.push(target);
        true
    }

    /// The variables and their values after the dialog was closed with a button. A number that was
    /// counted is a number; all else is text, as in WP.
    pub fn results(&self) -> Vec<(Target, MacroValue)> {
        let value = |c: &Control| match c.kind {
            ControlKind::Check | ControlKind::Radio | ControlKind::Counter { .. } => {
                c.value.trim().parse().map_or_else(|_| MacroValue::Str(c.value.clone()), MacroValue::Int)
            }
            _ => MacroValue::Str(c.value.clone()),
        };
        self.dialog.controls.iter().zip(&self.targets).filter_map(|(c, t)| Some((t.clone()?, value(c)))).collect()
    }
}
