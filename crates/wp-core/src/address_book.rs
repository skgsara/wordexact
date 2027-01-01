//! Tools > Address Book: names and addresses for envelopes, labels and merges. WP 8.1 for Linux
//! has none of its own, it only starts a program of somebody else (docs/re/40-tools-menu.md), so
//! all of this is ours.
//!
//! The book is one JSON file that only its owner may read. Files of other programs come and go as
//! vCard (RFC 2426 and 6350) and as CSV.

use crate::atomic_file::atomic_write_private;
use crate::merge::{MergeDataSource, MergeRecord};
use crate::prefs::ConvertPrefs;
use serde::{Deserialize, Serialize};
use std::collections::HashSet;
use std::path::{Path, PathBuf};

const FORMAT: &str = "wordexact address book";
const VERSION: u32 = 1;
/// Larger files are no address books.
const MAX_BYTES: u64 = 64 * 1024 * 1024;

/// One person or organization.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Entry {
    /// Names the entry as long as the book exists.
    pub id: u64,
    pub first_name: String,
    pub last_name: String,
    pub organization: String,
    pub title: String,
    /// May have several lines.
    pub street: String,
    pub city: String,
    pub state: String,
    pub zip: String,
    pub country: String,
    pub phone: String,
    pub mobile: String,
    pub fax: String,
    pub email: String,
    pub notes: String,
    pub groups: Vec<String>,
    /// What a later version has added; it is kept.
    #[serde(flatten)]
    pub other: serde_json::Map<String, serde_json::Value>,
}

/// Names of the fields in the order of dialogs, CSV files and merges.
pub const FIELDS: [&str; 14] = [
    "First Name", "Last Name", "Organization", "Title", "Street", "City", "State", "ZIP", "Country", "Phone", "Mobile", "Fax",
    "E-mail", "Notes",
];

impl Entry {
    pub fn fields(&self) -> [&String; 14] {
        [
            &self.first_name, &self.last_name, &self.organization, &self.title, &self.street, &self.city, &self.state, &self.zip,
            &self.country, &self.phone, &self.mobile, &self.fax, &self.email, &self.notes,
        ]
    }

    pub fn fields_mut(&mut self) -> [&mut String; 14] {
        [
            &mut self.first_name, &mut self.last_name, &mut self.organization, &mut self.title, &mut self.street, &mut self.city,
            &mut self.state, &mut self.zip, &mut self.country, &mut self.phone, &mut self.mobile, &mut self.fax, &mut self.email,
            &mut self.notes,
        ]
    }

    pub fn is_empty(&self) -> bool {
        self.fields().iter().all(|f| f.trim().is_empty())
    }

    /// First and last name, or the organization.
    pub fn name(&self) -> String {
        let name = [self.first_name.trim(), self.last_name.trim()].into_iter().filter(|n| !n.is_empty()).collect::<Vec<_>>().join(" ");
        if name.is_empty() { self.organization.trim().to_string() } else { name }
    }

    /// The address as it stands on an envelope.
    pub fn address(&self) -> String {
        let person = [self.first_name.trim(), self.last_name.trim()].into_iter().filter(|n| !n.is_empty()).collect::<Vec<_>>().join(" ");
        let region = [self.state.trim(), self.zip.trim()].into_iter().filter(|n| !n.is_empty()).collect::<Vec<_>>().join(" ");
        let town = [self.city.trim(), &region].into_iter().filter(|n| !n.is_empty()).collect::<Vec<_>>().join(", ");
        let mut lines = vec![person, self.organization.trim().to_string()];
        lines.extend(self.street.lines().map(|l| l.trim().to_string()));
        lines.extend([town, self.country.trim().to_string()]);
        lines.retain(|l| !l.is_empty());
        lines.join("\n")
    }

