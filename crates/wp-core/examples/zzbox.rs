use wp_core::*;
use wp_core::codes::*;
fn main() {
    let dir = "/tmp/claude-0/s/130475957818/scratchpad/canvas/";
    let al = [BoxHorizAlign::Left, BoxHorizAlign::Center, BoxHorizAlign::Right];
    for (fi, (fal, fx, fw)) in [(0, 0, 1000), (0, 0, 5000), (1, 0, 2000), (2, 0, 2000), (0, -600, 2000), (0, 500, 3000)].into_iter().enumerate() {
        let mut doc = Document::new();
        for a in 0..3 { for w in [500, 1500, 3200, 6000] { for x in [0, -300, -900, -2000, 700] {
            let b = |w, x, a: usize| GraphicsBoxDef { width_wpu: w, height_wpu: 500, x_offset_wpu: x, horiz_align: al[a], ..Default::default() };
            doc.insert_text_box(&[Token::Char('a')], b(fw, fx, fal), None);
            doc.insert_text_box(&[Token::Char('b')], b(w, x, a), None);
            doc.insert_str("some text beside\n");
            doc.insert_token(Token::HardPage);
        }}}
        std::fs::write(format!("{dir}mb_{fi}.wpd"), doc.to_wpd_bytes()).unwrap();
    }
}
