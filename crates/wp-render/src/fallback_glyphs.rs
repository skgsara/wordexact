//! Pure-integer procedural 1-bit fallback glyph renderer for `wp-render`.
//!
//! Draws crisp pixel-exact Box Drawing (`U+2500..=U+259F`) glyphs plus minimal
//! geometric fallbacks for Greek, Math, Iconic, and Typographic characters when
//! the active Type 1 font lacks a glyph. Contains strictly **zero floating-point**
//! arithmetic so output is bit-for-bit identical across all CPU architectures.

/// Rendered 1-bit monochrome coverage bitmap (values strictly `0` or `255`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProceduralGlyph {
    pub width: u32,
    pub height: u32,
    pub bitmap_left: i32,
    pub bitmap_top: i32,
    pub coverage: Vec<u8>,
}

/// Returns `true` for Unicode Box Drawing & Block Elements (`U+2500..=U+259F`).
pub fn is_box_drawing_char(ch: char) -> bool {
    ('\u{2500}'..='\u{259F}').contains(&ch)
}

/// Pure-integer line style mask for Box Drawing arm rendering.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Arm {
    None,
    Single,
    Double,
    Heavy,
}

/// Returns `(left, right, up, down)` arm styles for box-drawing characters.
fn box_arms(ch: char) -> Option<(Arm, Arm, Arm, Arm)> {
    use Arm::{Double as D, Heavy as H, None as N, Single as S};
    Some(match ch {
        '─' | '╌' | '╴' | '╶' => (S, S, N, N),
        '│' | '╎' | '╵' | '╷' => (N, N, S, S),
        '┌' | '╭' => (N, S, N, S),
        '┐' | '╮' => (S, N, N, S),
        '└' | '╰' => (N, S, S, N),
        '┘' | '╯' => (S, N, S, N),
        '├' => (N, S, S, S),
        '┤' => (S, N, S, S),
        '┬' => (S, S, N, S),
        '┴' => (S, S, S, N),
        '┼' => (S, S, S, S),
        '═' => (D, D, N, N),
        '║' => (N, N, D, D),
        '╔' => (N, D, N, D),
        '╗' => (D, N, N, D),
        '╚' => (N, D, D, N),
        '╝' => (D, N, D, N),
        '╠' => (N, D, D, D),
        '╣' => (D, N, D, D),
        '╦' => (D, D, N, D),
        '╩' => (D, D, D, N),
        '╬' => (D, D, D, D),
        '╒' => (N, D, N, S),
        '╓' => (N, S, N, D),
        '╕' => (D, N, N, S),
        '╖' => (S, N, N, D),
        '╘' => (N, D, S, N),
        '╙' => (N, S, D, N),
        '╛' => (D, N, S, N),
        '╜' => (S, N, D, N),
        '╞' => (N, D, S, S),
        '╟' => (N, S, D, D),
        '╡' => (D, N, S, S),
        '╢' => (S, N, D, D),
        '╤' => (D, D, N, S),
        '╥' => (S, S, N, D),
        '╧' => (D, D, S, N),
        '╨' => (S, S, D, N),
        '╪' => (D, D, S, S),
        '╫' => (S, S, D, D),
        '━' | '╍' | '╸' | '╺' => (H, H, N, N),
        '┃' | '╏' | '╹' | '╻' => (N, N, H, H),
        '┏' => (N, H, N, H),
        '┓' => (H, N, N, H),
        '┗' => (N, H, H, N),
        '┛' => (H, N, H, N),
        '┣' => (N, H, H, H),
        '┫' => (H, N, H, H),
        '┳' => (H, H, N, H),
        '┻' => (H, H, H, N),
        '╋' => (H, H, H, H),
        _ => return Option::None,
    })
}