    fn sort_key(&self) -> (String, String) {
        let last = if self.last_name.trim().is_empty() { self.name() } else { self.last_name.clone() };
        (last.to_lowercase(), self.first_name.to_lowercase())
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AddressBook {
    format: String,
    version: u32,
    /// The highest number an entry ever had. None is given twice: another window may still edit an
    /// entry that was deleted here.
    #[serde(default)]
    highest: u64,
    /// Groups, also those without anybody in them.
    #[serde(default)]
    pub groups: Vec<String>,
    #[serde(default)]
    pub entries: Vec<Entry>,
}

impl Default for AddressBook {
    fn default() -> Self {
        Self { format: FORMAT.into(), version: VERSION, highest: 0, groups: Vec::new(), entries: Vec::new() }
    }
}

impl AddressBook {
    /// The book in `path`; an empty one if there is no file.
    pub fn load(path: &Path) -> Result<Self, String> {
        let said = |e: &dyn std::fmt::Display| format!("{}: {e}", path.display());
        match std::fs::metadata(path) {
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Self::default()),
            Err(e) => return Err(said(&e)),
            Ok(m) if m.len() > MAX_BYTES => return Err(said(&"the file is too large for an address book")),
            Ok(_) => {}
        }
        let text = std::fs::read_to_string(path).map_err(|e| said(&e))?;
        let mut book: Self = serde_json::from_str(&text).map_err(|e| said(&e))?;
        if book.format != FORMAT {
            return Err(said(&"this is no address book of wordexact"));
        }
        if book.version > VERSION {
            return Err(said(&"this address book was written by a later version of wordexact"));
        }
        // A file changed by hand can have entries without a number, or two with the same.
        let mut seen = HashSet::from([0]);
        const MOST: u64 = 1 << 60;
        let mut next = book.entries.iter().map(|e| e.id).filter(|id| *id < MOST).max().unwrap_or(0).max(book.highest.min(MOST));
        for entry in &mut book.entries {
            if entry.id >= MOST || !seen.insert(entry.id) {
                next += 1;
                entry.id = next;
                seen.insert(next);
            }
        }
        book.highest = next;
        Ok(book)
    }

    /// Write the book in one step, readable by its owner only.
    fn save(&self, path: &Path) -> std::io::Result<()> {
        if let Some(folder) = path.parent().filter(|f| !f.as_os_str().is_empty() && !f.exists()) {
            std::fs::create_dir_all(folder)?;
            only_owner(folder, 0o700)?;
        }
        if path.exists() {
            only_owner(path, 0o600)?;
        }
        let mut text = serde_json::to_string_pretty(self)?;
        text.push('\n');
        atomic_write_private(path, text.as_bytes())
    }

    /// Change the book in `path`. It is read anew first, so that what another window or program
    /// has added in the meantime stays.
    pub fn update<T>(path: &Path, change: impl FnOnce(&mut Self) -> T) -> Result<(Self, T), String> {
        let mut book = Self::load(path)?;
        let out = change(&mut book);
        book.save(path).map_err(|e| format!("{}: {e}", path.display()))?;
        Ok((book, out))
    }

    /// Add an entry, or put it in the place of the one with its number. Returns the number.
    pub fn put(&mut self, mut entry: Entry) -> u64 {
        for group in &entry.groups {
            if !self.groups.contains(group) {
                self.groups.push(group.clone());
            }
        }
        if let Some(old) = self.entries.iter_mut().find(|e| entry.id != 0 && e.id == entry.id) {
            *old = entry;
            return old.id;
        }
        // An entry that somebody else has deleted meanwhile comes back under a new number.
        self.highest += 1;
        entry.id = self.highest;
        let id = entry.id;
        self.entries.push(entry);
        id
    }

    /// Add entries of another file. Those that are in the book already are left out.
    pub fn add_all(&mut self, entries: Vec<Entry>) -> usize {
        let fields = |e: &Entry| e.fields().map(|f| f.clone());
        let mut known: HashSet<[String; 14]> = self.entries.iter().map(fields).collect();
        let mut added = 0;
        for entry in entries {
            if !entry.is_empty() && known.insert(fields(&entry)) {
                self.put(Entry { id: 0, ..entry });
                added += 1;
            }
        }
        added
    }

    pub fn remove(&mut self, ids: &[u64]) {
        self.entries.retain(|e| !ids.contains(&e.id));
    }

    pub fn add_group(&mut self, name: &str) -> bool {
        let name = name.trim();
        let new = !name.is_empty() && !self.groups.iter().any(|g| g.eq_ignore_ascii_case(name));
        if new {
            self.groups.push(name.to_string());
        }
        new
    }

    /// Delete a group. Its people stay in the book.
    pub fn remove_group(&mut self, name: &str) {
        self.groups.retain(|g| g != name);
        self.entries.iter_mut().for_each(|e| e.groups.retain(|g| g != name));
    }

    /// Put entries into a group (`true`) or take them out.
    pub fn set_group(&mut self, ids: &[u64], group: &str, member: bool) {
        for entry in self.entries.iter_mut().filter(|e| ids.contains(&e.id)) {
            entry.groups.retain(|g| g != group);
            if member {
                entry.groups.push(group.to_string());
            }
        }
    }

    /// Entries of `group` (all of them without one) that have every word of `text` somewhere,
    /// sorted by name.
    pub fn search(&self, text: &str, group: Option<&str>) -> Vec<&Entry> {
        let words: Vec<String> = text.split_whitespace().map(str::to_lowercase).collect();
        let mut found: Vec<&Entry> = self
            .entries
            .iter()
            .filter(|e| group.is_none_or(|g| e.groups.iter().any(|x| x == g)))
            .filter(|e| {
                let all = e.fields().map(|f| f.to_lowercase()).join("\n");
                words.iter().all(|w| all.contains(w))
            })
            .collect();
        found.sort_by_cached_key(|e| e.sort_key());
        found
    }
}

#[cfg(unix)]
fn only_owner(path: &Path, mode: u32) -> std::io::Result<()> {
    use std::os::unix::fs::PermissionsExt;
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(mode))
}

