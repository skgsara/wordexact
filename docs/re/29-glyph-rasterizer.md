# WordPerfect 8.1 glyph rasterizer and screen text placement

**Implemented in `crates/wp-render/src/t1/`** (integers only). Every glyph that could be compared is equal to WP's: the figures are in section 0.1. Sections 4.2 to 4.4 and 9.3 to 9.7 were written from bitmaps and are kept as the record of that study; **section 10 restates the whole fill stage (crossings, thin mode, closing gaps, extrema, clean-up) as the program does it and is what the code follows.** Section 11 says how WP was made to print the free fonts of this repository, whose bitmaps are committed as test data.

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

### 0.1 The implementation in `crates/wp-render/src/t1/` (measured 2027-01-01)

Reference: chart documents printed by live WP 8.1 (`scripts/glyph_reference.py collect`, recipe in [note 9](09-postscript-pdf-export.md), section 1); comparison: `scripts/glyph_reference.py compare` against `wp-cli glyph-dump`. Equal means the same pixels relative to the origin.

Base set, 94 ASCII glyphs, by face and pixels per em (in brackets the figures of 2026-12-31, before section 10):

| face | 12 | 14 | 16 | 25 | 33 | 50 | all |
|---|---|---|---|---|---|---|---|
| Roman-WP | 94 (93) | 94 (91) | 94 (91) | 94 | 94 | 94 | **564/564** (557) |
| Helve-WP | 94 | 94 | 94 | 94 | 94 | 94 | **564/564** |
| Courier-WP | 94 (90) | 94 (91) | 94 (93) | 94 | 94 | 94 | **564/564** (556) |
| Humanist 521 Condensed | 94 (92) | 94 (93) | 94 | 94 | 94 | 94 | **564/564** (561) |
| Bitstream Arrus | 94 (92) | 94 | 94 | 94 | 94 | 94 | **564/564** (562) |
| all | 470/470 (461) | 470/470 (463) | 470/470 (466) | 470/470 | 470/470 | 470/470 | **2820/2820** (2800) |

The same five faces at 35 pixels per em: 470/470.

Installed faces at 3.5, 6 and 8.4 pt (14, 25 and 35 pixels per em): WP printed 279 of the 306 faces under the full name of the metrics file and 16 more under the name it lists them by (section 11.4); 11 were not printed. 10 of the 295 are WP's own character-set faces (phonetic, multinational, Arabic, box drawing, Japanese); their ASCII codes are not the standard Latin glyphs and they were left out. For the other 285 (in brackets the 269 of 2026-12-31 with the implementation of that day):

| pixels per em | equal | 2026-12-31 (269 faces) |
|---|---|---|
| 14 | 25,053 / 25,064 | 22,175 / 23,654 |
| 25 | 26,641 / 26,662 | 25,022 / 25,158 |
| 35 | 26,641 / 26,662 | 25,077 / 25,158 |
| all | 78,335 / 78,388, 278 faces complete | 72,274 / 73,970, 51 faces |

None of the 53 that are left is a difference of the rasterizer:
- 41 are characters the face does not have, for which WP prints a glyph of another face and wordexact's dump prints nothing: Bell Centennial Address `%` `[` `\` `]`, Charlesworth Bold `"` `#` `<` `=` `>` `@` `\` `^` `|` `~`, OCR-A `_` `` ` `` `~` (each at every size printed).
- 12 are code 39 in four of WP's symbol faces (Greek Century, Greek Courier, Hebrew David, Math Extended), where the code does not mean `quoteright`.

So every glyph that a face has and that WP printed from it is equal: 78,335 here and 3,290 in the base set.