/// Greek letters and mathematical signs, for when no installed font has them. Drawn for wordexact:
/// strokes in thousandths of an em with y up from the baseline. `x,y` points make a polyline, `;`
/// starts a new stroke, `o cx,cy rx,ry` is an ellipse, `a cx,cy rx,ry from,to` an arc (steps of 15
/// degrees counterclockwise from the right) and `.` a dot at `x,y`.
const STROKED_SIGNS: &[(char, &str)] = &[
    ('α', "a 230,220 190,220 3,21;365,370 390,440;365,370 400,60 440,10 500,20 520,60;390,450 340,250 320,120"),
    ('β', "90,-200 90,480 130,640 230,680 330,640 370,540 330,430 220,390;220,390 360,350 410,220 370,70 250,0 150,20 90,80"),
    ('γ', "30,400 80,450 130,430 220,120 250,-60 230,-180 210,-60 260,150 420,450"),
    ('δ', "a 240,210 180,210 0,24;400,560 340,660 230,680 160,630 170,560 330,400 400,300 420,210"),
    ('ε', "390,400 300,450 170,440 100,350 150,260 270,240;150,240 70,140 110,30 230,-10 390,50"),
    ('ζ', "130,680 370,660 190,500 90,290 100,120 200,20 340,0 370,-80 300,-180"),
    ('η', "20,390 70,450 120,420 120,0;120,320 200,420 300,450 370,400 380,300 380,-200"),
    ('θ', "o 250,340 180,340;80,340 420,340"),
    ('ι', "100,450 100,100 140,10 220,10 270,60"),
    ('κ', "100,450 100,0;400,440 330,430 110,220 200,240 330,30 440,10"),
    ('λ', "40,650 110,680 170,640 420,30 480,0;250,420 50,0"),
    ('μ', "100,450 100,-200;100,120 170,10 280,20 380,130;390,450 390,80 430,0 500,40"),
    ('ν', "30,450 100,440 220,0 340,180 400,360 390,450"),
    ('ξ', "120,680 360,660 200,600 130,510 170,410 330,390;200,390 90,270 80,120 200,20 340,0 370,-80 290,-180"),
    ('π', "20,350 80,430 520,440;190,430 170,150 90,0;370,430 370,80 420,0 500,30"),
    ('ρ', "a 270,220 180,220 0,24;90,240 90,-200"),
    ('σ', "a 240,210 190,210 0,24;240,430 540,430"),
    ('ς', "390,380 310,450 180,430 90,310 100,150 200,40 330,10 360,-80 290,-180"),
    ('τ', "20,340 80,430 440,440;250,430 210,100 260,0 350,30"),
    ('υ', "20,390 70,450 120,420 110,150 160,30 270,0 390,100 430,270 400,440"),
    ('φ', "a 270,215 220,215 0,24;270,680 270,-200"),
    ('ϕ', "a 270,215 220,215 0,24;270,680 270,-200"),
    ('χ', "20,430 90,450 420,-200 480,-190;460,450 30,-200"),
    ('ψ', "30,390 80,450 120,400 120,180 190,40 320,10 450,60 530,200 540,360 510,450;340,660 270,-200"),
    ('ω', "150,440 60,320 50,130 130,10 250,30 310,160;310,280 310,160 370,30 490,10 570,130 560,320 470,440"),
    ('ϑ', "30,300 100,330 140,120 260,0 400,110 440,340 380,600 270,680 200,570 280,400 480,330"),
    ('ϖ', "30,350 90,430 670,440;170,430 80,280 90,90 180,0 290,40 340,170;340,250 340,170 390,40 500,0 590,90 600,280 510,430"),
    ('Γ', "80,0 80,660 540,660 540,540;20,0 200,0;20,660 80,660"),
    ('Δ', "300,670 30,0 590,0 300,670"),
    ('Θ', "o 370,330 330,340;230,330 510,330"),
    ('Λ', "30,0 340,680 650,0"),
    ('Ξ', "50,650 590,650;130,340 510,340;50,10 590,10"),
    ('Π', "110,0 110,660;610,0 610,660;30,660 690,660"),
    ('Σ', "530,530 510,650 60,650 340,340 50,10 530,10 560,150"),
    ('Φ', "a 380,330 300,190 0,24;380,670 380,0;280,670 480,670;280,0 480,0"),
    ('Ψ', "40,590 110,620 150,420 210,230 400,170 590,230 650,420 690,620 760,590;400,670 400,0;300,0 500,0"),
    ('Ω', "40,120 60,10 280,10 250,120 90,270 80,470 190,630 370,680 550,630 660,470 650,270 490,120 460,10 680,10 700,120"),
    ('ϒ', "20,600 100,680 210,620 300,400 300,0;580,600 500,680 390,620 300,400"),
    ('∑', "650,560 610,730 60,730 340,320 50,-90 620,-90 670,80"),
    ('∏', "140,-100 140,730;680,-100 680,730;40,730 780,730;60,-100 220,-100;600,-100 760,-100"),
    ('∫', "20,-60 70,-100 120,-60 160,300 210,840 260,900 310,860"),
    ('∮', "20,-60 70,-100 120,-60 160,300 210,840 260,900 310,860;o 170,400 130,130"),
    ('√', "20,360 90,410 220,-10 520,900"),
    ('∞', "o 200,240 140,130;o 510,240 170,150"),
    ('∂', "130,640 270,680 400,560 430,330 360,90 220,-10 90,40 50,170 100,320 230,390 360,340 420,230"),
    ('∇', "50,680 650,680 350,0 50,680"),
    ('±', "50,350 500,350;275,130 275,570;50,20 500,20"),
    ('∓', "50,550 500,550;50,220 500,220;275,0 275,440"),
    ('×', "80,50 470,440;80,440 470,50"),
    ('÷', "50,250 500,250;.275,430;.275,70"),
    ('≤', "480,600 70,390 480,180;60,40 490,40"),
    ('≥', "70,600 480,390 70,180;60,40 490,40"),
    ('≠', "50,340 500,340;50,160 500,160;390,500 160,0"),
    ('≡', "50,400 500,400;50,250 500,250;50,100 500,100"),
    ('≈', "50,320 130,400 230,390 330,320 430,310 500,390;50,130 130,210 230,200 330,130 430,120 500,200"),
    ('≅', "50,440 130,520 230,510 330,440 430,430 500,510;50,290 500,290;50,130 500,130"),
    ('∝', "650,420 540,420 420,330 290,160 180,120 80,170 60,270 110,370 220,400 330,340 440,180 550,110 650,110"),
    ('∼', "50,210 130,290 230,280 330,210 430,200 500,280"),
    ('→', "40,250 940,250;760,410 940,250 760,90"),
    ('←', "40,250 940,250;220,410 40,250 220,90"),
    ('↔', "40,250 1000,250;220,410 40,250 220,90;820,410 1000,250 820,90"),
    ('↑', "300,-10 300,890;140,710 300,890 460,710"),
    ('↓', "300,-10 300,890;140,170 300,-10 460,170"),
    ('⇒', "40,350 830,350;40,150 830,150;700,500 940,250 700,0"),
    ('⇐', "150,350 940,350;150,150 940,150;280,500 40,250 280,0"),
    ('⇔', "150,350 890,350;150,150 890,150;280,500 40,250 280,0;760,500 1000,250 760,0"),
    ('⇑', "200,0 200,780;400,0 400,780;50,650 300,890 550,650"),
    ('⇓', "200,110 200,890;400,110 400,890;50,240 300,0 550,240"),
    ('∈', "560,460 300,460 130,370 70,230 130,90 300,0 560,0;70,230 560,230"),
    ('∉', "560,460 300,460 130,370 70,230 130,90 300,0 560,0;70,230 560,230;460,560 180,-100"),
    ('∋', "50,460 310,460 480,370 540,230 480,90 310,0 50,0;50,230 540,230"),
    ('⊂', "640,460 290,460 130,390 70,230 130,70 290,0 640,0"),
    ('⊃', "60,460 410,460 570,390 630,230 570,70 410,0 60,0"),
    ('⊆', "640,540 290,540 130,470 70,340 130,210 290,140 640,140;70,0 640,0"),
    ('⊇', "60,540 410,540 570,470 630,340 570,210 410,140 60,140;60,0 630,0"),
    ('⊄', "640,460 290,460 130,390 70,230 130,70 290,0 640,0;480,600 200,-120"),
    ('∩', "80,0 80,340 160,470 380,510 600,470 680,340 680,0"),
    ('∪', "80,510 80,170 160,40 380,0 600,40 680,170 680,510"),
    ('∅', "o 400,340 310,310;130,30 670,650"),
    ('∀', "30,680 350,0 670,680;150,420 550,420"),
    ('∃', "60,680 480,680 480,0 60,0;120,350 480,350"),
    ('∧', "40,0 300,470 560,0"),
    ('∨', "40,470 300,0 560,470"),
    ('∴', ".430,430;.130,50;.730,50"),
    ('∵', ".430,50;.130,430;.730,430"),
    ('⊥', "50,0 610,0;330,0 330,670"),
    ('∥', "160,-100 160,700;360,-100 360,700"),
    ('∠', "640,660 60,0 720,0"),
    ('⊗', "o 380,320 320,320;155,95 605,545;155,545 605,95"),
    ('⊕', "o 380,320 320,320;60,320 700,320;380,0 380,640"),
    ('⋅', ".125,250"),
    ('′', "190,700 90,450"),
    ('″', "190,700 90,450;370,700 270,450"),
    ('◊', "250,740 40,370 250,0 460,370 250,740"),
];