/// On Windows a file in the folder of a user is closed to the others already.
#[cfg(not(unix))]
fn only_owner(_path: &Path, _mode: u32) -> std::io::Result<()> {
    Ok(())
}

/// The book in the folder of the person's settings.
pub fn book_in(settings: &Path) -> PathBuf {
    settings.join("addresses.json")
}

/// The records of a merge: a field for each of [`FIELDS`], and one with the whole address.
pub fn merge_data(entries: &[&Entry]) -> MergeDataSource {
    let record = |e: &&Entry| {
        let mut values: Vec<String> = e.fields().into_iter().cloned().collect();
        values.push(e.address());
        MergeRecord::from_strings(values)
    };
    MergeDataSource {
        field_names: FIELDS.iter().map(|f| f.to_string()).chain(["Address".to_string()]).collect(),
        records: entries.iter().map(record).collect(),
        prefix: None,
    }
}

// ---- CSV ----

/// A table with the names of [`FIELDS`] in its first row, and the groups.
pub fn to_csv(entries: &[&Entry]) -> String {
    let quoted = |t: &str| match t.contains(['"', ',', '\n', '\r']) || t.starts_with(' ') || t.ends_with(' ') {
        true => format!("\"{}\"", t.replace('"', "\"\"")),
        false => t.to_string(),
    };
    let row = |cells: Vec<String>| cells.iter().map(|c| quoted(c)).collect::<Vec<_>>().join(",") + "\r\n";
    let mut out = row(FIELDS.iter().map(|f| f.to_string()).chain(["Groups".into()]).collect());
    for e in entries {
        out += &row(e.fields().into_iter().cloned().chain([e.groups.join(";")]).collect());
    }
    out
}

/// Names other programs give to the columns, without spaces and signs.
const COLUMNS: [&[&str]; 14] = [
    &["firstname", "givenname", "first", "forename"],
    &["lastname", "familyname", "surname", "last"],
    &["organization", "organisation", "company", "organizationname", "organization1name"],
    &["title", "jobtitle", "position", "organizationtitle", "organization1title"],
    &["street", "address", "streetaddress", "homestreet", "businessstreet", "homeaddress", "workaddress", "address1street", "address1", "street1"],
    &["city", "town", "homecity", "businesscity", "workcity", "address1city"],
    &["state", "province", "region", "homestate", "businessstate", "workstate", "address1region", "county"],
    &["zip", "zipcode", "postalcode", "postcode", "homepostalcode", "businesspostalcode", "homezipcode", "workzipcode", "address1postalcode"],
    &["country", "homecountry", "businesscountry", "workcountry", "homecountryregion", "businesscountryregion", "address1country"],
    &["phone", "telephone", "homephone", "businessphone", "workphone", "phonenumber", "phone1value", "primaryphone"],
    &["mobile", "mobilephone", "mobilenumber", "cell", "cellphone"],
    &["fax", "faxnumber", "homefax", "businessfax"],
    &["email", "emailaddress", "primaryemail", "email1value", "mail"],
    &["notes", "note", "comments"],
];

