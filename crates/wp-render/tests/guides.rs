//! Guidelines and gridlines: a table without lines and columns show gray lines in the window, as in
//! live WP 8.1, and a table with lines shows no gray beside them.

use wp_core::{ColumnType, Document, TableFormat, Token};
use wp_render::{Guides, PageRenderer, RenderConfig};

fn gray(doc: &Document, config: &RenderConfig) -> usize {
    let view = PageRenderer::new().render_with_metrics(doc, config);
    let [r, g, b] = config.margin_guide_rgb;
    // Those of tables are a little darker.
    view.buffer.as_bytes().chunks(4).filter(|p| p[..3] == [r, g, b] || p[..3] == [200; 3]).count()
}

#[test]
fn tables_without_lines_and_columns_have_guidelines() {
    let cells: Vec<Vec<Token>> = (0..4).map(|i| vec![Token::Char(char::from(b'a' + i))]).collect();
    let off = Guides { table: false, columns: false, header_footer: false };
    let none = RenderConfig { width_px: 850, height_px: 600, show_margin_guides: false, guides: off, ..Default::default() };
    let table = RenderConfig { guides: Guides { table: true, ..off }, ..none };
    let grid = RenderConfig { table_gridlines: true, ..none };

    let mut doc = Document::new();
    doc.insert_str("x");
    doc.insert_table(2, 2, None, &cells, None);
    assert_eq!((gray(&doc, &none), gray(&doc, &table)), (0, 0), "the lines of the table are enough");
    assert!(gray(&doc, &grid) > 1500);
    doc.move_cursor_left();
    let format = TableFormat { default_line: Some(wp_core::BorderEdgeStyle::none()), ..TableFormat::default() };
    assert!(doc.set_table_format(&format));
    assert_eq!(gray(&doc, &none), 0);
    let lines = gray(&doc, &table);
    assert!(lines > 1500, "{lines} gray pixels");
    assert_eq!(gray(&doc, &grid), lines);

    let mut doc = Document::new();
    doc.insert_columns_define(ColumnType::Newspaper, 2, 600, None, 65_536);
    doc.insert_str("left");
    doc.insert_column_break();
    doc.insert_str("right");
    let columns = RenderConfig { guides: Guides { columns: true, ..off }, ..none };
    assert_eq!(gray(&doc, &none), 0);
    assert!(gray(&doc, &columns) > 1000);
}