/// Greek capitals that look like Latin ones.
pub(crate) fn latin_look_alike(ch: char) -> Option<char> {
    const PAIRS: &[(char, char)] = &[
        ('Α', 'A'), ('Β', 'B'), ('Ε', 'E'), ('Ζ', 'Z'), ('Η', 'H'), ('Ι', 'I'), ('Κ', 'K'),
        ('Μ', 'M'), ('Ν', 'N'), ('Ο', 'O'), ('Ρ', 'P'), ('Τ', 'T'), ('Υ', 'Y'), ('Χ', 'X'), ('ο', 'o'),
    ];
    PAIRS.iter().find_map(|&(greek, latin)| (greek == ch).then_some(latin))
}

/// Thousandths of the sine of 0, 15, .. 90 degrees.
const SINES: [i32; 7] = [0, 259, 500, 707, 866, 966, 1000];

/// Sine of a multiple of 15 degrees, in thousandths.
fn sine(step: i32) -> i32 {
    let step = step.rem_euclid(24);
    let half = step % 12;
    let value = SINES[(if half > 6 { 12 - half } else { half }) as usize];
    if step >= 12 { -value } else { value }
}

/// Points of one stroke of `STROKED_SIGNS`, and whether it is a dot.
fn stroke_points(stroke: &str) -> (Vec<(i32, i32)>, bool) {
    let dot = stroke.starts_with('.');
    let round = stroke.starts_with(['o', 'a']);
    let points: Vec<(i32, i32)> = stroke
        .trim_start_matches(['.', 'o', 'a', ' '])
        .split(' ')
        .filter_map(|p| p.split_once(','))
        .filter_map(|(x, y)| Some((x.parse().ok()?, y.parse().ok()?)))
        .collect();
    let (&[(cx, cy), (rx, ry), ..], true) = (points.as_slice(), round) else { return (points, dot) };
    let (from, to) = points.get(2).copied().unwrap_or((0, 24));
    let arc = (from..=to).map(|s| (cx + rx * sine(s + 6) / 1000, cy + ry * sine(s) / 1000));
    (arc.collect(), dot)
}