/// People from a CSV or TSV file with names of fields in its first row.
pub fn from_csv(text: &str) -> Result<Vec<Entry>, String> {
    let text = text.strip_prefix('\u{FEFF}').unwrap_or(text);
    let head = text.lines().next().unwrap_or_default();
    // The sign that stands most often in the first row.
    let delimiter = [",", ";", "\t"].into_iter().max_by_key(|d| (head.matches(d).count(), *d == ",")).unwrap_or(",");
    let prefs = ConvertPrefs { field_delimiter: delimiter.into(), strip_chars: String::new(), ..ConvertPrefs::default() };
    let data = MergeDataSource::from_delimited_text(text, &prefs);
    let plain = |t: &str| t.chars().filter(|c| c.is_alphanumeric()).collect::<String>().to_lowercase();
    let columns: Vec<String> = data.field_names.iter().map(|f| plain(f)).collect();
    let places = COLUMNS.map(|names| -> Vec<usize> {
        names.iter().flat_map(|n| columns.iter().enumerate().filter(move |(_, c)| c == n).map(|(i, _)| i)).collect()
    });
    let full = columns.iter().position(|c| matches!(&c[..], "name" | "fullname" | "displayname"));
    let groups = columns.iter().position(|c| matches!(&c[..], "groups" | "categories" | "groupmembership" | "labels"));
    if places.iter().all(Vec::is_empty) && full.is_none() {
        return Err("The first line of the file must name the fields, such as Last Name, City and E-mail.".into());
    }
    let mut out = Vec::new();
    for record in &data.records {
        let mut entry = Entry::default();
        for (field, from) in entry.fields_mut().into_iter().zip(&places) {
            *field = from.iter().map(|i| record.field_text(*i).trim().to_string()).find(|t| !t.is_empty()).unwrap_or_default();
        }
        if let Some(name) = full.map(|i| record.field_text(i)).filter(|_| entry.first_name.is_empty() && entry.last_name.is_empty()) {
            (entry.first_name, entry.last_name) = split_name(&name);
        }
        if let Some(i) = groups {
            let text = record.field_text(i);
            // Our own files and those of most programs have a semicolon, and a comma belongs to a name.
            let sign = if text.contains(';') || columns[i] == "groups" { ';' } else { ',' };
            entry.groups = text.split(sign).map(|g| g.trim().to_string()).filter(|g| !g.is_empty()).collect();
        }
        if !entry.is_empty() {
            out.push(entry);
        }
    }
    Ok(out)
}

/// First and last name from "Ann Lee" or "Lee, Ann".
fn split_name(name: &str) -> (String, String) {
    let name = name.trim();
    if let Some((last, first)) = name.split_once(',') {
        return (first.trim().into(), last.trim().into());
    }
    match name.rsplit_once(char::is_whitespace) {
        Some((first, last)) => (first.trim().into(), last.into()),
        None => (String::new(), name.into()),
    }
}

// ---- vCard ----

/// vCard 3.0, which most programs read.
pub fn to_vcard(entries: &[&Entry]) -> String {
    let safe = |t: &str| t.trim().replace('\\', "\\\\").replace("\r\n", "\n").replace('\n', "\\n").replace(',', "\\,").replace(';', "\\;");
    let mut out = String::new();
    for e in entries {
        let mut line = |name: &str, value: String| {
            // No more than 75 bytes in a line; the next ones begin with a space.
            let whole = format!("{name}:{value}");
            let mut width = 0;
            for c in whole.chars() {
                if width + c.len_utf8() > 75 {
                    out.push_str("\r\n ");
                    width = 1;
                }
                out.push(c);
                width += c.len_utf8();
            }
            out.push_str("\r\n");
        };
        line("BEGIN", "VCARD".into());
        line("VERSION", "3.0".into());
        line("N", format!("{};{};;;", safe(&e.last_name), safe(&e.first_name)));
        line("FN", safe(&e.name()));
        let address = [&e.street, &e.city, &e.state, &e.zip, &e.country];
        if address.iter().any(|a| !a.trim().is_empty()) {
            line("ADR;TYPE=HOME", format!(";;{}", address.map(|a| safe(a)).join(";")));
        }
        for (name, value) in [
            ("ORG", &e.organization), ("TITLE", &e.title), ("TEL;TYPE=VOICE", &e.phone), ("TEL;TYPE=CELL", &e.mobile),
            ("TEL;TYPE=FAX", &e.fax), ("EMAIL", &e.email), ("NOTE", &e.notes),
        ] {
            if !value.trim().is_empty() {
                line(name, safe(value));
            }
        }
        if !e.groups.is_empty() {
            line("CATEGORIES", e.groups.iter().map(|g| safe(g)).collect::<Vec<_>>().join(","));
        }
        line("END", "VCARD".into());
    }
    out
}

