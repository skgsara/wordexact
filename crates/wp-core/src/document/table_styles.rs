//! SpeedFormat: looks for a whole table. Names, lines and fills are those that live WP 8.1 showed for a
//! table of five columns and six rows with each entry of its list (docs/re/42-menu-gate.md). WP stores the
//! number of the look with the table and works the cells out when it shows them; here the cells get their
//! lines and fills themselves, as with WP's own choice *Apply Style on a Cell by Cell Basis*.

use super::Document;
use crate::codes::{BorderEdgeStyle, BorderLineStyle, TableCellStyle};
use crate::native_table::TableFormat;

/// A line: none, single, double or thick.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum L {
    N,
    S,
    D,
    T,
}
use L::{D, N, S, T};

impl L {
    fn edge(self) -> BorderEdgeStyle {
        let (style, thickness_wpu) = match self {
            N => (BorderLineStyle::None, 0),
            S => (BorderLineStyle::Single, 12),
            D => (BorderLineStyle::Double, 12),
            T => (BorderLineStyle::Thick, 80),
        };
        BorderEdgeStyle { style, thickness_wpu, rgb: [0; 3] }
    }
}

type Fill = Option<[u8; 3]>;
const G10: Fill = Some([229; 3]);
const G20: Fill = Some([204; 3]);
const G30: Fill = Some([178; 3]);
const YELLOW: Fill = Some([255, 255, 0]);
const PALE: Fill = Some([255, 255, 128]);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Band {
    None,
    Columns,
    Rows,
}

/// One entry of the list.
#[derive(Debug, Clone, Copy)]
pub struct TableLook {
    pub name: &'static str,
    /// Left and right, top, bottom of the table.
    outer: [L; 3],
    /// Between columns and between rows.
    inner: [L; 2],
    /// Below the first row and above the last one, if it is another line than between rows.
    under_head: Option<L>,
    over_total: Option<L>,
    /// Between the columns of the first row, if it is another line.
    head_columns: Option<L>,
    /// The cells of the first row become one.
    joined: bool,
    head: Fill,
    first: Fill,
    last: Fill,
    total: Fill,
    body: Fill,
    band: Band,
}

const PLAIN: TableLook = TableLook {
    name: "",
    outer: [S; 3],
    inner: [S; 2],
    under_head: None,
    over_total: None,
    head_columns: None,
    joined: false,
    head: None,
    first: None,
    last: None,
    total: None,
    body: None,
    band: Band::None,
};

/// A box around nothing.
const OPEN: TableLook = TableLook { inner: [N; 2], ..PLAIN };
const DOUBLE: TableLook = TableLook { outer: [D; 3], ..PLAIN };

