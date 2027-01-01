//! A merge data file as WP's Quick Data Entry shows it: field names and records that can be
//! changed and written back (`docs/re/40-tools-menu.md`).

use crate::codes::Token;
use crate::document::Document;
use crate::merge::MergeDataSource;
use crate::merge_codes::MergeFileKind;

/// The parameters of a merge command as WP's Insert Merge Codes list shows them; empty for a
/// command without any.
pub fn command_parameters(name: &str) -> &'static str {
    match name {
        "ASSIGN" | "ASSIGNLOCAL" => "var;expr",
        "CALL" | "GO" | "LABEL" => "label",
        "CAPS" | "FIRSTCAP" | "TOLOWER" | "TOUPPER" | "IF" | "WHILE" | "SWITCH" => "expr",
        "CASEOF" => "expr1;...",
        "CHAINDATA" | "CHAINFORM" | "NESTDATA" | "NESTFORM" | "SUBSTDATA" | "SUBSTFORM" | "DOCUMENT" => "filename",
        "CHAINMACRO" | "NESTMACRO" => "macroname",
        "EMBEDMACRO" => "macro",
        "CHAR" | "GETSTRING" => "var;prompt;title",
        "CODES" | "MRGCMND" => "codes",
        "COMMENT" | "INSERT" => "text",
        "CTON" => "char",
        "FIELD" | "IFBLANK" | "IFNOTBLANK" => "field",
        "FIELDNAMES" => "name1;...",
        "FORNEXT" => "var;start;stop;step",
        "FOREACH" => "var;expr1;...",
        "IFEXISTS" | "LOOK" | "VARIABLE" => "var",
        "KEYBOARD" => "[prompt]",
        "NTOC" => "number",
        "ONCANCEL" | "ONERROR" => "action",
        "POSTNET" | "STRLEN" => "string",
        "PROMPT" | "STATUSPROMPT" => "message",
        "STRPOS" => "string;part",
        "SUBSTR" => "string;start;count",
        "SYSTEM" => "sysvar",
        "WAIT" => "tenths",
        _ => "",
    }
}

impl Document {
    /// Field names and records, if this is a data file or a table of records.
    pub fn merge_data(&self) -> Option<MergeDataSource> {
        let table = self.merge_file_kind() == Some(MergeFileKind::TableData);
        if !table && !MergeDataSource::is_wpd_data_doc(self) {
            return None;
        }
        Some(MergeDataSource::from_wpd_data_doc(self)).filter(|d| !d.field_names.is_empty() || !d.records.is_empty())
    }

    /// Make the document the data file of `data`, as a table or with ENDFIELD and ENDRECORD. Fonts
    /// and other settings in front of the records go; fields that were not changed keep their
    /// codes when they come from [`Self::merge_data`].
    pub fn set_merge_data(&mut self, data: &MergeDataSource, table: bool) {
        self.delete_range(self.min_cursor(), self.tokens().len());
        self.move_cursor_doc_end();
        let columns = data.field_names.len().max(1);
        let in_cell = |t: &Token| !t.is_line_break() || t.is_paragraph_end();
        if table {
            let mut cells: Vec<Vec<Token>> = data.field_names.iter().map(|n| n.chars().map(Token::Char).collect()).collect();
            for record in &data.records {
                cells.extend((0..columns).map(|i| record.fields.get(i).cloned().unwrap_or_default()));
            }
            self.insert_table(columns, data.records.len() + 1, None, &cells, None);
            self.set_merge_file(Some(MergeFileKind::TableData), None);
        } else {
            self.set_merge_file(Some(MergeFileKind::TextData), None);
            let names: Vec<&str> = data.field_names.iter().map(|n| &n[..]).collect();
            self.insert_merge_field_names(&names);
            for record in &data.records {
                for i in 0..columns.max(record.fields.len()) {
                    let field: Vec<Token> = record.fields.get(i).into_iter().flatten().filter(|t| in_cell(t)).cloned().collect();
                    self.insert_tokens(&field);
                    self.insert_merge_end_field();
                }
                self.insert_merge_end_record();
            }
        }
        self.move_cursor_doc_start();
    }

    /// The data file that goes with this form.
    pub fn associated_merge_file(&self) -> Option<String> {
        let p = self.wpd_prefix()?.packets.iter().find(|p| p.packet_type == crate::wpd::PACKET_MERGE_ASSOCIATED_FILE)?;
        let units: Vec<u16> = p.data.as_chunks::<2>().0.iter().map(|c| u16::from_le_bytes(*c)).take_while(|u| *u != 0).collect();
        String::from_utf16(&units).ok().filter(|n| !n.is_empty())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::merge::MergeRecord;

    #[test]
    fn records_go_into_a_data_file_and_come_back() {
        let data = MergeDataSource {
            field_names: vec!["Name".into(), "City".into()],
            records: vec![
                MergeRecord::from_strings(vec!["Ann".into(), "Oslo\nNorway".into()]),
                MergeRecord::from_strings(vec!["Ben".into(), String::new()]),
            ],
            prefix: None,
        };
        for table in [false, true] {
            let mut doc = Document::new();
            doc.insert_str("old");
            doc.set_merge_data(&data, table);
            let doc = Document::from_wpd_bytes(&doc.to_wpd_bytes()).unwrap();
            let back = doc.merge_data().unwrap();
            assert_eq!(back.field_names, data.field_names, "table {table}");
            let text = |d: &MergeDataSource| -> Vec<Vec<String>> {
                d.records.iter().map(|r| (0..2).map(|i| r.field_text(i).trim_end().to_string()).collect()).collect()
            };
            assert_eq!(text(&back), text(&data), "table {table}");
        }
    }
}