/// The parts of a vCard value between `by`, without their escapes.
fn parts(value: &str, by: char) -> Vec<String> {
    let mut out = vec![String::new()];
    let mut escaped = false;
    for c in value.chars() {
        let last = out.len() - 1;
        match c {
            _ if escaped => {
                out[last].push(if matches!(c, 'n' | 'N') { '\n' } else { c });
                escaped = false;
            }
            '\\' => escaped = true,
            c if c == by => out.push(String::new()),
            c => out[last].push(c),
        }
    }
    out.iter().map(|p| p.trim().to_string()).collect()
}

/// Text of vCard 2.1 in `quoted-printable`.
fn unquote(text: &str) -> Vec<u8> {
    let bytes = text.as_bytes();
    let (mut out, mut i) = (Vec::new(), 0);
    while i < bytes.len() {
        let hex = bytes.get(i + 1..i + 3).filter(|_| bytes[i] == b'=').and_then(|h| u8::from_str_radix(std::str::from_utf8(h).ok()?, 16).ok());
        match hex {
            Some(b) => {
                out.push(b);
                i += 3;
            }
            None => {
                out.push(bytes[i]);
                i += 1;
            }
        }
    }
    out
}

/// People from a vCard file of version 2.1, 3.0 or 4.0.
pub fn from_vcard(text: &str) -> Result<Vec<Entry>, String> {
    let mut lines: Vec<String> = Vec::new();
    for raw in text.trim_start_matches('\u{FEFF}').replace("\r\n", "\n").split('\n') {
        let soft = lines.last().is_some_and(|l| l.ends_with('=') && l.split(':').next().unwrap_or_default().to_ascii_uppercase().contains("QUOTED-PRINTABLE"));
        match (lines.last_mut(), raw.strip_prefix([' ', '\t'])) {
            (Some(last), _) if soft => {
                last.pop();
                last.push_str(raw);
            }
            (Some(last), Some(more)) => last.push_str(more),
            _ => lines.push(raw.to_string()),
        }
    }
    let mut out = Vec::new();
    let mut card: Option<(Entry, String)> = None;
    for line in &lines {
        let Some((head, value)) = line.split_once(':') else { continue };
        let mut words = head.split(';');
        // "item1.TEL": the group of a property says nothing here.
        let name = words.next().unwrap_or_default().rsplit('.').next().unwrap_or_default().trim().to_ascii_uppercase();
        let kinds = words.collect::<Vec<_>>().join(";").to_ascii_uppercase();
        let decoded = if kinds.contains("QUOTED-PRINTABLE") {
            let bytes = unquote(value);
            match String::from_utf8(bytes) {
                Ok(text) => text,
                Err(e) => e.into_bytes().into_iter().map(char::from).collect(),
            }
        } else {
            value.to_string()
        };
        let value = &decoded[..];
        if name == "BEGIN" && value.trim().eq_ignore_ascii_case("VCARD") {
            card = Some(Default::default());
            continue;
        }
        if name == "END" && value.trim().eq_ignore_ascii_case("VCARD") {
            if let Some((mut entry, full)) = card.take() {
                if entry.first_name.is_empty() && entry.last_name.is_empty() && full != entry.organization {
                    (entry.first_name, entry.last_name) = split_name(&full);
                }
                if !entry.is_empty() {
                    out.push(entry);
                }
            }
            continue;
        }
        let Some((entry, full)) = card.as_mut() else { continue };
        let whole = || parts(value, '\0').remove(0);
        let first = |field: &mut String, new: String| {
            if field.is_empty() {
                *field = new;
            }
        };
        match &name[..] {
            "N" => {
                let p = parts(value, ';');
                let part = |i: usize| p.get(i).cloned().unwrap_or_default();
                entry.last_name = part(0);
                entry.first_name = [part(1), part(2)].into_iter().filter(|x| !x.is_empty()).collect::<Vec<_>>().join(" ");
            }
            "FN" => *full = whole(),
            "ORG" => first(&mut entry.organization, parts(value, ';').into_iter().filter(|x| !x.is_empty()).collect::<Vec<_>>().join(", ")),
            "TITLE" => first(&mut entry.title, whole()),
            "ADR" => {
                let p = parts(value, ';');
                let part = |i: usize| p.get(i).cloned().unwrap_or_default();
                if [&entry.street, &entry.city, &entry.state, &entry.zip, &entry.country].iter().all(|x| x.is_empty()) {
                    entry.street = [part(0), part(1), part(2)].into_iter().filter(|x| !x.is_empty()).collect::<Vec<_>>().join("\n");
                    (entry.city, entry.state, entry.zip, entry.country) = (part(3), part(4), part(5), part(6));
                }
            }
            "TEL" => {
                let number = whole();
                let number = number.strip_prefix("tel:").unwrap_or(&number).to_string();
                let field = match &kinds {
                    k if k.contains("FAX") => &mut entry.fax,
                    k if k.contains("CELL") => &mut entry.mobile,
                    _ => &mut entry.phone,
                };
                first(field, number);
            }
            "EMAIL" => first(&mut entry.email, whole()),
            "NOTE" => first(&mut entry.notes, whole()),
            "CATEGORIES" => entry.groups = parts(value, ',').into_iter().filter(|g| !g.is_empty()).collect(),
            _ => {}
        }
    }
    if out.is_empty() {
        return Err("The file holds no vCards.".into());
    }
    Ok(out)
}