The free fonts bundled in this repository, printed by WP (section 11): **7,896 of 7,896** (12 faces, 94 glyphs, 12, 14, 16, 25, 33, 35 and 50 pixels per em). These faces were never looked at while the rules were found. Before section 10 the figure was 7,769 (all 127 differences at 12 to 16 pixels per em). The bitmaps are committed and `cargo test` compares them (`crates/wp-render/tests/wp_glyphs.rs`).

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
- ForceBold has no effect on the bitmaps (8 installed faces set it; a copy of a free font with `ForceBold true` gives WP's bitmaps of the unchanged font, 658 of 658).

### 2.3 Alignment zones
- Order: BlueValues pairs, then OtherBlues pairs. The first BlueValues pair and all OtherBlues are bottom zones, the others top zones.
- Each zone keeps lo, hi and their device values D(lo), D(hi).
- FamilyBlues and FamilyOtherBlues (**verified** on a copy of a free font with family zones 3 to 7 units beside its own, 7 sizes, 658 of 658 glyphs; no installed font has them): the family zones are typed like the font's own (first FamilyBlues pair and all FamilyOtherBlues bottom). For each zone, D(hi) is replaced by the nearest D(hi) among the family zones of its type if that is less than 1 px away, and D(lo) likewise by the nearest D(lo); the two are judged separately.
- Only when family zones exist, hints are in use and the standard horizontal device width is below 1 px (or there is none): for the top zones in order, up to the first bottom zone, with d = D(hi): if the middle between d and d minus the standard width lies in the same pixel as d, and d is more than 1/8 px from a whole pixel, d becomes floor(d) + 1 px. (Read; the verified copy meets the condition at 12 and 14 pixels per em.)
- These two steps come before the next one.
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
Checked again with the implementation: 12 accented letters at 14, 25 and 50 pixels per em in 11 faces, 396 of 396 equal; 8 of the faces build them with `seac` (288), the other three have outlines of their own.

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
*Superseded by section 10.3 and 10.4; kept as the record of the first study.*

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
*The table, the normal form, the priorities and the conditions are right; the pairs and the "same stroke" rule are stated exactly in section 10.5 to 10.7.*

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

Checked again with the implementation, on copies of free fonts under family names that have no italic or bold face (section 11): the italic attribute gives the slant of 5.1 (a serif and a fixed-pitch face, 7 sizes from 12 to 50 pixels per em: 1,316 of 1,316 glyphs equal, and 658 of 658 on the copy with family zones); the bold attribute gives, in print, the bitmaps of the regular face (658 of 658), as 5.2 says. The smear of 5.2 exists only on the screen and was not checked again.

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
- **Small bold letters of Courier-WP, which has a bold face of its own, are drawn twice, at x - 1 and at x**, upright and italic, below 22 pixels per em: seen at 10, 11, 12, 13, 14, 15 and 15.5 point at 100 %, not at 16, 16.5, 17, 18 and 20. Roman-WP, Helve-WP and Arrus Bold from 6 to 14 point are not. wordexact does it for every bold face of one width; only Courier-WP was looked at.

## 6. Screen placement

### 6.1 Zoom (verified for 24 values from 50 to 400 %)
WP does not use the requested zoom exactly.
- `q = floor(1200/zoom% + 1/2)` WPU per pixel, a whole number. 100 % = 12, 75 % = 16, 150 % = 8, 110 % = 11, 130 % = 9 (that is 133 %), 180 % = 7 (171 %). So 115, 120 and 125 % look the same.
- `r = floor(1200/q)` pixels per inch: 109 at 110 %, 133 at 130 %, 171 at 180 %, 70 at 70 %.
- Vertical positions use q, horizontal text positions and the font size use r. Every zoom is rasterized again at its own ppem = floor((s·r + 600)/3600); bitmaps are never scaled.

### 6.2 Vertical (verified, 72 lines at 75, 100, 200 %, and all lines of section 0; restated in 9.10; cases at 75 and 150 % where it does not hold in 9.11)
Y = top of the line from the top of the page, H = its height, A = its ascent, D = H - A its descent, all in WPU (appendix).
- Baseline row = round(Y/q) + round(H/q) - round(D/q): the line's height and its descent are rounded to pixels on their own. (First written as round(Y/q) + round(2·A/q) - round(A/q), which is the same number for the proportional faces it was fitted on and wrong for a fixed-pitch line, 9.10.)
- Rows from round((Y + H)/q) on are not drawn: descenders, and the second line of a double underline, are cut there.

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
- Strikeout: as long as the underline, one pixel thick. Its row (rule of 2027-01-02, read from 85 sizes from 6 to 48 point in each of Roman-WP, Helve-WP, Bitstream Arrus and Courier-WP at 100 %) depends on the pixels per em `p` and the face only, not on the text or on the place of the line. It is nearly the difference of two parts of the size, each rounded down: `floor(0.359p) - floor(0.072p)` in Roman-WP (82 of 85 sizes), `floor(0.359p + 0.3) - floor(0.074p)` in Helve-WP (76), `floor(0.376p + 0.3) - floor(0.0765p)` in Arrus (83), `floor(0.3435p + 0.5) - floor(0.0885p + 0.5)` in Courier-WP (71). wordexact has the rows as a table and the formula beyond it. With the table no pixel differs in the 66 sizes looked at of each of the three proportional faces. The table used before came from fewer sizes and was one row off at some of them.

### 6.5 Tables (rules measured on one table, rule width 12 WPU; text on two tables at 100 %)
- Inner and top rules start at round(y/q), y from the page edge. The bottom and right rules end at the rounded outer edge.
- Thickness by q: 24 to 9 → 1; 8, 7, 6 → 2; 5 → 3; 4 → 4; 3 → 5. No formula is claimed; in use as a table.
- (Restated in 9.15, which holds at all zooms.) **The first line of a cell is counted from the rule above it**: its top row is the row of the rule, plus the rule's thickness in pixels, plus the rounded top margin of the row (at 100 %: rule row + 1 + 8). Measured on 5 table rows of two fixtures (11 cell lines): rule rows 183, 214, 282, 363, 394 and baselines at 207, 238, 306, 387, 418, where round(Y/q) would give one row less in four of the five. "Rule row + round((12 + 100)/q)" fits the same data; the two differ only at other zooms. **At other zooms the rule does not hold** (measured 2027-01-01 on two fixtures with tables): without it lines in WP's rows went from 14 to 77 of 100 and 16 to 33 of 41 at 75 %, from 14 to 54 of 64 and 16 to 32 of 35 at 130 %, from 13 to 35 of 52 and 15 to 24 of 35 at 150 %, and from 13 to 26 of 31 and 11 to 23 of 24 at 200 %; at 100 % they fall from 96 to 71 and from 41 to 24. So wordexact uses it at 100 % only. The second line of a cell is an ordinary line (one case). WP's own `?Line` and the baseline in its print agree with wordexact's Y for these lines, so this is a rule of the screen only.
- Graphics lines were not tested.

## 7. Open points
- More than 400 pixels per em: WP uses another path. Glyphs are about 1 px larger; not studied.
- **LanguageGroup 1.** WP treats such a font differently: it first collects all stems of a glyph and then places them together (an extra pass; in the program the glyph is read twice). `t1` does not have this pass. On a copy of a free font with `LanguageGroup 1` added WP's bitmaps differ from those of the unchanged font in 16 to 24 of 94 glyphs at every size (524 of 658 equal); the differing glyphs are listed in the committed data (section 11). No installed font and no bundled font sets it.
- Font matrices other than 1/1000; rotated text. No installed font or test covers them.
- Flex (3.7) and triple stems (3.4) need no test of their own: among the compared installed faces 88 glyphs in 6 faces use flex and 23 glyphs in 13 faces use triple stems, and all are equal; the bundled fonts have triple stems (1 or 2 glyphs a face) and no flex.
- One face (infr011n) is not printed by WP under any name tried and was not compared.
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

### 9.7 Clean-up (to 4.4)
The first implementation guessed the pairs and the stroke of a span and was not exact (20 of 1,410 small glyphs of the base set differed). Both are now stated in section 10.5 to 10.7 and the implementation follows them; the guesses (a stroke as "spans joined by the outline", joining by a point-in-outline test) are gone.

### 9.8 Screen placement (to section 6), checked on the window captures of the 14 fixtures at 100 %
Coinciding ink pixels with WP's window, of 95,994 (Corel fonts):

| drawing | glyphs by FreeType | glyphs by `t1` |
|---|---|---|
| before (every glyph rounded from the page edge) | 61,098 (63.6 %) | 67,349 (70.2 %) |
| run rule of 6.3 | 62,294 | 69,407 |
| run rule and underline rows of 6.4 | 63,346 (66.0 %) | 70,458 (73.4 %) |

The `t1` column was measured before the clean-up of 9.7 existed; with it the last figure is 70,449. With the bundled free fonts and without Corel's files (what users get) the last row read 61,184 (63.7 %) and 64,394 (67.1 %). WP's text cursor (20 pixels) is part of every capture and can never coincide.

**Since 2027-01-01 `t1` is the default** for monochrome glyphs of Type 1 fonts (`WORDEXACT_RASTERIZER=freetype` gives FreeType; FreeType still draws other font formats, glyphs a font lacks, grey glyphs and sizes above 400 pixels per em). Measured on the same captures with the layout of that day, FreeType against the default:

| fonts | FreeType | `t1` (default) | ink drawn by wordexact, FreeType / `t1` |
|---|---|---|---|
| Corel's installed | 64,855 (67.6 %) | 72,109 (75.1 %) | 123,473 / 100,663 |
| bundled only | 64,165 (66.8 %) | 67,562 (70.4 %) | |

WP's captures hold 95,994 ink pixels; with `t1` wordexact draws 100,663 where FreeType's heavier glyphs gave 123,473. What still differs is mostly where the letters stand (advance widths, line tops, the baseline row) and what is drawn besides text, not the shape of the letters.

- The run rule and the underline rows are in use for all text. A jump in a line (tab, indent) starts a run rounded from the page edge; that case is not in 6.3 and was not measured separately.
- With both and `t1`, the first line of `minimal_hello` (bold, regular and italic Roman-WP, 12 pt) is equal to WP's window pixel for pixel: 428 of 428. In the second line 182 of 204 coincide: two letters stand one pixel further left than in WP, which comes from the advance widths of the layout, not from the rule.
- (Superseded by 9.10.) The baseline formula of 6.2 was tried with the ascent of wordexact's layout: 269 pixels fewer in total (`phase2_gate` +443, two fixtures with tables and several fonts -710). It is not in use; the line tops and ascents of the layout have to agree with the appendix first.
- Cutting rows at the bottom of the line (6.2) changed -28 pixels and the opaque copy (6.3) -5; neither is in use, and neither could be confirmed or refuted on these captures.
- Review check with a document of its own (Roman-WP at 36, 12 and 20 pt, 100 %, live window): underline rows and their first and last columns equal WP's at all three sizes, and the 12 pt line with bold, italic and underlined runs coincides in 1,374 of WP's 1,393 ink pixels. The cut of 6.2 is real there: in a 12 pt line WP leaves the row of the second line of a double underline (row 3) empty and ends the descenders of `g`, `j`, `q`, `y` one row earlier, while wordexact draws both. At 36 and 20 pt wordexact's baseline is one row off WP's (above at 36 pt, below at 20 pt), the underline with it. Glyphs at sizes not used while writing (21, 29, 37, 41, 58, 100, 200, 375 pixels per em; eight faces): 5,827 of 5,828 equal; at 10 pixels per em 719 of 752.
- Not done in that round: zoom steps (6.1), strikeout (6.4), bold smear (5.2; `t1::synth::smear_bold` exists, no face of the fixtures needs it), table rules (6.5). See 9.10 for what followed; the bold smear and the strikeout height are still open.

### 9.9 A stem without width (to 3.1, 3.3)
A vertical stem whose two edges are the same value keeps the width 0: its place is found by 3.1 as for a one-pixel stem (floor + 1/2), but 3.3 is not applied, so nothing is drawn 7/8 px wide there. Holds for the one glyph that has such a stem among the installed faces (Amelia `$`, 14, 25 and 35 pixels per em); with 3.3 applied its right side is a pixel too wide in four rows. Horizontal stems without width: no face has one, not known.

### 9.10 Screen rows and columns, second round (to section 6), 2027-01-01
Checked on the window captures of the 14 fixtures at 100 %, now that the letters themselves are WP's. Method: for each of the 152 text lines that lie fully in a capture, the vertical shift (-3 to 3 rows) at which wordexact's pixels of that line coincide best with WP's.

| drawing | lines at shift 0 | -1 | +1 | coinciding ink (of 95,994) |
|---|---|---|---|---|
| baseline rounded as one position | 141 | 5 | 5 | 72,109 |
| 6.2 as first written (2·A, A) | 140 | 0 | 11 | 71,830 |
| 6.2 with H and D | 141 | 0 | 10 | 72,383 |
| the same, cut at the line bottom, cell lines from their rule (6.5) | **151** | 0 | 0 | 73,514 |
| the same with zoom steps and strikeout length (no effect at 100 %) | 151 | 0 | 0 | 73,520 |

- The one line left (shift -3) is in `phase9_m3_old_boxes`, where the layout puts a line elsewhere.
- The five lines the first row has too low are ordinary lines (14 pt at the top of a page, lines in columns); the first form of 6.2 repairs them but puts a fixed-pitch 10 pt line (H 166, A 114 at Y 2172) in row 190 where WP has 191; with H and D it is 191.
- The ten lines then still one row high are exactly the first lines of table cells: see 6.5.
- The cut: drawing only rows above round((Y + H)/q) removes 493 of wordexact's ink pixels in these captures, of which 480 are not ink in WP. Cutting at round(Y/q) + round(H/q) instead removes nothing, so that form is not WP's.
- With the bundled fonts only the last row reads 68,341 before the zoom change (67,562 with the first row's drawing).
- In use since this round: the rows above; the caret at the column of the letter behind it (6.3) instead of the rounded page position; spelling marks at the columns and rows of their letters; strikeout as long as the underline; zoom steps of 6.1 (`ScaleRatio::from_percent`; text columns and glyph sizes use r, page geometry q); the thickness table of 6.5. Zoom steps, thickness and the caret were not compared with a live window in this round: the zoom figures are those of 6.1, and WP's own caret was not measured.
- What the layout would have to change for the rows: nothing was found. The line tops and ascents of these fixtures are WP's (`?Line` of the live program equals wordexact's Y on the two table fixtures line for line, and the ascents are the appendix's). What still differs inside a line is horizontal: with the best shift per line 74,446 of wordexact's 97,225 ink pixels in these lines coincide, 72,547 without a shift, so about 23 % of the ink stands in other columns than WP's (advance widths and justified spaces, bold and italic faces, text beside boxes).
- One number for the layout: WP's print puts the baseline of the fixed-pitch 10 pt line 117 WPU below its top; wordexact has 114 (the screen row is the same).

### 9.11 Second reading of 9.9 to 11, 2027-01-01 (reviewer's own cases on live WP)
Glyphs, all against new prints by WP:
- The 12 bundled faces at 10, 11, 13, 18, 21, 29, 41, 58, 75, 100, 150 and 300 pixels per em (2.4 to 72 pt), sizes that are not in the committed file: 13,536 of 13,536 equal. The eight Heros and Termes faces also at 375, Termes regular at thirteen sizes from 308 to 400 and Heros italic from 308 to 391 pixels per em: all equal, 400 included.
- The seven committed sizes printed again: 11,186 bitmaps, all the same as the stored ones; `export` writes the committed files byte for byte.
- Six of the faces of 11.4 at 11, 21 and 37 pixels per em: 1,692 of 1,692.
- **The slant of 5.1 is not WP's at very large sizes**: the Termes copy with the italic attribute is equal up to 366 pixels per em (88 pt at 300 dpi) and differs in every glyph at 375, 391 and 396 (WP's bitmaps are wider and a row higher there). Not studied; on the screen this is 66 pt and more at 400 %.
- `LanguageGroup 1` at the other sizes: 69 to 81 of 94 equal, as in section 7.

Screen, two new documents (12 pt lines, a blank line, double underline, strikeout, a fixed-pitch 10 pt line, a 14 pt and two 9 pt lines, a table of three rows with a cell of three lines; attributes inside a line and over bold), WP's window against `wp-cli render` and against the renderer at other zooms:
- **100 %**: every line and table row stands in WP's rows; 8,793 of WP's 8,952 and 3,991 of 4,011 ink pixels coincide (the rest: WP's caret, single columns in four lines). Strikeout and both underlines have WP's length inside a line, at the start of a line and across a bold run in the second document; at the end of two lines of the first WP's double underline ends one column later and its strikeout one column earlier than wordexact's.
- **WP leaves the pixel column at the left margin empty** for text, underlines and strikeout (14 pixels in the two captures: the serif of `F`, the first pixel of each rule); table rules do use that column. wordexact draws it. Open.
- WP's caret at the start of a 12 pt line is 20 rows high (the rows of the line and the first row of the next); wordexact draws 19.
- **Other zooms** (one document at 75, 130, 150 and 200 %): letters and columns are WP's. On the lines that stand in the right row every ink pixel of WP coincides (75 %: 443/443, 420/420, 341/341, 411/411; 150 %: 791/791, 1,671/1,671; 200 %: 2,636/2,636, 1,046/1,046, 2,586/2,586), so the zoom steps, the glyph sizes from r and the run rule hold there. The single table rule is 2 pixels at 150 %. The fixed-pitch line at 130 % is the exception: 612 of 657.
- **The baseline row of 6.2 is not WP's at every zoom.** Rows from the top row of the line to the baseline, lines without spelling marks:

| line | 75 % (q 16) | 100 % | 130 % | 150 % (q 8) | 200 % |
|---|---|---|---|---|---|
| Roman-WP 12 pt (H 224, A 181), WP | 12 | 15 | 20 | 22 | 30 |
| the same, 6.2 with H and D (in use) | **11** | 15 | 20 | **23** | 30 |
| the same, 6.2 as first written | 12 | 15 | 20 | 22 | 30 |
| Courier-WP 10 pt (H 166, A 114), WP | 7 | 10 | 12 | 13 | 19 |
| the same, H and D | 7 | 10 | 12 | **14** | 19 |
| the same, first form | 7 | **9** | 12 | **15** | 19 |
| Roman-WP 14 pt (H 257, A 205), WP | 13 | 17 | 23 | 24 | 34 |
| the same, H and D | 13 | 17 | 23 | **25** | 34 |
| the same, first form | 13 | 17 | 23 | **25** | 34 |

  So the form in use is right at 100, 130 and 200 %, one row low for all three at 150 % and one row high for the 12 pt line at 75 %; the first form is right for the 12 pt line everywhere and wrong for the fixed-pitch line. Rounding the baseline as one position (the drawing before 9.10) gives the same rows as the form in use in fourteen of these fifteen cases (35 for the 14 pt line at 200 %), so nothing here got worse with 9.10. No form that fits all fifteen was found.
- At 130, 150 and 200 % the lines under which WP had drawn spelling marks (and both 9 pt lines, which had marks) stood one to three rows higher than their neighbours of the same kind; at 75 and 100 % they did not. Whether that is the second drawing of such a line or the face was not separated.

### 9.12 Third round, 2027-01-01 (canvas of phase 13)
Measured with `scripts/wp_window.py` (whole pages of WP's window, two pictures with the cursor in two
places, so that it is in neither) and made with `WORDEXACT_METRICS=/nonexistent` or Corel's fonts as stated.

- **Spaces of justified lines** (56 lines, about 4,000 letters, no mismatch). With `T` = round(room / 12) - round(text
  / 12) pixels to give to `n` spaces, each gets `each = trunc(T * 256 / n)` 1/256 pixels, and the letters
  after `k` spaces stand `trunc(k * each * 12 / 256)` WPU further right. Only spaces after the last tab count. The last
  line of a paragraph with full justification is only ever made narrower. Paper has other rules (note 09, 1.6).
- **Bitmaps are copied with their background**: a letter covers what the letter before it left in its box.
  The pixel column at the left margin belongs to the guide line there; text, underlines and strikeout leave it out.
- **Strikeout rows** were measured for five faces at 100 and 200% and are in use as a table by pixels per em; other
  faces use the one of the same kind. No formula was found.
- **Shadow**: the glyph in gray 192 at (-2k, -2k), in gray 128 at (-k, -k), then in black; k = 1 up to 16 and 2 from 19
  pixels per em (17 and 18 were not measured).
- **Outline**: a line of one pixel along the hinted contour, column `round(x) + 1`, row `floor(y)`. Single pixels differ
  where the pen stands between two pixels.
- **Superscript and subscript** stand 39 and 21% of the size from the baseline, less the difference of the depths of the
  line and of the small letter: 5 and 2 pixels at 12 point. WP draws an underline of such text on the row of
  the line's baseline, and so does wordexact since 9.15.
- **Characters that are not in WP's set 0** (accented letters, curly quotes, dashes, signs; everything outside ASCII) are
  drawn smaller than the text: with 85% of its size, on the same baseline, but they take the room of their full
  width. Each stands in a run of its own (6.3). The bitmaps of `é`, the em dash, `©`, `ß` and `ñ` at 14 sizes from 8 to 48
  point allow factors from 0.8475 to 0.85 only, and 70 of 70 bitmaps of 14 other characters in Roman-WP, its bold,
  Helve-WP, Courier-WP and Bitstream Arrus at 24 point are those of 28 pixels per em, where the text has 33.
  Characters from WP's symbol fonts were not looked at; they are drawn in the same way.
- **Reverse video** is shown as plain text and does not break a run.
- **Cursor**: as high as the line in pixels plus one row (14 lines of 8 to 36 point, 100 and 150%).
- **Baseline at other zooms** (superseded by 9.15). WP's row is `round(Y / q) + a`, and `a` depends only on the font size and `q` (155 pairs, no
  contradiction; 18 lines of 6 to 48 point at 12 zooms). No formula for `a` was found. In use: 100, 130 and 200%
  as in 9.10; at other zooms the ascent without half the leading and that half are rounded apart. Of the 18
  lines stand in WP's row, with Corel's fonts: 50%: 18, 60%: 12, 70%: 7, 75%: 16, 80%: 12, 90%: 15, 110%: 9, 130%: 14,
  150%: 14, 170%: 13, 200%: 17. All lengths are now rounded once, not by way of the pixels of 100%.
- **Reveal Codes.** Rows are 19 pixels apart and begin one below the divider; each line of the text is one row, with
  `SRt` in place of its last space; rows are not wrapped at the window. Letters and code names have 16 pixels an
  em, with whole pixels for each letter; a space is 13 wide. A code is 18 high, with one free column on both
  sides; its name begins 2 behind the border (5 at a pointed side); a pointed side is 6 wide at 45 degrees. On the
  picture measured (12 rows of `phase2_gate`, without the two rows of the cursor) 13,492 of WP's 15,002 dark
  pixels coincide; most of the rest is one row with accented letters, which take less room in WP. How far WP
  scrolls the pane to the side for a cursor beyond the window was not measured: wordexact puts it in the middle.
- **Result** on the first three pages of the 14 fixtures with Corel's fonts: 77.6% of WP's dark pixels. Text is nearly
  exact: `minimal_hello` has all 632 and nothing else, `margins_and_attrs` all 1,658 and one pixel more, `phase2_gate` 9,589
  of 9,594, `phase5_m2` 17,855 of 17,898, `phase5_multipage` 8,865 of 8,883. What is left is nearly all in the two fixtures
  with boxes, pictures, fills and tables, and page 3 of `phase5_m3`, where WP's window was scrolled to the side.
  Without Corel's fonts the letters have other shapes, so no fixture can be exact.
- **Gate**: `scripts/gate_phase13_canvas.py` compares pages, line ends, pixel rows and dark pixels of every fixture, with
  no tolerance, against floors in `tests/data/canvas_floors.json` that only rise. It replaces the `f1_1px >= 0.70` of
  the phase scripts.

### 9.13 Fonts of the printer and their letters on the screen (reviewer, 2027-01-01)
Most real files name a font of the printer they were written for. WP lays such text out with widths of its own
(`Printer Times`, `Printer Univers`, [note 27](27-line-breaking.md) section 6), and `?Position` counts these. Its
window draws the letters of an *installed* face, and each letter takes the width of that face. So a line ends
elsewhere on the screen than the cursor position says: in `1a03c8ba7ca2` a line of 49 capitals is 16 pixels longer.

- **Which face** was read from the letters in the window (ten letters, 20 of each in a row, for 90 descriptors of the test
  files; the sums of the widths agree within 10 WPU with one face, the next best is 50 or more off):

| layout face | descriptor | regular | bold | italic | bold italic |
|---|---|---|---|---|---|
| Printer Times | `Times New Roman`; average width below 0x27; byte 12 = 1 | Roman-WP | Roman-WP Bold | Roman-WP Italic | Dutch 801 Semi-Bold Italic |
| Printer Times | others (`CG Times`, `Dutch Roman`, `TmsRmn`) | Dutch 766 | as above | as above | as above |
| Roman-WP for `CG Times Regular` | height of x (bytes 4, 5) 0x1000 or more; 0x0F00 or more; less | Dutch 766; Dutch 823; Roman-WP | not read | not read | not read |
| Printer Univers | all | Humanist 521 | Humanist 521 Bold | Helve-WP Italic | Humanist 521 Bold Italic |
| Helve-WP for `Arial Regular` | depth (bytes 6, 7) below 0x07B0 | Zurich | not read | not read | not read |
| Printer Courier | all | Courier-WP | | | |

  The limits between the faces are fitted to the descriptors seen; WP most likely takes the nearest face by its numbers. One
  `CG Times Regular` came out in Goudy Catalogue and two `Univers Bold` in Murray Hill Bold; these are not imitated.
- **Places**: within a line the letters follow each other by the widths of the screen face, each rounded to WPU, also over an
  attribute change. A space keeps the width of the layout. Centered, flush right and justified lines are placed by
  the width on the screen (flush right lines of both end at the margin). A tab goes to its place in the layout.
- wordexact does this in `layout/drawn.rs` and keeps the places of the layout for the position in the
  application bar. Files save the tab positions of the layout. The widths of the five screen faces were measured in WP's
  print. Bold italic Times is drawn with the widths of Roman-WP BoldItalic: WP did not print Dutch 801 Semi-Bold
  Italic under that name.

Ink of WP that coincides, first three pages, with Corel's fonts: `1a03c8ba7ca2` 33% before, 98.7% now; `336216fd04e5` 39% and
92.9%; `97a76ace5645` 40% and 94%; `0efea9fd4d5f` 48% and 69%. Two pages of test lines (left, centered, flush right, justified, with
bold) in Times and in Univers are equal to WP's window in every pixel. As users get it, with other letters at the same places: 37% and 69%,
40% and 65%, 40% and 67%, 47% and 58%. The 14 fixtures use no such font and had not shown it.

### 9.14 Baseline row by size (reviewer, 2027-01-01)
(Superseded by 9.15: the rule is found, the table is gone.)

The rows from the top of a line to its baseline were read for 42 to 47 sizes from 6 to 36 point, at 100 and 150%, for Roman-WP,
Helve-WP, Courier-WP, Bitstream Arrus, and for fonts of a printer with the letters of 9.13. With the top of the line rounded to
pixels they depend on nothing but the size and the two faces: that of the layout and that of the letters (they never go down as
the size grows, but for one size of Courier-WP). The formula of 9.10 gives 31, 33, 22 and 39 of 47 right at 100% for the first four and 29, 29
and 16 for Times with letters of Dutch 766 and Roman-WP and for Univers; at 150% 18, 22, 6, 22 and 30, 20, 19 of 43. It had only been tried at the
sizes of the fixtures. Sums of two rounded terms give all 46 for Roman-WP at 100%, `floor(ascent / 12)` and one more from 30 point on,
but at most 38 to 42 for others. Until the rule is found the rows are a table (`wp-render/src/baseline.rs`), used in
single spacing. A page of justified text in four sizes, not used for the table, went from 26 to 35 of 35 lines in WP's row
and from 89% to 99.6% of its ink (Corel's fonts). Bold and italic text takes the row of the upright face.
At 75% the rows of the first four faces are not in order by size even with the best rounding of the top, so something else
enters there; not solved.

Raised and lowered text in the window does *not* go by the face as it does in print (note 9): 0.30 of the size above the
line in Roman-WP, Helve-WP and Courier-WP alike.

### 9.15 Rows, runs, pages and spaces (2027-01-02)
Measured with Corel's fonts in WP's window. This replaces the tables of 9.14 and the rule "+1 in cells" of 6.5.

- **Baseline row.** `A` is the ascent of the face that lays out the line, `X` that of the face the letters are drawn in, both in
  WPU and with the leading: `em + 24 + 12 - depth - ceil(rest / 2)`, where `rest` is the em less cap height and depth (no leading
  in faces of one width). The baseline stands `round((A + X) / q) - round(A / q)` rows below the first row of the line. No error in
  857 rows of three faces. Cap heights and depths (`vertical` in `print-faces.txt`) were fitted from the rows of about 45 faces
  in 138 sizes each.
- In a cell the rows are counted from the row of the rule above: `round((Y - cell + A + X) / q) - round(A / q)`. It holds at all
  zooms tried.
- Line spacing wider than single: `floor(A / q + 3/4)` rows; narrower: `round(A / q)`. Roman-WP only, spacings 0.9, 1.25, 1.5, 2.
- **Runs** begin anew, counted from the edge of the page, behind every jump and at the point of a decimal tab. They
  begin anew, added to the rounded length before, behind a font code. The letters of a merge code are a run.
- **Erasing.** Italic letters and letters WP thickens itself do not erase the one before. Text outside of cells and boxes is cut at the
  end of its line. Guide lines at the right and below are drawn over the letters. An underline ends with its run.
- **Justified lines** get their spaces anew for each zoom by the rule of 9.12, with the pixel of that zoom.
- **Page.** Black edge, black shadow, ground `C1C1C1`. Pages are 108 WPU apart. The strip of a binding is gray `C8C8C8`, and the
  columns begin behind it.
- **Face of a printer's font.** WP chooses the screen face for the first description of a font and size in the document and keeps it
  for later ones.
- **Underline of raised and lowered text** stands where the line has it without them (12 and 24 point).
- **Open.** The row of raised letters: right at 12 point, one row off at some sizes above (38 sizes measured; it depends on the place
  of the line as well, no rule found). Small caps in fonts of a printer. Leader dots in lines with small caps.

- **Bold italic text in a line with upright text** (reviewer, `?Line` in 45 sizes from 6 to 28.5 point for each face): the line
  is as if the bold italic text had the cap height and depth of the *italic* face: 661/197 in Roman-WP beside 662/210, 729/294 in Arrus
  beside 729/289. That gives WP's height for all 45 sizes of both. Helve-WP has no difference. Bold or italic alone changes nothing.
  Before, the lines below such a line stood a row off in the window after a few of them.
- **Zooms at which 1200 / q is no whole number** (110, 130, 170 %; reviewer): the place where a run begins on the page is `round(x / q)`, as for
  rules and rows. Only the lengths inside a line go by the `r` of 6.1. At 130 % a margin of 1.25 inch is column 167, not 166. This had put whole
  lines and the text of cells a pixel off: with it all 323 lines stand in WP's rows (294 before) and 95.65 % of WP's dark pixels are here too (88.83 %).
- **Small capitals** begin and end a run, also where the letters on both sides look the same (a space, a capital, a figure).
- **Rows above a line** are not drawn, as those below are not: WP cuts the dots of `Ϊ` and the bar of the root sign at the top of their line.

### 9.16 Boxes, pictures and equations
Every length is rounded down from the corner of the box, not from the page. Right and lower lines count from the size rounded up.
Letters of pictures have sizes that are no whole number of pixels, across and up by themselves. Equations have their exact size
too, and 3 WPU more room on both sides when they stand in a line. Curves of pictures are halved like those of Outline text. A
**shade** loses its fraction: `(c * n + 255 * (100 - n)) / 100`, rounded down. Seen in 200 of 200 cell fills and in 24 of 24 box
fills of color `C86425` (rounding gives 5 of the 24). Highlight follows the same rule in 11 cases against 4. The shade of graphics
lines has the same code; it was not measured by itself.

### 9.17 Characters of WP's symbol fonts
WP takes the characters of its sets 1 to 10 from fonts of its own, whatever the font of the text. Their widths were measured
(`scripts/measure_symbol_widths.py`, `symbols.txt`). Sets 1, 2, 9 and 10 have 85 % of the size, the others the full size. Greek with
breathings and accents (set 8 from 52 on) is composed of a letter and strokes; numbers 70 to 218 were read from the window. They
are thickened in bold text and slanted in italic text. Where WP's fonts are not installed, they come from the upright regular free face with
serifs, in a line of any font; before, accented letters in Courier showed as hollow boxes and in bold text they were made bold twice.
The bullets and fractions of set 4 (2, 47, 49, 64 to 69 and others) have drawings of our own, by the size of WP's at 24 point. Still a hollow box:
most of sets 2, 7 and 9, 26 signs of sets 4 and 6 (a unit test lists them), and set 8, 78, 84 and 98 to 108, which have no place in Unicode. Where no font has a character the drawings are our own, so their pixels
differ from WP's: in `phase9_m3` a few hundred pixels at root, plus-minus, sum and alpha.

### 9.18 Icons in the left margin
Comments, tab settings (also in notes and before the first line), subdocuments and linked spreadsheets have icons. Place and size are
WP's; the drawings are our own and differ from WP's in some pixels.

### 9.19 Reveal Codes, selection, handles (2027-01-02)
Pictures of the pane for eight fixtures, and of a small document with the cursor in three places and with a selection.

- **Names.** WP tells the particulars of a code only while the cursor stands before it. Elsewhere it shows `Just`, `Color`,
  `Pg Num Pos`, `Def Mark`, `Comment`. Fonts (`Font: Helve-WP`), sizes (`Font Size: 12pt`), styles and merge commands are always told.
  Tabs are `Hd Center Tab`, `Hd Right Tab`, `Hd Dec Tab`, with `...` for dot leaders. Outline is `Outln`. The codes inside a style are
  hidden; a paragraph style shows `Style` behind its first code.
- **Rows** also end at each `Row` and `Cell`, and where a paragraph style ends.
- **Places.** Two codes share one free column. A space is a diamond 6 columns behind its start. The cursor is 5 x 13 red pixels in a black
  frame, three rows below the top of the codes, and takes 7 columns. `Select` is a pointed code like others. Selected text has
  no ground of its own in the pane.
- The raised number behind `Footnote` and `Endnote` is not shown, and the row ends behind `Tbl Off` too (reviewer).
- **Result.** No pixel differs in the small document, with and without the selection, nor in the ten rows of `phase9_m4_form`. In
  `phase5_m2`, `phase5_m3`, `phase9_m1` and `phase9_m2` no pixel differs in the rows that hold the same codes in both and ASCII text.
  Different are: the cursor at the start (WP puts it behind the first codes), `Dec/Align Char` and `Footnote Num Each Pg`, which WP
  does not show for our files (reason not known), and letters outside ASCII, which are up to a pixel narrower in WP.
- **Selection on the page** reverses every color: black and white, a red letter becomes `00FFFF`, a guide line `373737`. Selected cells are
  reversed with the lines around them, once where two cells touch. Compared with two fixtures; no pixel was changed otherwise.
- **Handles** of a selected box are 7 x 7 pixels outside of a frame around the box and its caption: one pixel more at the left and above, two
  at the right and below. The middle ones stand around `ceil((a + b) / 2)`. Four boxes, all handles.

### 9.20 Method and figures (2027-01-02)
`scripts/wp_window.py` goes to the end of the document first, so that WP knows the number of pages. It tells the macro when a picture is
taken. Three pictures have the cursor in three places; two of them show what is under it. A picture that is nearly that of another
zoom is refused: WP zooms late now and then (7 of about 330 pictures).

| pictures | fonts | WP's dark pixels also here | lines in WP's rows |
|---|---|---|---|
| fixtures, 100 % | Corel's | 99.29 % | 416 of 416 |
| fixtures, 100 % | as users get it | 93.78 % | 416 of 416 |
| real files, 100 % | Corel's | 98.10 % | 883 of 883 |
| real files, 100 % | as users get it | 77.16 % | 805 of 883 |
| fixtures, 75 / 130 / 150 / 200 % | Corel's | 81.07 / 95.65 / 99.06 / 98.08 % | 412 of 414, 323 of 323, 293 of 296, 220 of 220 |
| real files, 75 / 150 % | Corel's | 89.25 / 96.94 % | 876 of 885, 673 of 680 |

The difference between the two font rows is what comes from drawing with free faces: 5.5 % of the fixtures' ink and 20.9 % of the
real files'. 78 lines of the real files count as standing in other rows. Their baselines are in WP's rows (they come from the same
table); the gate looks for the row where the letters cover each other best, and capitals of a free face are higher or lower.
At 75 % WP's window also shows the next page; the gate compares one page with
it, so the share is lower than the text deserves. At 130 % single letters still stand a column off; no reason was found. WP's pictures there
sometimes show an old piece of the page at the right, which counts as missing too.

What is left at 100 % with Corel's fonts: our own icons and signs, letters of a picture (350 pixels), the first row of a page
when WP's window begins there (WP draws it black, 850 pixels), dates (WP shows today), small caps of printer fonts, single pixels of
Outline text, and the cursor where it stood in the same place twice.

## 10. The fill stage as the program does it

Found by reading the reference binary after the bitmap study had left 20 glyphs open; checked by the tables of section 0.1. Rules and numbers only. It replaces 4.2 (in part), 4.3, 4.4, 9.4 to 9.7.

### 10.1 The list of points
- Each contour is one closed list of **points** in the order of the outline: **crossings** (where a line passes the centre of a pixel row) and **vertices** (corners of the outline). Below 34 pixels per em every start point of a line is a vertex; from 34 on a vertex is kept only where the direction in x (left, right, neither) or in y (up, down, level) differs from that of the line before; the start point of a contour is always a vertex.
- A contour given by fewer than 3 points is dropped. If its last point is not its first, the first is added at the end.
- A point whose y is exactly a row centre is raised by 1/65536 before anything else.
- Crossings of a line: k = div(dx, dy). The first row centre on the way is the nearest one at or beyond the start in the direction of the line; x there is x0 + mul(k, centre - y0); each further row adds or subtracts k.
- Each crossing carries its **joins**, taken from the crossing before and the crossing after it on the contour (vertices skipped): *down* (that neighbour is in the row below; remembered with the direction, forwards or backwards), *up* (a neighbour is in the row above), *along the row* (the neighbour is in the same row; remembered only at the left one of the two, with the direction; on equal x the one made first counts as left).
- While the list is built, a crossing whose two neighbours are both below remembers only the later one; when joins are worked out again (first and last crossing of a contour, and around put-in points, 10.3) both are remembered.
- **Turns in x.** A vertex is noted as a *minimum* when the outline changes there from going left to going right or straight up/down, or from straight to right; as a *maximum* when it changes from right to left or straight, or from straight to left. (Straight after left gives a minimum; straight after right a maximum; left after anything a maximum; right after anything a minimum.) The first vertex of a contour is judged at the end, from the last direction and the x of the point after it. Turns are taken latest first, contours latest first. Contours without any crossing give none.

### 10.2 Rows and spans, thin mode
- The crossings of a row are sorted by x; equal ones stay in the order they were made. They are paired from the left: a *left end* and a *right end*.
- Thin mode (2.5) moves the left end right and the right end left by the amount of its slope class: |k| < 8629: 4096; < 85408: 19195; < 158218: 23988; < 497795: 28454; else 32768 (1/65536 px). If S > 1 px each amount is multiplied by 2·S - 1 and limited to 1 px. If the ends meet or cross, the left goes to floor of the mean of the two unmoved positions and the right 1/65536 further. **The crossing itself is moved**; all later steps see the moved x.
- Columns: a = floor(left + 1/2), b = floor(right + 1/2); if equal, the one column floor((left + right)/2). The span is a..b-1.

### 10.3 Putting in a pixel
Used by 10.4. Given a column c and two *passages* (places where an outline piece passes the column centre x = c + 1/2: a height, the point before it, and the direction of walking):
- Row r = floor((y_a + y_b) / 2).
- **Attach:** if the crossing at the end of passage a's piece lies in row r and its span starts at c + 1 or ends at c - 1, the span takes the column. Otherwise the same is tried with the crossing at the start of the piece. If attaching is not allowed to fail (see 10.4) the same is tried for passage b.
- **Otherwise a pixel of its own is put in.** Passage a is used if its height is nearer to the centre of row r from the side it lies on (if y_a is below the centre: the higher of the two passages; else the lower), else b. Nothing is put in when the line of that passage is vertical, or when the span of the crossing before or after the line already covers (c, r).
- The pixel is a small closed detour in the contour, between the two points of the line: a vertex, a crossing, a vertex, a crossing, a vertex (the outer vertices only beside a crossing). The two crossings stand at x ∓ 1/65536 in row r (the one further from the line's first point second), the middle vertex 1/65536 above or below the row centre (towards the side of the line's points). If the place is taken in the row's list (a crossing within 1/65536 of x), x moves to 2/65536 behind the first crossing from there on that has more than 4/65536 free behind it.
- The new pair becomes a span of column c; if the place lies inside an existing span it becomes an empty span (it only carries the joins). The joins of the crossings from the one before the detour to the one after it are worked out again.
- Put-in points are marked: walking along "the outline" in 10.4 skips them.

### 10.4 Closing gaps
Rows from the top, spans from the left; L and R the ends of a span, L', R' the crossings they are joined to in the row below (if any).
1. L has no join down: if R has, test R with R'.
2. Else, if L' is not a left end or R' is not the right end of L': test L with L'; then, if R (still) has a join down, test R with R'. Else (the span simply goes on below): if the two spans neither overlap nor touch at a corner (R'.col < L.col or R.col < L'.col), fill between them along the piece from L.
3. Then, for L and then R: if it has a join along the row (10.1), handle it (below).

**Test of two joined crossings:** if the columns of their two spans do not overlap and do not follow each other directly, the columns between are filled along the piece that joins them.

**Filling columns c0..c1 along a piece, with a side.** The side says where the ink of the piece lies: *above* it or *below* it. For a test it is above when the crossing the walk starts at is the left end of its span and that span is the left one of the two, or when neither holds; below in the two mixed cases. For a join along the row it is above when the joining outline runs above the row centre.
- Columns are taken from c0 upwards as long as each pixel can be **attached**; at the first that cannot, the remaining columns are taken from c1 downwards, and those may be put in (10.3).
- Passage a of a column: walk from the crossing along the piece to the next crossing; of all passages of the column centre take the highest (ink above) or the lowest (ink below); remember the second as a reserve.
- Passage b: look at the other pieces between the same two rows: every crossing of the upper row that has a join down (walk down), or a join along the row that does not run above the row; every crossing of the lower row with a join along the row that does not run below it. (A crossing put in by 10.3 is replaced by its neighbour outside the detour, walking the other way; if that is put in too, it is left out.) Ink above: the lowest of all their passages; ink below: the highest. If there is none, the reserve. If there is neither, nothing is done for the column.

**A join along the row** from crossing N to the crossing O further right, unless N is a left end and O a right end (one span): if the span of N ends before the span of O starts, the columns between are filled along the joining piece, except those already covered in the row beside the outline (above when the piece runs above): the spans reached by the join up/down of the left end of N's span and of the right end of O's span, each if it has ink, left one first; the columns before, between and after them are filled as separate ranges.

**Extrema**, after all rows, minima first then maxima (order of 10.1): a vertex with x exactly on a column centre counts 1/65536 right (minimum) or left (maximum). Take the spans of the crossing before and after the vertex. Minimum: from one column left of the further left start down to round(x). Maximum: from the further right end up to round(x) - 1. For each column the first two passages met walking forwards from the crossing before the vertex give the pixel (10.3, may be put in).

### 10.5 Clean-up: when, and which pixels are compared
Only when hints are in use and 6.5 < em < 17.5 px. Spans are named by their left end; *touch* includes touching at a corner.
1. Rows from the top: every span and its right neighbour, if the neighbour starts at or before the first one's end and the first one's right end has no join along the row.
2. Rows from the top, spans from the left; for the span S, its right end R, the next span's left end L2:
   - if the left end of S has a join along the row to a **right** end: S against every span of the row on the side where the joining outline runs (above or below) that touches S, from the left;
   - the white gap between R and L2 against what is below it: with Q the crossing R is joined to below and Q2 the one L2 is joined to below:
     - Q is a left end and Q2 its right end: compared (as a gap, below) if that span and the gap neither overlap nor touch; nothing else is looked at for this gap;
     - Q is a right end and the white after it touches or overlaps the gap: compared with Q;
     - Q2 is a left end and not the first of its row, and the white before it touches or overlaps the gap: compared with the right end before Q2.
   - **Comparing a gap** (white R..L2 and white or span P..next below): only if both are not empty and one starts exactly where the other ends; then the span that holds the later one's start is compared with the span after the earlier one.

**Two spans A, B** (A the one that starts further left; both not empty):
- B starts where A ends (same row or the next): last pixel of A, first pixel of B.
- Else, only in different rows: if B starts in A's last column, that column in both; else if A is one pixel, its column in both; else if B is one pixel, its column in both. Other overlaps are not looked at.

### 10.6 Clean-up: the neighbours of a pixel that belong to its stroke
For the pixel P in column c of span S (left end N, right end X); nothing is done with P if N and X have the same x.
- **Arcs over the span.** For every crossing M of the row up to N that has a join along the row to a crossing T right of N's x: if M and T are both left ends or both right ends, nothing is done. Otherwise the arc closes the side it runs on (above or below): no neighbours are looked for there.
- **Below (if not closed):** among the crossings of the row up to N with a join down, take the one whose partner below lies furthest right (first on ties): A. Among the crossings after A with a join down, the one whose partner below lies furthest left: B. Their partners must be a left end and a right end, in this order in x; else nothing is done. The neighbours below are looked for in the spans from A's partner to B's partner. If the side is closed, N and X must have no join down, else nothing is done.
- **Above:** the same with joins up. If closed, N and X must have no join up.
- **Own row:** the spans from the leftmost of the two A's to the rightmost of the two B's (one side closed: those of the other; both closed: the whole row). The first must be a left end and the last a right end.
- **In a range of spans**, for each span from the left: its columns relative to c, limited to -1..1, give the neighbour positions of that row. A span end cut by the clean-up counts as not cut when "removed pixels count". If the span's right end has **no join along the row**: a span ending exactly at c - 1 is remembered and, in P's own row, not counted; a span ending exactly at c stops the search after it, in P's own row always and in the other rows if a span ending at c - 1 was seen.
- The result is the 8-bit pattern of 4.4. If it normalises to 1 or 2 and the same search without removed pixels gives no neighbour at all, there are no actions; if that second search cannot be made, the actions of the pattern stay.
- **Normal form:** of the three further quarter turns take the smallest value among those whose turn carried a set bit round the end; the direction to the other pixel turns with it.

### 10.7 Clean-up: choosing and doing
- Both pixels get their action list (4.4 table). Repeat: if the two first priorities are equal and not 0, add 1 to **all remaining** priorities of the favoured pixel (the lower one, in one row the right one), each time this happens; then try the first action of the list with the higher first priority; if it cannot be done drop it. Stop at the first success or when both lists are empty.
- Remove: P is the first pixel of its span and that end was not cut before, or the last and that end was not cut. (For a one-pixel span only the left end is asked.)
- Move left/right: P is the whole span, not in the outermost column of the glyph on that side; the target and the three pixels beyond it (rows r-1, r, r+1) are white. Both ends move; nothing counts as cut.
- Move up/down: not in the outermost row; the three pixels two rows away (columns c-1, c, c+1) and the target are white; P is removable; and the pattern has a neighbour diagonally on that side whose span can take column c: the left one (a span ending at c-1, or an empty span whose cut right end stands there, which is reopened), else the right one (a span starting at c+1, or an empty span with a cut left end at c+2). Then P is removed.
- A move in a diagonal direction (not in the table) would count as done without doing anything.

### 10.8 The result
The ink of a row is the union of its spans that are not empty.

## 11. WP with the free fonts, and the committed test data

### 11.1 How WP learns a Type 1 face
- WP 8.1 for Linux reads `.pfb` with `.afm` from one directory, `/usr/X11R6/lib/X11/fonts/Type1`, and knows only the faces listed in `shlib10/wp.drs`. That file is written by `shbin10/wpfi`, run without arguments: it lists every pair it finds in the directory (the Font Installer `xwpfi` is the window for the same job; it was not needed).
- `wpfi` names a face by its family with the weight words after it. For the bundled TeX Gyre faces it wrote `TeXGyreTermes-` (regular), `TeXGyreTermes- Bold`, `TeXGyreTermes- Italic`, `TeXGyreTermes- Bold Italic`, and the same for `TeXGyreHeros-` and `TeXGyreCursor-`. A font code in a document must carry this name; with the `FullName` of the metrics file (`TeXGyreTermes-Regular`) WP falls back to Roman-WP.
- In the PostScript the face is called by its own font name (`TeXGyreTermes-Regular6002`), which is how the script checks that WP really used it.
- The fonts' encoding is `FontSpecific`; the characters 33 to 126 still print as the glyphs of 9.1.

### 11.2 The lab and the data
- `scripts/glyph_reference.py free-setup` copies WP's font directory and `shlib10` to the gitignored `reference/free_fonts/`, adds the 12 bundled faces and has `wpfi` write `wp.drs` there (12 of 12 listed). `collect --free` prints the charts with these two directories mounted in place of the originals (`wp_print_reference.print_files(type1_dir=, shlib_dir=)`), `compare --free` compares, `export` writes `crates/wp-render/tests/data/wp_glyphs_texgyre.txt`.
- The file holds 7,896 bitmaps: 12 faces x 94 characters x the sizes 3, 3.5, 4, 6, 8, 8.4 and 12 pt at 300 dpi (12, 14, 16, 25, 33, 35, 50 pixels per em). Format: `face <file> <font name>`, `size <1/50 pt> <pixels per em>`, then per glyph `code left top width height rows` with hexadecimal rows, top first.
- `crates/wp-render/tests/wp_glyphs.rs` rasterizes every one and compares the pixels (and those of 11.3). Known differences would be listed there by (face, size, code); the list is empty and the test fails if a listed glyph becomes equal, so it can only shrink.
- Nothing of Corel or Bitstream is in the file: outlines TeX Gyre (GUST Font License), bitmaps made by WP from them (approved by the owner on 2027-01-01).

### 11.3 Variants of the free fonts
For what the bundled faces do not show, `free-setup` also writes copies of them under family names of their own (so that WP has neither a bold nor an italic face for them), some with more entries in the Private dictionary:

| copy | of | change | chart | equal |
|---|---|---|---|---|
| WXFamBlues | Heros | `FamilyBlues [-20 0 518 538 693 716 735 755]` | plain | 658 / 658 |
| WXLangOne | Heros | `LanguageGroup 1` | plain | 524 / 658 (section 7) |
| WXPlainT | Termes | none | italic attribute | 658 / 658 |
| WXPlainC | Cursor | none | italic attribute | 658 / 658 |
| WXPlainT | Termes | none | bold attribute | 658 / 658 (regular bitmaps) |

WP's bitmaps of these are in `crates/wp-render/tests/data/wp_glyphs_texgyre_variants.txt`; the test makes the same change to the parsed font. A family name must not contain a weight word: `wpfi` listed a copy called "WXForceBold" as family "WXForce", weight "Bold".

### 11.4 The names of installed faces
`wpfi` does not keep the full name of the metrics file; it writes family, then width, then weight. 27 installed faces therefore were not found under their full name. 16 were found under the rearranged name and are equal to WP in all 4,418 glyphs printed (94 at 14, 25 and 35 pixels per em; one face at two sizes):

| full name in the metrics file | WP's name |
|---|---|
| Swiss 721 Black Extended | Swiss 721 Extended Black |
| Bernhard Bold Condensed | Bernhard Condensed Bold |
| Bitstream Cooper Black Headline | Bitstream Cooper Headline Black |
| Dutch 801 Semi-Bold Italic | Dutch 801 Semi- Bold Italic |
| Futura Bold Condensed, Futura Medium Condensed | Futura Condensed Bold, Futura Condensed Medium |
| Geometric Slabserif 703 Bold / Medium Condensed | Geometric Slabserif 703 Condensed Bold / Medium |
| Humanist 521 Bold Condensed | Humanist 521 Condensed Bold |
| ITC Fenice Regular, ITC Korinna Regular | ITC Fenice, ITC Korinna |
| ITC Korinna Kursiv Bold | ITC Korinna Bold Kursiv |
| LithographLight | Lithograph Light |
| CooperBlack-WP | Cooper-WP Black |
| Zurich Bold Condensed (Italic) | Zurich Condensed Bold (Italic) |

11 are still not printed under any name tried (their own full name is in WP's list for 8 of them, yet WP prints Roman-WP or Helve-WP): ITC Avant Garde Gothic Book, Blackletter 686, Caslon Bold, Bitstream Cooper Medium and Medium Italic, Futura MdCn BT Italic, ITC Korinna Bold, ITC Korinna Kursiv Regular, Pipeline Normal, Zurich Italic, Zurich Black Extended. Probably the weight in the font code decides; not studied.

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