/// WP's list in its order.
pub const TABLE_LOOKS: [TableLook; 40] = [
    TableLook { name: "No Lines Single", ..OPEN },
    TableLook { name: "No Lines No Border", outer: [N; 3], ..OPEN },
    TableLook { name: "No Lines Columns", inner: [S, N], under_head: Some(S), ..PLAIN },
    TableLook { name: "No Lines Header", under_head: Some(S), head_columns: Some(S), ..OPEN },
    TableLook { name: "No Lines Totals", inner: [S, N], under_head: Some(S), over_total: Some(S), ..PLAIN },
    TableLook { name: "No Lines Separator", outer: [N; 3], under_head: Some(T), ..OPEN },
    TableLook { name: "Single Lines", ..PLAIN },
    TableLook { name: "Single Double Border", ..DOUBLE },
    TableLook { name: "Single Bold Title", joined: true, ..PLAIN },
    TableLook { name: "Single No Border", ..PLAIN },
    TableLook { name: "Single Underlined", outer: [N, N, S], inner: [N, S], ..PLAIN },
    TableLook { name: "Single Open", outer: [N, T, T], under_head: Some(D), joined: true, ..PLAIN },
    TableLook { name: "Double Border Header", under_head: Some(D), ..DOUBLE },
    TableLook { name: "Double Border Bold", under_head: Some(D), ..DOUBLE },
    TableLook { name: "Double Border Title", under_head: Some(D), joined: true, ..DOUBLE },
    TableLook { name: "Double Border Mixed", inner: [N; 2], joined: true, ..DOUBLE },
    TableLook { name: "Double Border Totals", under_head: Some(T), joined: true, ..DOUBLE },
    TableLook { name: "Header Fill Single", head: G10, ..PLAIN },
    TableLook { name: "Header Fill Title", head: G10, joined: true, ..PLAIN },
    TableLook { name: "Header Fill Double", head: G20, joined: true, ..DOUBLE },
    TableLook { name: "Header Fill Column", head: G10, first: G10, under_head: Some(D), ..DOUBLE },
    TableLook { name: "Column Fill Single", band: Band::Columns, ..PLAIN },
    TableLook { name: "Column Fill Header", band: Band::Columns, under_head: Some(S), ..OPEN },
    TableLook { name: "Column Fill Totals", band: Band::Columns, under_head: Some(S), over_total: Some(S), ..OPEN },
    TableLook { name: "Column Fill Title", band: Band::Columns, joined: true, ..DOUBLE },
    TableLook { name: "Column Fill Color", outer: [N, S, T], first: G20, last: G20, under_head: Some(D), over_total: Some(D), ..OPEN },
    TableLook { name: "Row Fill Single", band: Band::Rows, ..PLAIN },
    TableLook { name: "Row Fill Columns", inner: [S, N], band: Band::Rows, ..PLAIN },
    TableLook { name: "Row Fill Header", inner: [S, N], head: G10, under_head: Some(D), joined: true, band: Band::Rows, ..DOUBLE },
    TableLook { name: "Ledger Header", outer: [N, T, T], inner: [N, S], under_head: Some(T), ..PLAIN },
    TableLook { name: "Ledger Title", outer: [N, N, T], inner: [N; 2], under_head: Some(T), over_total: Some(S), joined: true, ..PLAIN },
    TableLook { name: "Ledger Open", outer: [N; 3], under_head: Some(T), over_total: Some(T), ..PLAIN },
    TableLook { name: "Fancy Justify", inner: [N, S], head: YELLOW, first: YELLOW, body: PALE, ..PLAIN },
    TableLook {
        name: "Fancy Labels",
        inner: [N; 2],
        under_head: Some(S),
        over_total: Some(S),
        head: Some([0, 255, 128]),
        first: Some([128, 255, 128]),
        body: Some([128, 255, 255]),
        ..PLAIN
    },
    TableLook {
        name: "Fancy Fills",
        outer: [N, S, T],
        under_head: Some(D),
        over_total: Some(D),
        joined: true,
        first: G10,
        last: G20,
        total: G20,
        ..OPEN
    },
    TableLook { name: "Fancy Totals", outer: [N; 3], head: Some([0, 194, 128]), over_total: Some(D), ..OPEN },
    TableLook {
        name: "Fancy Shading",
        outer: [N, N, T],
        under_head: Some(T),
        joined: true,
        head: Some([255, 128, 128]),
        body: YELLOW,
        ..OPEN
    },
    TableLook {
        name: "Fancy Open",
        outer: [N, T, T],
        under_head: Some(T),
        over_total: Some(T),
        head_columns: Some(T),
        head: Some([128, 192, 255]),
        total: G30,
        ..OPEN
    },
    TableLook { name: "Fancy Header", joined: true, under_head: Some(T), over_total: Some(T), head: Some([128, 192, 255]), body: G10, ..OPEN },
    TableLook { name: "Fancy Buttons", outer: [T; 3], under_head: Some(T), joined: true, head: G20, first: G20, ..PLAIN },
];

impl TableLook {
    /// Whether the cells of the first row become one.
    pub fn joined_head(&self) -> bool {
        self.joined
    }

    /// The line in front of column `c` in row `r` of a table with `cols` columns; `c == cols` is its right side.
    fn beside(&self, r: usize, c: usize, cols: usize, rows: usize) -> L {
        if c == 0 || c == cols {
            return self.outer[0];
        }
        if r == 0 && self.joined {
            return N;
        }
        let own = match self.name {
            // Lines that one column has.
            "No Lines Separator" if c == 1 => Some(T),
            "Fancy Justify" if c == 1 => Some(S),
            "Fancy Justify" if c + 1 == cols => Some(T),
            "Fancy Labels" | "Fancy Totals" if c + 1 == cols => Some(S),
            "Double Border Mixed" if r > 0 && (c == 1 || c + 1 == cols) => Some(S),
            "Double Border Totals" if r > 0 && (c == 1 || c + 1 == cols) => Some(D),
            "Fancy Open" if r + 1 == rows => Some(T),
            "Fancy Buttons" if c == 1 => Some(T),
            _ => None,
        };
        own.or(self.head_columns.filter(|_| r == 0)).unwrap_or(self.inner[0])
    }

    /// The line above row `r` in column `c`; `r == rows` is the bottom.
    fn above(&self, r: usize, c: usize, cols: usize, rows: usize) -> L {
        if r == 0 {
            return self.outer[1];
        }
        if r == rows {
            return self.outer[2];
        }
        let special = match self.name {
            // The first and the last column have lines of their own.
            "Double Border Mixed" if c == 0 || c + 1 == cols || r == 1 => Some(S),
            "Column Fill Title" if r == 1 => Some(S),
            "Column Fill Title" if r == 2 => Some(D),
            "Ledger Title" if r == 2 => Some(T),
            "Fancy Buttons" if r == 2 || (r > 1 && c == 0) => Some(T),
            _ => None,
        };
        let under = self.under_head.filter(|_| r == 1);
        // A table of two rows has no total.
        let over = self.over_total.filter(|_| r + 1 == rows && rows > 2);
        special.or(under).or(over).unwrap_or(self.inner[1])
    }