/// People from a file of either kind.
pub fn import(path: &Path) -> Result<Vec<Entry>, String> {
    let said = |e: &dyn std::fmt::Display| format!("{}: {e}", path.display());
    if std::fs::metadata(path).map_err(|e| said(&e))?.len() > MAX_BYTES {
        return Err(said(&"the file is too large"));
    }
    let bytes = std::fs::read(path).map_err(|e| said(&e))?;
    let text = match String::from_utf8(bytes) {
        Ok(text) => text,
        // Older programs write one byte for a letter.
        Err(e) => e.into_bytes().into_iter().map(char::from).collect(),
    };
    let card = text.trim_start_matches('\u{FEFF}').trim_start().get(..11).is_some_and(|t| t.eq_ignore_ascii_case("BEGIN:VCARD"));
    if card { from_vcard(&text) } else { from_csv(&text) }.map_err(|e| said(&e))
}

/// Write entries for other programs: vCard for `.vcf`, else CSV. The file is the owner's alone.
pub fn export(path: &Path, entries: &[&Entry]) -> Result<(), String> {
    let card = path.extension().is_some_and(|e| e.eq_ignore_ascii_case("vcf") || e.eq_ignore_ascii_case("vcard"));
    let text = if card { to_vcard(entries) } else { to_csv(entries) };
    atomic_write_private(path, text.as_bytes()).map_err(|e| format!("{}: {e}", path.display()))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ann() -> Entry {
        Entry {
            first_name: "Ann Mary".into(),
            last_name: "O'Hara; Jr.".into(),
            organization: "Smith, Lee & Co.".into(),
            street: "1 \"High\" Street\nFloor 2".into(),
            city: "Zürich".into(),
            zip: "8001".into(),
            email: "ann@example.org".into(),
            notes: "a\\b, c\nd ".repeat(20).trim().into(),
            groups: vec!["Friends".into(), "Work, old".into()],
            ..Entry::default()
        }
    }

    #[test]
    fn a_book_is_kept_for_its_owner_only() {
        let dir = std::env::temp_dir().join(format!("wx_book_{}", std::process::id()));
        let path = book_in(&dir.join("settings"));
        let (book, id) = AddressBook::update(&path, |b| b.put(ann())).unwrap();
        assert_eq!((id, book.groups.len()), (1, 2));
        // Two windows: each change is made to what is in the file.
        let (_, second) = AddressBook::update(&path, |b| b.put(Entry { last_name: "Abel".into(), ..Entry::default() })).unwrap();
        let (book, _) = AddressBook::update(&path, |b| b.put(Entry { id: 1, last_name: "Young".into(), ..Entry::default() })).unwrap();
        assert_eq!(second, 2);
        assert_eq!(book.search("", None).iter().map(|e| e.name()).collect::<Vec<_>>(), ["Abel", "Young"]);
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = |p: &Path| std::fs::metadata(p).unwrap().permissions().mode() & 0o777;
            assert_eq!((mode(&path), mode(path.parent().unwrap())), (0o600, 0o700));
            std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o644)).unwrap();
            AddressBook::update(&path, |b| b.remove(&[2])).unwrap();
            assert_eq!(mode(&path), 0o600);
        }
        // A number is not given twice: a window that still edits a deleted entry must not write over
        // another one. A file changed by hand may have no numbers, or some twice.
        let (_, id) = AddressBook::update(&path, |b| b.put(Entry { last_name: "New".into(), ..Entry::default() })).unwrap();
        assert_eq!(id, 3);
        let text = r#"{"format":"wordexact address book","version":1,"entries":[{"last_name":"A"},{"last_name":"B"},{"id":5,"last_name":"C"},{"id":5},{"id":18446744073709551615}],"highest":18446744073709551615}"#;
        std::fs::write(&path, text).unwrap();
        let book = AddressBook::load(&path).unwrap();
        let ids: HashSet<u64> = book.entries.iter().map(|e| e.id).collect();
        assert!(ids.len() == 5 && !ids.contains(&0) && ids.contains(&5), "{ids:?}");
        AddressBook::update(&path, |b| b.put(Entry { last_name: "D".into(), ..Entry::default() })).unwrap();
        // A damaged or foreign file is never written over.
        std::fs::write(&path, "{\"format\":\"other\",\"version\":1}").unwrap();
        assert!(AddressBook::update(&path, |b| b.put(ann())).is_err());
        assert!(std::fs::read_to_string(&path).unwrap().contains("other"));
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn files_of_other_programs_come_and_go() {
        let bare = |mut e: Entry| {
            e.id = 0;
            e
        };
        let all = [ann(), Entry { organization: "ACME".into(), phone: "+1 2".into(), fax: "3".into(), mobile: "4".into(), ..Entry::default() }];
        let refs: Vec<&Entry> = all.iter().collect();
        let card = to_vcard(&refs);
        assert!(card.lines().all(|l| l.len() <= 75), "{card}");
        assert_eq!(from_vcard(&card).unwrap(), all);
        let back: Vec<Entry> = from_csv(&to_csv(&refs)).unwrap().into_iter().map(bare).collect();
        assert_eq!(back[1], all[1]);
        assert_eq!(back[0], all[0]);

        let other = "Name;E-mail Address;Home City\r\n\"Lee, Bob\";bob@example.org;Oslo\r\n;;\r\n";
        let got = from_csv(other).unwrap();
        assert_eq!((got.len(), &got[0].name()[..], &got[0].city[..]), (1, "Bob Lee", "Oslo"));
        assert!(from_csv("1,2,3\n4,5,6\n").is_err());

        let old = "BEGIN:VCARD\r\nVERSION:2.1\r\nN:M=\r\nFN;CHARSET=UTF-8;ENCODING=QUOTED-PRINTABLE:J=C3=B6rg M=\r\n=C3=BCller\r\nitem1.TEL;CELL:123\r\nADR;WORK:;;Weg 1;Ulm;;89073;Germany\r\nEND:VCARD\r\n";
        let got = from_vcard(&old.replace("N:M=\r\n", "")).unwrap();
        assert_eq!((&got[0].name()[..], &got[0].mobile[..], &got[0].address()[..]), ("Jörg Müller", "123", "Jörg Müller\nWeg 1\nUlm, 89073\nGermany"));
    }

    #[test]
    fn search_groups_and_merge() {
        let mut book = AddressBook::default();
        assert_eq!(book.add_all(vec![ann(), ann(), Entry::default(), Entry { last_name: "Berg".into(), city: "Oslo".into(), state: "NO".into(), zip: "0150".into(), ..Entry::default() }]), 2);
        assert_eq!(book.search("zür ann", None).len(), 1);
        assert_eq!(book.search("ann oslo", None).len(), 0);
        assert!(book.add_group("Club") && !book.add_group("club") && !book.add_group(" "));
        book.set_group(&[1, 2], "Club", true);
        assert_eq!(book.search("", Some("Club")).len(), 2);
        book.remove_group("Club");
        assert_eq!((book.search("", Some("Club")).len(), book.entries.len()), (0, 2));
        let data = merge_data(&book.search("berg", None));
        let record = &data.records[0];
        assert_eq!((data.get_text(record, "City"), data.get_text(record, "Address")), ("Oslo".into(), "Berg\nOslo, NO 0150".into()));
    }
}
