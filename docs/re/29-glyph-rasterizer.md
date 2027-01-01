# WordPerfect 8.1 glyph rasterizer and screen text placement

**Implemented in `crates/wp-render/src/t1/`** (integers only), not yet exact at the small sizes; the figures are in section 0.1 and the rules found while writing it in section 9. `FontCatalog` uses it only when `WORDEXACT_RASTERIZER=wp` is set; FreeType remains the default until the small sizes match.

Status words: **verified** = the test implementation or a measurement agrees with the running WP 8.1 for all cases listed; **read** = taken from reading the program, exercised by the glyph tests but not isolated in an experiment of its own; **open** = not solved.

No program text, font data or bitmaps are contained here. The behaviour was found first with synthetic fonts, then by reading the reference binary (the rasterizer is identical in the screen and print programs).

## 0. Result

Bitmaps taken from WP's own PostScript output (300 dpi, Type 3) against the test implementation. A match means the same rows, columns and position relative to the origin.

| test | faces | sizes | match |
|---|---|---|---|
| base set, 94 ASCII glyphs | 5 | 6 | **2820 / 2820** |
| every readable installed face (the 5 above included) | 319 of 320 | 3.5, 6, 8.4 pt | **89187 / 89187** |
| random faces | 30 | 3, 4, 5, 7, 9, 11, 20, 30 pt | **22560 / 22560** |
| accented letters (12 per face) | 8 | 8 | **768 / 768** |
| synthetic italic | 1 | 9 | 72 / 72 |
| large sizes, 12 glyphs | 1 | 60 to 96 pt | 60 / 60 |

Base set by face and pixel size (ppem = whole pixels per em):

| face | 12 | 14 | 16 | 25 | 33 | 50 |
|---|---|---|---|---|---|---|
| Roman-WP | 94/94 | 94/94 | 94/94 | 94/94 | 94/94 | 94/94 |
| Helve-WP | 94/94 | 94/94 | 94/94 | 94/94 | 94/94 | 94/94 |
| Courier-WP | 94/94 | 94/94 | 94/94 | 94/94 | 94/94 | 94/94 |
| Humanist 521 Condensed | 94/94 | 94/94 | 94/94 | 94/94 | 94/94 | 94/94 |
| Bitstream Arrus | 94/94 | 94/94 | 94/94 | 94/94 | 94/94 | 94/94 |

Screen: 188 of 188 fully visible text lines are pixel-identical at 60, 70, 75, 100, 110, 130, 150, 180 and 250 % (three faces, 8 to 27 pt). Three more lines were partly behind the window's scroll bar. The scroll offset at 130 and 180 % and the tie direction at 70 % were fitted (6.3).

The table above is from the scratch program of the first study. That program was not kept, so these figures cannot be run again; what can be run is section 0.1.

### 0.1 The implementation in `crates/wp-render/src/t1/` (measured 2026-12-31)

Reference: chart documents printed by live WP 8.1 (`scripts/glyph_reference.py collect`, recipe in [note 9](09-postscript-pdf-export.md), section 1); comparison: `scripts/glyph_reference.py compare` against `wp-cli glyph-dump`. Equal means the same pixels relative to the origin.

Base set, 94 ASCII glyphs, by face and pixels per em:

| face | 12 | 14 | 16 | 25 | 33 | 50 | all |
|---|---|---|---|---|---|---|---|
| Roman-WP | 93 | 91 | 91 | 94 | 94 | 94 | 557/564 |
| Helve-WP | 94 | 94 | 94 | 94 | 94 | 94 | **564/564** |
| Courier-WP | 90 | 91 | 93 | 94 | 94 | 94 | 556/564 |
| Humanist 521 Condensed | 92 | 93 | 94 | 94 | 94 | 94 | 561/564 |
| Bitstream Arrus | 92 | 94 | 94 | 94 | 94 | 94 | 562/564 |
| all | 461/470 | 463/470 | 466/470 | **470/470** | **470/470** | **470/470** | 2800/2820 (99.29 %) |