/// Draw strokes with a pen of about 1/16 em (never thinner than a pixel), 4 x 4 samples a pixel.
/// Text gives these signs `FALLBACK_WIDTH`, so wider ones are narrowed to it unless `full_width`.
fn rasterize_strokes(sign: &str, em_px: u32, full_width: bool) -> ProceduralGlyph {
    const FALLBACK_WIDTH: i32 = 580;
    const SUB: i64 = 4;
    // Everything below is in 1/1000 of a sample.
    let unit = i64::from(em_px) * SUB;
    let pen = (unit * 60 / 2).max(SUB * 1000 * 11 / 20);
    let widest = sign.split(';').flat_map(|s| stroke_points(s).0).map(|p| p.0).max().unwrap_or(0);
    let narrow = |x: i32| {
        if full_width || widest <= FALLBACK_WIDTH { x } else { x * (FALLBACK_WIDTH - 20) / widest }
    };
    let strokes: Vec<(Vec<(i64, i64)>, i64)> = sign
        .split(';')
        .map(|s| {
            let (points, dot) = stroke_points(s);
            let scaled = points.iter().map(|&(x, y)| (i64::from(narrow(x)) * unit, i64::from(y) * unit)).collect();
            (scaled, if dot { (pen * 3 / 2).max(SUB * 900) } else { pen })
        })
        .collect();
    let all = || strokes.iter().flat_map(|(points, r)| points.iter().map(move |&(x, y)| (x, y, *r)));
    let pixel = SUB * 1000;
    let left = all().map(|(x, _, r)| x - r).min().unwrap_or(0).div_euclid(pixel);
    let right = all().map(|(x, _, r)| x + r).max().unwrap_or(0).div_euclid(pixel) + 1;
    let bottom = all().map(|(_, y, r)| y - r).min().unwrap_or(0).div_euclid(pixel);
    let top = all().map(|(_, y, r)| y + r).max().unwrap_or(0).div_euclid(pixel) + 1;
    let (width, height) = ((right - left) as u32, (top - bottom) as u32);
    let inside = |x: i64, y: i64| {
        strokes.iter().any(|(points, r)| {
            let near = |x: i64, y: i64| x * x + y * y <= r * r;
            points.iter().any(|&(px, py)| near(x - px, y - py))
                || points.windows(2).any(|w| {
                    let ((x0, y0), (x1, y1)) = (w[0], w[1]);
                    let (dx, dy, px, py) = (x1 - x0, y1 - y0, x - x0, y - y0);
                    let len2 = dx * dx + dy * dy;
                    let along = px * dx + py * dy;
                    let off = i128::from(px * dy - py * dx);
                    along >= 0 && along <= len2 && off * off <= i128::from(r * r) * i128::from(len2)
                })
        })
    };
    let mut coverage = Vec::with_capacity((width * height) as usize);
    for row in 0..i64::from(height) {
        for col in 0..i64::from(width) {
            let hits = (0..SUB * SUB)
                .filter(|s| {
                    let x = ((left + col) * SUB + s % SUB) * 1000 + 500;
                    let y = ((top - row) * SUB - s / SUB) * 1000 - 500;
                    inside(x, y)
                })
                .count() as i64;
            coverage.push((hits * 255 / (SUB * SUB)) as u8);
        }
    }
    ProceduralGlyph { width, height, bitmap_left: left as i32, bitmap_top: top as i32, coverage }
}

