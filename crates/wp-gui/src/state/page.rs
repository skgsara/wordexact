//! Changes that the page dialogs make to the document.

use super::AppState;
use crate::number_forms::PageNumbering;
use crate::page_forms::Columns;
use wp_core::paper::Paper;
use wp_core::{ColumnDef, ColumnWidthSpec, PageNumberPosition, RawVariableFunction, Token};

impl AppState {
    /// Keep the text between two places together on one page.
    pub fn protect_block(&mut self, from: usize, to: usize) {
        self.apply_m1_edit("Block Protect", |doc, _| {
            doc.set_cursor(to);
            doc.insert_block_protect(false);
            doc.set_cursor(from);
            doc.insert_block_protect(true);
            doc.set_cursor(to + 1);
        });
    }

    pub fn define_columns(&mut self, new: &Columns) {
        // A fixed width is kept as a length, the others share what is left; WP counts shares of 65535.
        let total: i64 = new.widths.iter().chain(&new.spaces).filter(|v| !v.1).map(|v| i64::from(v.0)).sum();
        let spec = |v: &(i32, bool)| match v.1 {
            true => ColumnWidthSpec::FixedWpu(v.0),
            false => ColumnWidthSpec::Proportional((i64::from(v.0) * 65536 / total.max(1)).clamp(1, 65535) as u16),
        };
        let mut specs = Vec::new();
        for (i, w) in new.widths.iter().enumerate() {
            specs.push(spec(w));
            specs.extend(new.spaces.get(i).map(spec));
        }
        let def = ColumnDef {
            col_type: new.kind,
            row_spacing_fp16: (new.row_lines * 65536.0).round() as u32,
            num_cols: new.widths.len() as u8,
            specs,
        };
        self.apply_m1_edit(format!("Defined {} columns", new.widths.len()), move |doc, sel| {
            *sel = None;
            doc.insert_token(Token::RawVariable(RawVariableFunction::column_define(&def)));
        });
    }

    pub fn set_column_border(&mut self, choice: &crate::border_forms::BorderChoice) {
        self.apply_m1_edit("Column Border", |doc, _| doc.set_column_border(&choice.looks, choice.only_this));
    }

    pub fn insert_paper(&mut self, paper: &Paper) {
        let paper = paper.clone();
        self.apply_m1_edit(format!("Paper: {}", paper.name), move |doc, sel| {
            *sel = None;
            doc.insert_paper(&paper);
        });
    }

    /// Put in `codes` and then what differs between two settings of the Page Numbering dialog.
    pub fn change_page_numbering(&mut self, codes: &[Token], old: &PageNumbering, new: &PageNumbering) {
        let (codes, old, new) = (codes.to_vec(), old.clone(), new.clone());
        self.apply_m1_edit("Page Numbering", move |doc, sel| {
            *sel = None;
            doc.insert_tokens(&codes);
            if new.format != old.format && !new.format.trim().is_empty() {
                doc.insert_page_number_format(&new.format);
            }
            if new.insert_format {
                doc.insert_tokens(&wp_core::text_with_numbers(&new.format));
            }
            if new.position != old.position || (new.font.is_some() && new.position != PageNumberPosition::None) {
                match &new.font {
                    Some((family, pt)) => doc.insert_page_number_position_in(new.position, family, (pt * 50.0).round() as u32),
                    None => doc.insert_page_number_position(new.position),
                }
            }
        });
    }
}