    fn fill(&self, r: usize, c: usize, cols: usize, rows: usize) -> Fill {
        let total = self.total.filter(|_| rows > 2 && r + 1 == rows);
        if let (0, Some(_)) = (r, self.head) {
            return self.head;
        }
        if self.name == "Fancy Buttons" && r == 1 {
            return self.head;
        }
        if self.name == "Column Fill Color" && r > 0 && (c == 1 || (c + 2 == cols && c > 1)) {
            return PALE;
        }
        let bare_head = r == 0 && matches!(self.name, "Column Fill Title" | "Column Fill Color" | "Fancy Fills");
        if bare_head || (self.name == "Fancy Header" && rows > 2 && r + 1 == rows) {
            return None;
        }
        let side = match c {
            0 => self.first,
            _ if c + 1 == cols => self.last,
            _ => None,
        };
        let band = match self.band {
            Band::Columns => c % 2 == 0,
            Band::Rows => r % 2 == 0,
            Band::None => false,
        };
        total.or(side).or(if band { G10 } else { None }).or(self.body)
    }

    /// The lines and fill of one cell.
    pub fn cell(&self, r: usize, c: usize, rows: usize, cols: usize) -> TableCellStyle {
        // A joined first row has one cell.
        let right = if r == 0 && self.joined { cols } else { c + 1 };
        let edge = |l: L| Some(l.edge());
        let fill = self.fill(r, c, cols, rows);
        TableCellStyle {
            border_left: edge(self.beside(r, c, cols, rows)),
            border_right: edge(self.beside(r, right, cols, rows)),
            border_top: edge(self.above(r, c, cols, rows)),
            border_bottom: edge(self.above(r + 1, c, cols, rows)),
            fill_rgb: fill,
            shading_pct: if fill.is_some() { 100 } else { 0 },
            ..TableCellStyle::default()
        }
    }
}

impl Document {
    /// Table > SpeedFormat: give the table of the cursor the look `look` of [`TABLE_LOOKS`].
    /// With `clear` alignment and number format of the cells go too.
    pub fn set_table_look(&mut self, look: &TableLook, clear: bool) -> bool {
        let Some(ctx) = self.table_context_at_cursor() else { return false };
        if look.joined && ctx.num_cols > 1 {
            self.merge_table_cells(0, 0, 0, ctx.num_cols - 1);
        }
        let format = TableFormat { default_line: Some(look.inner[0].edge()), ..TableFormat::default() };
        self.edit_table_at_cursor(|t, ctx, prefix| {
            t.set_format(&format, prefix);
            for r in 0..t.rows.len() {
                for i in 0..t.rows[r].cells.len() {
                    t.edit_cell(r, i, |c, col| {
                        // Alignment and number format of the cell stay.
                        let mut new = look.cell(r, col, ctx.num_rows, ctx.num_cols);
                        let now = if clear { TableCellStyle::default() } else { c.style(Some(prefix), r, col) };
                        let TableCellStyle { border_top, border_bottom, border_left, border_right, fill_rgb, shading_pct, .. } = new;
                        new = TableCellStyle { border_top, border_bottom, border_left, border_right, fill_rgb, shading_pct, ..now };
                        c.set_style(&new, prefix, r, col);
                    });
                }
            }
            true
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn neighbours_agree_about_the_line_between_them() {
        for look in &TABLE_LOOKS {
            let (rows, cols) = (6, 5);
            for r in 0..rows {
                for c in 0..cols {
                    let here = look.cell(r, c, rows, cols);
                    if c + 1 < cols && !(r == 0 && look.joined) {
                        assert_eq!(here.border_right, look.cell(r, c + 1, rows, cols).border_left, "{} {r} {c}", look.name);
                    }
                    if r + 1 < rows {
                        assert_eq!(here.border_bottom, look.cell(r + 1, c, rows, cols).border_top, "{} {r} {c}", look.name);
                    }
                }
            }
        }
    }

    #[test]
    fn every_look_can_be_saved() {
        for look in &TABLE_LOOKS {
            let mut doc = Document::new();
            doc.insert_table(4, 4, None, &[], None);
            doc.set_cursor(doc.find_table_cell("B2").unwrap());
            assert!(doc.set_table_look(look, false), "{}", look.name);
            let doc = Document::from_wpd_bytes(&doc.to_wpd_bytes()).unwrap();
            let mut doc = doc;
            let cell = doc.find_table_cell("B2").unwrap();
            doc.set_cursor(cell);
            let want = look.cell(1, 1, 4, 4);
            let got = doc.table_cell_style(None, None).unwrap();
            assert_eq!(got.fill_rgb, want.fill_rgb, "{}", look.name);
            assert_eq!(got.border_top.map(|e| e.style), want.border_top.map(|e| e.style), "{}", look.name);
        }
    }
}