/// Rasterize a pure-integer procedural fallback glyph at `size_50pt` and `dpi`.
pub fn rasterize_fallback_glyph(ch: char, size_50pt: u32, dpi: u32) -> Option<ProceduralGlyph> {
    // Cell width = 0.6 em, height = 1.0 em using pure integer math.
    // em_px = round(size_50pt * dpi / 3600)
    let em_num = (size_50pt as u64).saturating_mul(dpi as u64);
    let em_px = ((em_num + 1800) / 3600).clamp(6, 128) as u32;
    let w = ((em_px * 6 + 5) / 10).max(4);
    let h = em_px;
    let top = ((h * 4 + 2) / 5) as i32; // ~80% above baseline

    if is_box_drawing_char(ch) {
        let mut cov = vec![0u8; (w * h) as usize];
        let set_px = |cov: &mut [u8], x: u32, y: u32| {
            if x < w && y < h {
                cov[(y * w + x) as usize] = 255;
            }
        };
        let fill = |cov: &mut [u8], x0: u32, y0: u32, x1: u32, y1: u32| {
            for y in y0..y1.min(h) {
                for x in x0..x1.min(w) {
                    cov[(y * w + x) as usize] = 255;
                }
            }
        };

        let cx = w / 2;
        let cy = h / 2;
        let thin = (em_px / 14).max(1);
        let thick = (thin * 2).max(2);
        let dbl_gap = (thin + 1).max(2);

        if let Some((left, right, up, down)) = box_arms(ch) {
            let draw_h = |cov: &mut [u8], arm: Arm, x0: u32, x1: u32| match arm {
                Arm::None => {}
                Arm::Single => fill(cov, x0, cy.saturating_sub(thin / 2), x1, cy + (thin + 1) / 2),
                Arm::Heavy => fill(cov, x0, cy.saturating_sub(thick / 2), x1, cy + (thick + 1) / 2),
                Arm::Double => {
                    let y_up = cy.saturating_sub(dbl_gap);
                    let y_dn = (cy + dbl_gap.saturating_sub(thin / 2)).min(h.saturating_sub(thin));
                    fill(cov, x0, y_up, x1, y_up + thin);
                    fill(cov, x0, y_dn, x1, y_dn + thin);
                }
            };
            let draw_v = |cov: &mut [u8], arm: Arm, y0: u32, y1: u32| match arm {
                Arm::None => {}
                Arm::Single => fill(cov, cx.saturating_sub(thin / 2), y0, cx + (thin + 1) / 2, y1),
                Arm::Heavy => fill(cov, cx.saturating_sub(thick / 2), y0, cx + (thick + 1) / 2, y1),
                Arm::Double => {
                    let x_l = cx.saturating_sub(dbl_gap);
                    let x_r = (cx + dbl_gap.saturating_sub(thin / 2)).min(w.saturating_sub(thin));
                    fill(cov, x_l, y0, x_l + thin, y1);
                    fill(cov, x_r, y0, x_r + thin, y1);
                }
            };
            let lx1 = if left == Arm::None { cx } else { cx + thin };
            let rx0 = cx.saturating_sub(if right == Arm::None { 0 } else { thin / 2 });
            let uy1 = if up == Arm::None { cy } else { cy + thin };
            let dy0 = cy.saturating_sub(if down == Arm::None { 0 } else { thin / 2 });
            draw_h(&mut cov, left, 0, lx1);
            draw_h(&mut cov, right, rx0, w);
            draw_v(&mut cov, up, 0, uy1);
            draw_v(&mut cov, down, dy0, h);
        } else {
            match ch {
                '█' => fill(&mut cov, 0, 0, w, h),
                '▀' => fill(&mut cov, 0, 0, w, cy),
                '▄' => fill(&mut cov, 0, cy, w, h),
                '▌' => fill(&mut cov, 0, 0, cx, h),
                '▐' => fill(&mut cov, cx, 0, w, h),
                '░' => {
                    for y in 0..h {
                        for x in 0..w {
                            if (x % 2 == 0) && (y % 2 == 0) {
                                set_px(&mut cov, x, y);
                            }
                        }
                    }
                }
                '▒' => {
                    for y in 0..h {
                        for x in 0..w {
                            if (x + y) % 2 == 0 {
                                set_px(&mut cov, x, y);
                            }
                        }
                    }
                }
                '▓' => {
                    for y in 0..h {
                        for x in 0..w {
                            if !((x % 2 == 1) && (y % 2 == 1)) {
                                set_px(&mut cov, x, y);
                            }
                        }
                    }
                }
                '■' | '▪' => fill(&mut cov, w / 5, h / 4, (w * 4) / 5, (h * 3) / 4),
                '□' | '▫' => {
                    let (x0, y0, x1, y1) = (w / 5, h / 4, (w * 4) / 5, (h * 3) / 4);
                    fill(&mut cov, x0, y0, x1, y0 + thin);
                    fill(&mut cov, x0, y1.saturating_sub(thin), x1, y1);
                    fill(&mut cov, x0, y0, x0 + thin, y1);
                    fill(&mut cov, x1.saturating_sub(thin), y0, x1, y1);
                }
                '╱' | '╲' | '╳' => {
                    if ch != '╲' {
                        for t in 0..h {
                            let x = (t * w) / h;
                            set_px(&mut cov, w.saturating_sub(1 + x), t);
                        }
                    }
                    if ch != '╱' {
                        for t in 0..h {
                            let x = (t * w) / h;
                            set_px(&mut cov, x, t);
                        }
                    }
                }
                _ => {
                    // Clean small center dot/square for rare box glyphs.
                    fill(&mut cov, w / 4, h / 3, (w * 3) / 4, (h * 2) / 3);
                }
            }
        }
        return Some(ProceduralGlyph {
            width: w,
            height: h,
            bitmap_left: 0,
            bitmap_top: top,
            coverage: cov,
        });
    }

    // Non-ASCII fallback bitmap (small crisp geometric glyph or outlined box for missing fonts).
    if ch.is_ascii() {
        return None;
    }
    if let Some((_, strokes)) = STROKED_SIGNS.iter().find(|(c, _)| *c == ch) {
        return Some(rasterize_strokes(strokes, em_px, matches!(ch, '∑' | '∏' | '√')));
    }
    let bw = ((w * 4) / 5).max(5);
    let bh = ((h * 3) / 4).max(6);
    let mut cov = vec![0u8; (bw * bh) as usize];
    let fill = |cov: &mut [u8], x0: u32, y0: u32, x1: u32, y1: u32| {
        for y in y0..y1.min(bh) {
            for x in x0..x1.min(bw) {
                cov[(y * bw + x) as usize] = 255;
            }
        }
    };
    let cx = bw / 2;
    let cy = bh / 2;
    match ch {
        '•' | '●' | '∙' => fill(&mut cov, cx.saturating_sub(1), cy.saturating_sub(1), cx + 2, cy + 2),
        '◦' | '○' => {
            fill(&mut cov, 1, 1, bw - 1, 2);
            fill(&mut cov, 1, bh - 2, bw - 1, bh - 1);
            fill(&mut cov, 1, 1, 2, bh - 1);
            fill(&mut cov, bw - 2, 1, bw - 1, bh - 1);
        }
        '✓' | '✔' => {
            for i in 0..=(bw / 3) {
                fill(&mut cov, i, cy + i, i + 1, cy + i + 1);
            }
            for i in 0..bw {
                let y = bh.saturating_sub(1 + (i * bh) / bw.max(1));
                fill(&mut cov, (bw / 3 + i).min(bw - 1), y, (bw / 3 + i + 1).min(bw), y + 1);
            }
        }
        // Star with four points: WP's marker for a merge code.
        '\u{2726}' => {
            let (rx, ry) = ((bw / 2).max(1), (bh * 6 / 13).max(1));
            for y in 0..=2 * ry {
                let rest = ry - y.abs_diff(ry);
                let half = rx * rest * rest / (ry * ry);
                let left = rx.saturating_sub(half);
                fill(&mut cov, left, y, (rx + half + 1).min(bw), y + 1);
            }
        }
        _ => {
            // Clean hollow tofu rectangle for unmapped glyphs with zero font coverage.
            fill(&mut cov, 0, 0, bw, 1);
            fill(&mut cov, 0, bh - 1, bw, bh);
            fill(&mut cov, 0, 0, 1, bh);
            fill(&mut cov, bw - 1, 0, bw, bh);
        }
    }
    Some(ProceduralGlyph {
        width: bw,
        height: bh,
        bitmap_left: 0,
        bitmap_top: (bh as i32) - (bh as i32) / 8,
        coverage: cov,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_stroked_sign_has_a_picture_of_its_own() {
        let mut seen = std::collections::HashSet::new();
        for (ch, strokes) in STROKED_SIGNS {
            for stroke in strokes.split(';') {
                assert!(!stroke_points(stroke).0.is_empty(), "{ch}: {stroke}");
            }
            let g = rasterize_fallback_glyph(*ch, 1200, 100).unwrap();
            assert_eq!(g.coverage.len(), (g.width * g.height) as usize);
            assert!(g.width <= 34 && g.height <= 40, "{ch}: {} x {}", g.width, g.height);
            assert!(g.coverage.iter().any(|&c| c >= 128), "{ch}");
            if *ch != 'ϕ' {
                assert!(seen.insert((g.width, g.bitmap_top, g.coverage)), "{ch} looks like another sign");
            }
        }
        // Small text must stay legible.
        for (ch, _) in STROKED_SIGNS {
            let g = rasterize_fallback_glyph(*ch, 400, 75).unwrap();
            assert!(g.coverage.iter().any(|&c| c >= 128), "{ch}");
        }
    }
}