- From 25 pixels per em on every glyph of the base set is equal. The 20 differences are all in small mode (12 to 16 pixels per em) and come from the clean-up (4.4, 9.8); each is one or two pixels.
- The differing glyphs: Roman-WP `%` `6` `9` (16), `6` `@` `` ` `` (14), `@` (12); Courier-WP `a` (16), `@` `a` `s` (14), `W` `a` `e` `s` (12); Humanist `*` (14), `V` `v` (12); Arrus `%` `s` (12).

Installed faces at 3.5, 6 and 8.4 pt (14, 25 and 35 pixels per em): WP printed 279 of the 306 faces under the name the chart asked for (the full name of the metrics file), 261 of them at all three sizes; where WP substituted another face nothing was compared. 10 of the 279 are WP's own character-set faces (phonetic, multinational, Arabic, box drawing, Japanese); their ASCII codes are not the standard Latin glyphs and they were left out. For the other 269:

| pixels per em | equal |
|---|---|
| 14 | 22,175 / 23,654 (93.75 %) |
| 25 | 25,022 / 25,158 (99.46 %) |
| 35 | 25,077 / 25,158 (99.68 %) |
| all | 72,274 / 73,970 (97.71 %), 51 faces complete |

The clean-up of small sizes (4.4, 9.7) is what carries the 14-pixel row: with it left out (`glyph_reference.py compare --no-cleanup`) 20,022 of all 24,111 glyphs printed at that size are equal (83.0 %), with it 22,183 (92.0 %; both figures include the character-set faces).

At 25 and 35 pixels per em the 217 differences lie in 55 faces, mostly scripts and display faces (Charlesworth Bold 20, Flemish Script 17, Lucian 14, Embassy 10); they were not analysed.

First unexplained difference: glyphs above 400 pixels per em (100 pt at 300 dpi) come out about one pixel larger. WP does not use this rasterizer there (section 7).

## 1. Numbers

- All values are signed 32-bit fixed point, 16 fraction bits. `1 px` = 65536.
- `mul(a,b)` = a·b/65536, rounded to nearest, halves away from zero. `div(a,b)` = 65536·a/b, same rounding; overflow or b = 0 gives the largest value with the right sign.
- `round(v)` = floor(v + 1/2) to a whole pixel. Halving `>>1` always means floor.
- x to the right, y up. Pixel (c, r) covers c..c+1, r..r+1; its centre is at (c+1/2, r+1/2).

## 2. Scale and font values

### 2.1 Size (verified)
- `ppem = floor(e + 1/6)`, e = exact pixels per em. With s = size in 1/50 pt and R = dots per inch: `ppem = floor((s·R + 600) / 3600)`. So e = 12.8056 gives 12 and 12.8333 gives 13.
- `M = round(65536 · ppem / 1000)` as an integer. Device value of a font unit value v: `mul(v, M)`. Back: `inv(d) = mul(d, div(1, M))`.
- `em = 1000·M`. Hints are used only if em ≥ 4 px.
- Modes by em: **small** when 6.5 < em < 17.5 px; **dense** when em < 34 px.

### 2.2 Private values (verified by the all-faces run)
- Defaults: BlueScale 2597/65536, BlueShift 7, BlueFuzz 1.
- BlueScale is limited: let h be the tallest zone. If mul(h, BlueScale) ≥ 1, use `div(1, h) − 1/65536`.
- **StemSnap arrays: use the first literal array after the key.** Several fonts write a full array followed by PostScript that swaps in a shorter one; WP ignores that PostScript.
- If StdHW or StdVW is missing, that axis has the value 0. If StemSnap is missing, the standard width is its only entry. (A StrokeWidth value between 20 and 400 is taken as standard width for old fonts: read, no such font installed.)
- ForceBold has no effect on the bitmaps (8 faces set it).

### 2.3 Alignment zones
- Order: BlueValues pairs, then OtherBlues pairs. The first BlueValues pair and all OtherBlues are bottom zones, the others top zones.
- Each zone keeps lo, hi and their device values D(lo), D(hi).
- FamilyBlues (read, no installed font has them): each D is replaced by the nearest D of a family zone of the same type if they differ by less than 1 px.
- If there are more than two zones and D(hi) of the first is 0: a bottom zone with 1 < |D(hi)| < 1.5 px is moved to 1.5 px + 1/65536 with the same sign, so it rounds to 2.

### 2.4 Standard width tables, one per axis
Input: StemSnap values with the standard width, ascending; device widths d.
- If the standard device width is below 1.5 px, or there is only one entry: the table is just the standard width.
- Otherwise the standard width is a **master**. The other entries are classified in this order: the first, the last, then repeatedly, in the leftmost run of unclassified entries, the one whose distance (font units) to the nearer classified end of the run is largest.
  - g = device distance to the standard width (first and last entry) or to the nearer classified neighbour in device units (others).
  - If g > 0.3516 px (23040/65536) the entry is a master. Otherwise it is a **follower** with ratio q = div(0.3516, g) and limit L = mul(d, q).
- Entries above 255 px are not masters. A table without a master is not used.

Fitting a stem of font width w and device width d:
1. Equal to a master in font units: d stays.
2. Take the nearest master m in font units (the lower one on a tie). Look at the followers next to it on the side of w that are not further from w than m is; remember the limit L of the one with the smallest ratio.
3. d > D(m): if d − D(m) ≤ 0.3516 px, the result is D(m). Else, if L < d and d − D(that follower) ≤ 0.3516 px, the result is L. Else d.
4. d ≤ D(m): if D(m) − d ≤ 0.3516 px, the result is min(L, D(m)). Else t = mul(0.3516, 1 + div(d, D(m) − d)); if d < t the result is min(L, t). Else d.

### 2.5 Thin mode
S = the standard device width: the mean of both axes (floor) if both exist, else the one that exists. S' = the same mean of the widths rounded to whole pixels, each at least 1. **Thin mode** is on when S is not 0 and S' ≤ 1 px. It makes edges thinner in 4.2.

## 3. Hints

All stem work is done in font units; positions are found in pixels and converted back with `inv`.

### 3.1 A stem outside the zones (all vertical stems)
Edges lo, hi; w = hi − lo; half = w>>1; centre c = lo + half; f = fitted device width; n = max(1, round(f)).
- n even: device centre = round(mul(c, M)). n odd: floor(mul(c, M)) + 1/2.
- New centre = inv(device centre). The stem is **free**.

### 3.2 A horizontal stem in a zone
Try all zones in order, first exactly, then widened by BlueFuzz. The edge tested is lo for a bottom zone and hi for a top zone; it matches when it lies in the (widened) zone. An edge within BlueFuzz of a zone border is set to that border (lo border first, then hi).
- Top zone, |round(D(zone lo))| < |round(mul(BlueScale, zone hi))|: overshoot is suppressed and the edge goes to round(D(zone hi)).
- Otherwise the flat border is zone hi for a bottom zone and zone lo for a top zone. Start with p = round(D(flat)). With o = distance of the edge from the flat border, if o is not 0: x = mul(o, M); if o ≥ BlueShift, subtract t = mul(o, BlueScale) − 1/2 px, limited to ±32767/65536. Move p outwards by round(x).
- Device centre = p ± n/2 towards the glyph. New centre = inv. The stem is **locked**.

### 3.3 Drawn half width
R = round(f), d = unfitted device width. If R > 1 and R − 5/16 ≤ d ≤ R − 1/8: keep the original half width. Otherwise the drawn width is 7/8 px if R ≤ 1, else f limited to the range R − 5/16 .. R − 1/8; new half = inv(width)>>1. A stem therefore always covers a little less than its whole number of pixels.

### 3.4 Triple stems
Each is computed by 3.1 and made locked. Sort by centre. With gaps g1, g2 between new centres: if the original outer distance is smaller than the new one use min(g1, g2), else max(g1, g2), for both gaps, starting from the first.

### 3.5 Stem list
Kept sorted by original centre, one list per axis.
- Same original centre as an existing stem: ignored.
- New centres must be in the same order as the original ones, otherwise the new stem is ignored.
- Same new centre as a neighbour (compare with the following stem first, then the one before): a locked stem beats a free one; otherwise the one with the larger original centre stays.

### 3.6 Before the first point after a hint
1. Small mode only, and only if no hint replacement has happened: for consecutive stems whose new centres are closer than 1.5 px: move the second up by 1 px if it is free and it is the last or stays at least 1.5 px below the next one; else move the first down by 1 px if it is free and it is the first or stays more than 1.5 px above the one before.
2. Each stem gives two edges: centre − half → new centre − new half, and centre + half → new centre + new half.
3. If an edge lies before its predecessor in original order, both go to the mean (sum of the two halves, each floored) and their new values shift by the same amounts.

Mapping a coordinate v: below the first edge or with one edge, shift like the first; above the last, shift like the last; between, new + mul(slope, v − edge), slope = div(new difference, original difference). If v − edge is a multiple of 1/2 unit below 4096 units, the product is taken as floor(k·slope/2), k = number of half units. No stems: unchanged. Control points of curves are mapped too. Then multiply by M.

Hint replacement clears both lists. If step 1 had moved a stem, the glyph is started again with step 1 switched off.

### 3.7 Flex
Seven points: reference r, controls a b, middle m, controls c d, end e, all after hinting, in font units; r0, m0 the unhinted reference and middle. Work on the axis k where |r − m| is larger. Height h in 1/100 px (first operand).
- If e and m differ on axis k: t = |div(r − e, m − e)|. If |mul(round(m0 − r0), M)| < h/100 px: m = r (both coordinates), and a, b, c, d on axis k become e + mul(value − e, t).
- Then if |m − r| > 66/65536: q = round(mul(round(m − r), M)), at least 1 px in size with its sign. y = mul(r, M) − 1/2 + q. If y has a fraction, replace it by 2·floor(y) + 1 − y. Add 1/2. Shift b, m, c on axis k by inv(y) − m.
- If e equals m in x or in y after this: one straight line to e. Otherwise two curves.

### 3.8 Accented letters (seac) (verified)
The base and the accent are rasterized separately, each with its own hints and side bearing. The accent bitmap is moved by whole pixels: x = round(mul(adx − asb + sbx, M)), y = round(mul(ady, M)). The two are combined by OR.

## 4. Outline to pixels

### 4.1 Curves
- Tolerance T: 0.75 px up to 8 px per em, 1.5 px from 50 px per em, between them 0.75 + (em − 8)/56 (factor 19173961 / 2^30, rounded).
- If the bounding box of the four points is 127 px or more in one direction, halve the curve first at full precision, repeatedly.
- Subtract the lower left corner of the bounding box and keep 8 fraction bits (floor). T likewise, at least 8/256.
- For the point differences d1, d2, d3 from the start, a piece is flat when in x and in y |d3 − 3·d1| < T and |d3 − (d2 + floor(d2/2))| < T. Otherwise split in the middle (each mean floored), first half first, at most 6 pieces on the stack.
- Each piece gives a line to its end. The last end is the exact end point.

### 4.2 Crossings and filling
- Each contour is closed; contours with fewer than 3 lines are dropped.
- A vertex y exactly on a pixel centre is raised by 1/65536.
- For each line, k = div(dx, dy). First crossing x = x0 + mul(k, first centre row − y0), then add k per row. Crossing lines at both ends of the range count.
- Sort crossings in a row by x (equal ones in order of creation) and pair them: even-odd rule.
- Thin mode: the left edge moves right and the right edge moves left by an amount that depends on |k|: below 0.1317: 1/16; below 1.3032: 0.2929; below 2.4142: 0.3660; below 7.5957: 0.4342; else 1/2 px (exactly 4096, 19195, 23988, 28454, 32768 of 65536; limits 8629, 85408, 158218, 497795). If S > 1 px multiply by 2·S − 1, at most 1 px. If the edges meet or cross, both go to the mean of their original positions, the right one 1/65536 further.
- Span: columns round(left) up to but not including round(right). If empty, the one column floor((left + right)/2).

### 4.3 Closing gaps
Needed because spans of neighbouring rows, or thin nearly horizontal parts, may not touch. Work on the closed list of crossings and vertices of each contour. In sizes with em ≥ 34 px a vertex is kept only where the x or y direction changes, and that affects this step, so both forms are needed.

For every crossing note from its neighbours on the contour (skipping vertices): the neighbour that lies in the row below, whether a neighbour lies above, and, for two neighbours in the same row, at the left one the direction to the right one.

Go through the rows from top to bottom, spans from left to right, with l, r the ends of a span and l', r' the crossings they lead to in the row below:
- l has none, r has one: test the span of r against the span of r'.
- l' is not a left end, or r' is not the right end belonging to l': test l with l', then r with r'.
- Otherwise test the two spans once.
- Test: if the pixel columns of the two spans do not overlap and do not follow each other directly, fill the columns between them (below).
- Then for l and r: if the contour joins it to a crossing further right in the same row, and that pair is not simply one span (left end to right end), fill the columns between the end of the first span and the start of the second. Columns already covered by the spans that both sides reach, in the row on the side where the joining outline runs, are left out.

Filling a column c between a first and a last column, moving from the first to the last:
- x = c + 1/2. Take the outline piece that joins the two crossings and its height y1 where it crosses x (with several, the lowest when the gap is filled from the upper span on the left, the highest in the mirrored case; the next one is a candidate for the other side).
- Among the other outline pieces between the same two rows take the nearest piece that bounds the same ink on the other side: height y2.
- The pixel row is floor((y1 + y2)/2).
- If in that row the span at either end of the first piece ends directly beside c, extend it by the column. If not, stop, and do the remaining columns from the last one backwards. In that second pass also try the second piece, and if nothing is adjacent insert a new one-pixel span. The new span becomes part of the contour (from the piece with the height nearer to the row centre), so later steps see it. Nothing is inserted if one end of the piece already covers the pixel.

Extrema: for each local minimum in x (a value exactly on a pixel centre counts as just right of it) take the further left of the two spans next to it on the contour, and add the columns from there out to round(x min), nearest first, in the row floor of the mean of the two heights where the contour crosses the column centre. Local maxima are the mirror image, out to but not including round(x max). These always insert.

### 4.4 Clean-up in small mode
Removes corner pixels that make strokes look heavy where two spans touch. It looks at pairs of touching pixels (P in one span, Q in the other, neighbours in the same or the next row).

**Pairs, top row first, spans left to right:** first all spans of a row that touch or overlap their right neighbour and are not joined to it by the contour; then row by row: spans joined along the row against the spans of the adjoining row, and white gaps that close from one row to the next, where the two ends facing the gap are compared. The pair is the last pixel of the left span and the first of the right span; for spans in different rows that overlap, the shared column, but only if it is the end of one of them.

**Neighbourhood of P:** the 8 positions, numbered clockwise from the upper left: 0 upper left, 1 up, 2 upper right, 3 right, 4 lower right, 5 down, 6 lower left, 7 left; the sum of 2^position over neighbours that belong to the same stroke, that is, spans reached from P's span along the contour in the rows above and below, and in the same row. Pixels already removed in this step still count. If the stroke cannot be followed without doubt (it branches, or an end is missing) nothing is done.

**Normal form:** turn the pattern in quarter turns (two positions each) to the smallest value, looking only at turns that bring a set bit round. Turn the direction from P to Q by the same amount. If the normal value is 1 or 2 but no neighbour is left when removed pixels are not counted, nothing is done.

**Actions.** "Direction" is that to Q after turning. "remove p" takes P away; "move p to n" moves P one pixel to position n (turned back). p is the priority.

| neighbours of P | direction to Q: action |
|---|---|
| 0 | 2, 3: move 40 to 7, then remove 24. 4: move 40 to 7, then move 40 to 1, then remove 24. 5, 6: move 40 to 1, then remove 24 |
| 1 | 3, 7: remove 10. 4, 5, 6: remove 24 |
| 0,1 | 3: remove 6. 4, 5, 6: remove 20 |
| 0,2 | 4, 5, 6: move 32 to 1 |
| 1,2 | 4, 5, 6: remove 20. 7: remove 6 |
| 0,1,2 | 4, 5, 6: remove 18 |
| 0,3 | 5: move 14 to 1. 6: move 36 to 1 |
| 1,3 | 5, 7: remove 8. 6: remove 22 |
| 0,1,3 | 5: remove 8. 6: remove 22 |
| 1,2,3 | 5, 7: remove 4. 6: remove 18 |
| 0,1,2,3 | 5: remove 4. 6: remove 18 |
| 1,4 | 6: move 36 to 3. 7: move 14 to 3 |
| 0,1,4 | 6: move 36 to 3 |
| 0,1,2,4 | 6: move 36 to 3 |
| 0,3,4 | 6: move 36 to 1 |
| 1,3,4 | 6: remove 22. 7: remove 8 |
| 0,1,3,4 | 6: remove 18 |
| 1,2,3,4 | 6: remove 18. 7: remove 4 |
| 0,1,2,3,4 | 6: remove 18 |

**Choice:** make the list for P (seen towards Q) and for Q (seen towards P). Compare the first priorities. The higher one is tried; if it cannot be done, drop it and compare again. If equal and not zero, add 1 to all priorities of the lower pixel, or in the same row of the right pixel. Stop after one success or when both lists are empty.

**When an action is possible:**
- Remove: P is the first pixel of its span and none was removed there, or the last and none was removed at that end. Each span end loses at most one pixel.
- Move left or right: P is the whole span, is not in the outermost column on that side, and the target and the three pixels beyond it are white.
- Move up or down: not in the outermost row, target and the three pixels beyond it white, P removable, and P has a diagonal neighbour on that side whose span can be extended to the target column. A span end that lost a pixel may be reopened for this.

## 5. Synthetic styles (verified on University Roman, which has no bold or italic)

### 5.1 Italic
- Sheared before rasterizing: device x = mul(x, M) + mul(y, C), C = round(ppem · 15.2961) (0.2334 per unit; the factor fits 9 sizes, the exact constant lies in 0.23338 .. 0.23341).
- All hints stay in use; they are applied in font units before the shear.
- The mode decisions and T use a longer em: em + mul(1000·C, 22046/65536). So 33 pixels per em already counts as more than 34.

### 5.2 Bold on screen
- W = bitmap width, B = 8·ceil(W/8), m = max(1, floor(B/20)).
- Smear the glyph to the right by 0..m pixels inside a bitmap B wide (what passes the right border is lost), then draw this bitmap at x − 1 and at x, combined by OR.
- Checked on W = 5 to 135, m = 1 to 6.
- In WP's PostScript output this face is **not** emboldened: the bitmaps are those of the regular face. Bold italic is then the same as italic.
- Advances do not change.

## 6. Screen placement

### 6.1 Zoom (verified for 24 values from 50 to 400 %)
WP does not use the requested zoom exactly.
- `q = floor(1200/zoom% + 1/2)` WPU per pixel, a whole number. 100 % = 12, 75 % = 16, 150 % = 8, 110 % = 11, 130 % = 9 (that is 133 %), 180 % = 7 (171 %). So 115, 120 and 125 % look the same.
- `r = floor(1200/q)` pixels per inch: 109 at 110 %, 133 at 130 %, 171 at 180 %, 70 at 70 %.
- Vertical positions use q, horizontal text positions and the font size use r. Every zoom is rasterized again at its own ppem = floor((s·r + 600)/3600); bitmaps are never scaled.

### 6.2 Vertical (verified, 72 lines at 75, 100, 200 %, and all lines of section 0)
Y = top of the line from the top of the page, A = ascent, both in WPU (appendix).
- Baseline = round(Y/q) + round(2·A/q) − round(A/q). The last two terms are not the same as round(A/q).
- Rows from round((Y + line height)/q) on are not drawn: descenders are cut there.

### 6.3 Horizontal (verified)
- Advances are whole WPU per character ([note 27](27-line-breaking.md), section 1).
- In a run that starts at p0, a glyph at p is at start + round((p − p0)·r/1200).
- A run ends at an attribute change. The next run starts at start + round(length of the run · r/1200): the rounded lengths add up (1986 of 1986 glyphs at 100, 150 and 200 %). 
- Words marked by the spelling checker also start runs (the shifts seen fit, but the rule above was not checked for them separately).
- When the view is scrolled sideways, the scroll offset in WPU is subtracted before the first run is rounded. Offsets of 1083 WPU at 130 % and 1081 WPU at 180 % explain the data; how WP chooses them was not studied.
- Exact halves round up, except at 70 %, where they round down in the test. Reason not known.
- **Glyph bitmaps are copied opaquely**: the bounding box of a glyph erases what the previous glyph left there. With OR or XOR 40 to 50 of about 190 lines have wrong pixels, with copying none.

### 6.4 Underline, strikeout (verified for 6 to 72 pt, 100 to 200 %)
Rows are counted from the baseline, 0 = first row below it. Lines are 1 px thick at every size and zoom tested and run from the start column of the run to the start column of the next run, inclusive.
- Underline: row 1. Double underline: rows 1 and 3. Rows outside the line (6.2) are not drawn, so at 6 pt and 100 % there is no underline.
- Strikeout: **open.** One row above the baseline at a height that depends only on ppem and face. For Helve-WP: 8→3, 11..15→4, 16..18→5, 19..21→6, 22..23→7, 24..29→8, 30..31→9, 33→10, 36→11, 39..41→12, 44→13, 50→15, 61→18, 72→21, 83→24, 100→29. round(0.0984·s/q) is right in 50 of 64 cases and never more than 1 px off.

### 6.5 Table rules (measured on one table, rule width 12 WPU)
- Inner and top rules start at round(y/q), y from the page edge. The bottom and right rules end at the rounded outer edge.
- Thickness by q: 24 to 9 → 1; 8, 7, 6 → 2; 5 → 3; 4 → 4; 3 → 5. No formula is claimed.
- Graphics lines were not tested.

## 7. Open points
- More than 400 pixels per em: WP uses another path. Glyphs are about 1 px larger; not studied.
- Fonts with LanguageGroup 1 use an extra pass that spaces stems evenly; FamilyBlues; font matrices other than 1/1000; rotated text. No installed font or test covers them.
- One face (infr011n) could not be read by the test's font library and was not compared.
- Outline, shadow, small caps and superscript glyphs were seen but not measured.
- Strikeout height, scroll offset, 70 % ties, rule thickness formula: see 6.

## 8. Suggested tests
- Synthetic Type 1 fonts of our own (rectangles, a round letter, a flex serif, a seac) with expected bitmaps computed from this text.
- With a local `reference/` directory: compare against WP's PostScript output as in section 0. Do not store the bitmaps in the repository.

## 9. Rules found while writing the implementation

Each rule was found by comparing with WP's bitmaps (section 0.1); "holds for" names the evidence. They complete or correct the sections named.

### 9.1 Characters and glyphs (holds for the base set)
- Printed Latin text takes the glyph names of Adobe's StandardEncoding for the codes 33 to 126. So 39 and 96 are `quoteright` and `quoteleft`; `quotesingle` and `grave` do not match WP's bitmaps.

### 9.2 Charstrings (holds for the base set from 25 pixels per em)
- All coordinates are taken absolute, the left side bearing included; the bitmap's origin is the glyph origin, without separate rounding of the side bearing.
- A stem is its two edges in ascending order, whatever the sign of its width. Stems of width -20 and -21 are treated like any other stem of that width; no special rule was needed.
- Horizontal stems that no zone holds are placed by 3.1 with the horizontal width table.
- Numbers are fixed point with 16 fraction bits throughout; `div` rounds as in section 1. `dotsection` has no effect. Every contour is closed.
- Hint replacement empties both stem lists; the stems that follow build new ones (3.6).
- BlueScale and other decimal values are rounded to the nearest 1/65536.

### 9.3 Scan conversion (to 4.1, 4.2)
- A line gives a crossing for every row whose centre lies strictly between its two ends (after 4.2's raising of vertices).
- The first crossing of a line is computed at the row nearest its start point; the others follow in the direction of the line by adding or subtracting k.
- Flattening: a piece that is not flat is split only while at most four other pieces wait; otherwise it is taken as flat.

### 9.4 Thin mode moves the crossings themselves (corrects 4.2, 4.3)
- The moved position of a crossing (4.2) is not only used for its span. It replaces the crossing in the closed list of vertices and crossings that 4.3 works on; the vertices stay where they are.
- All heights of 4.3 are measured on that list: straight lines between neighbouring points of the list, crossings at the height of their row centre.
- Consequences seen in WP's bitmaps and reproduced by this: the pixel of a filled column lands a row lower or higher than the unmoved outline would give (Courier-WP at 25 and 33 pixels per em); at the square end of a horizontal bar the corner vertices stand out beyond the moved crossing between them, each is an extremum of its own, and the end can get a pixel in two rows.
- The multiplier 2·S - 1 for S > 1 px applies as written (Courier-WP at 33 pixels per em, S = 1.17 px).

### 9.5 Closing gaps (to 4.3)
- Order: rows from top to bottom, spans from left to right; for each span first the tests against the row below, then the joins along its own row.
- A filled column that lies directly beside the span at either end of the tested piece becomes part of that span, and later tests see the longer span. This is what keeps a column from being filled twice in two rows (a lower test finds the spans already following each other).
- y1 is the height of the list between the two crossings at the column centre; if the list does not pass the column centre between them, the nearest passage before or after them on the same contour is taken.
- y2: all heights at which any contour list passes the column centre are sorted and paired from the bottom (even-odd); y2 is the partner of y1.
- A join along a row: the columns between the two spans are filled, except those already covered in the neighbouring row on the side where the joining outline runs.
- From 34 pixels per em the list keeps a vertex only where the sign of the x step or of the y step changes (needed for Arrus `g` at 50 pixels per em).

### 9.6 Extrema (to 4.3)
- Candidates are the vertices of the list. A vertex is a minimum when no neighbour in the list lies further left and at least one lies further right; for a neighbouring crossing its position before thin mode counts. Maxima likewise.
- The columns run from round(x of the vertex) to the start of the span that reaches further left of the two spans next to the vertex on the contour (for maxima: from the end of the one that reaches further right up to, not including, round(x)).
- The two heights are the first passages of the column centre going back and going forward along the list from the vertex.
- The spans are taken as the gap pass and earlier extrema left them (9.5), and the vertices of a contour are taken against the direction of the contour. With the other direction Courier-WP `2` at 33 pixels per em gets a pixel too many.

### 9.7 Clean-up as implemented (to 4.4)
The table, the normal form, the priorities and the conditions for removing and moving are those of 4.4. What 4.4 leaves open was filled in as follows; this part is **not exact** (section 0.1).
- Pairs: first, row by row from the top, neighbouring spans of a row that touch or overlap and are not joined by the outline. Then, row by row from the top, every span against every span of the row below that it touches: at a corner the two corner pixels; with shared columns the first shared column and, if different, the last.
- Stroke of a span: the spans joined to it along its row (repeatedly), and the spans of the rows above and below joined to any of these.
- Two touching spans of neighbouring rows also count as joined when the point where they meet (the shared corner, or the middle of the shared edge) lies inside the outline. Without this the top of a stem under a bar, or an arch running into a stem, is taken for a stroke end and loses a pixel (`T`, `m`, `a`, `d`, `K`).
- The rule of 4.4 that nothing is done when a stroke cannot be followed is not implemented.
- Known open case: Roman-WP `6` at 16 pixels per em. WP moves the pixel right of the bowl's top down by one; this needs the stroke of that pixel not to contain the span above the bowl, although the rule above puts it there. Limiting the stroke to the spans joined to the span itself repairs this glyph and others of Roman-WP but breaks more elsewhere: 1,386 instead of 1,390 of the 1,410 small glyphs of the base set.

### 9.8 Screen placement (to section 6), checked on the window captures of the 14 fixtures at 100 %
Coinciding ink pixels with WP's window, of 95,994 (Corel fonts):

| drawing | glyphs by FreeType | glyphs by `t1` |
|---|---|---|
| before (every glyph rounded from the page edge) | 61,098 (63.6 %) | 67,349 (70.2 %) |
| run rule of 6.3 | 62,294 | 69,407 |
| run rule and underline rows of 6.4 | 63,346 (66.0 %) | 70,458 (73.4 %) |

The `t1` column was measured before the clean-up of 9.7 existed; with it the last figure is 70,449. With the bundled free fonts and without Corel's files (what users get) the last row reads 61,184 (63.7 %) and 64,394 (67.1 %). WP's text cursor (20 pixels) is part of every capture and can never coincide.

- The run rule and the underline rows are in use for all text. A jump in a line (tab, indent) starts a run rounded from the page edge; that case is not in 6.3 and was not measured separately.
- With both and `t1`, the first line of `minimal_hello` (bold, regular and italic Roman-WP, 12 pt) is equal to WP's window pixel for pixel: 428 of 428. In the second line 182 of 204 coincide: two letters stand one pixel further left than in WP, which comes from the advance widths of the layout, not from the rule.
- The baseline formula of 6.2 was tried with the ascent of wordexact's layout: 269 pixels fewer in total (`phase2_gate` +443, two fixtures with tables and several fonts -710). It is not in use; the line tops and ascents of the layout have to agree with the appendix first.
- Cutting rows at the bottom of the line (6.2) changed -28 pixels and the opaque copy (6.3) -5; neither is in use, and neither could be confirmed or refuted on these captures.
- Review check with a document of its own (Roman-WP at 36, 12 and 20 pt, 100 %, live window): underline rows and their first and last columns equal WP's at all three sizes, and the 12 pt line with bold, italic and underlined runs coincides in 1,374 of WP's 1,393 ink pixels. The cut of 6.2 is real there: in a 12 pt line WP leaves the row of the second line of a double underline (row 3) empty and ends the descenders of `g`, `j`, `q`, `y` one row earlier, while wordexact draws both. At 36 and 20 pt wordexact's baseline is one row off WP's (above at 36 pt, below at 20 pt), the underline with it. Glyphs at sizes not used while writing (21, 29, 37, 41, 58, 100, 200, 375 pixels per em; eight faces): 5,827 of 5,828 equal; at 10 pixels per em 719 of 752.
- Not done: zoom steps (6.1), strikeout (6.4), bold smear (5.2; `t1::synth::smear_bold` exists, no face of the fixtures needs it), table rules (6.5).

## Appendix: line height and baseline

### A.1 Height of a line with one face (verified)
- Proportional: `s/3 + 24`. Fixed pitch: `s/3`.

### A.2 Baseline (verified for 4 faces x 5 sizes)
With `E = s/3`, `r(v) = floor(v*s/3000 + 1/2)`, `C` = cap height and `D` = descender depth of the face in 1/1000 em:

    x       = E - r(C) - r(D)
    descent = r(D) + ceil(x/2) - 12      (proportional)
    ascent  = E + 24 - descent

The top of the line plus `ascent` is the baseline. It is cap height, not ascender, that fits.

Ascent at sizes 500/600/720/1200/3000:

| face | WP | formula |
|---|---|---|
| Roman-WP (662, 210) | 156 181 210 326 762 | equal |
| Humanist 521 Condensed (683, 227) | 157 182 211 327 764 | equal |
| Bitstream Arrus (729, 289) | 156 180 209 324 756 | equal |
| Helve-WP (718, 207) | 161 187 217 338 791 | equal |
| generic Times | 157 181 211 327 764 | equal with C - D = 457 |
| generic Univers | 162 187 217 339 794 | equal with C - D = 516 |
| Courier (line = s/3) | 114 137 165 275 687 | **not** explained by Courier-WP's 564/154 without the 12; use the values |

### A.3 Mixed faces and sizes
- Line height = largest ascent + largest descent (verified). Hence a line that mixes regular with bold, italic or bold italic of generic Times is a little higher than either alone.
- Values for generic Times, regular (a), bold (b), italic (i), bold italic (bi):

| s | one face | a+b | a+i | a+bi | b+i | b+bi | i+bi |
|---|---|---|---|---|---|---|---|
| 400 | 157 | 158 | 159 | 161 | 158 | 160 | 159 |
| 500 | 190 | 191 | 192 | 194 | 191 | 193 | 192 |
| 550 | 207 | 209 | 210 | 212 | 208 | 210 | 209 |
| 700 | 257 | 259 | 260 | 263 | 258 | 261 | 260 |
| 900 | 324 | 325 | 328 | 330 | 327 | 329 | 326 |
| 1200 | 424 | 427 | 429 | 434 | 426 | 431 | 429 |
| 2000 | 690 | 694 | 698 | 705 | 694 | 701 | 697 |
| 3000 | 1024 | 1029 | 1036 | 1046 | 1031 | 1041 | not measured |

- **Open:** no C/D pair for the bold and bold italic faces reproduces this table with A.2 (searched C 400..899, D 50..399). Use the table, or measure the ascents of these faces directly.
- Installed Type 1 faces and generic Univers showed no such increase.
- Relative sizes at 12 pt: large 264, very large 324, extra large 424, small alone 184, superscript alone 144. A smaller run in a normal line does not change the line. WP-set characters (bullets, dashes, Greek, math) do not change it either.
