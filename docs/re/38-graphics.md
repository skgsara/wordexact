# 38 Graphics: shapes, styles, equations, charts, strokes

How WP 8.1 for Linux stores and draws the graphics that [note 23](23-native-graphics.md) left open,
and how wordexact does it. Everything here was read from files that live WP wrote, from its window
and from its PostScript. All lengths are in WPU (1/1200 inch), all numbers little-endian.

## 1. Shapes (Insert > Shape)

A shape is a box (`DF 02`) of the named style "Draw Object" (packet 41, name field `00 00 len name`).

| Field | Value |
|---|---|
| position section `4000` | flags `7E00`; bit `0200` adds the layer: a byte (3 in front of the text, 2 behind it) and a u16, the order in it, highest in front |
| general, horizontal, vertical, wrap | `30`, 0, 1, `16` |
| content | type 3 with a WPG 2 packet (`6F`) through a picture packet `40` named "DrawObject" |
| place | the corner of the drawn area less 30; the area is 12 larger than the way of the mouse |

Section bit `0020` of the code describes the shape, so WP can edit it:

| Bit | Data |
|---|---|
| 8000 | kind: 0 line, 2 polyline, 3 rectangle, 4 ellipse, 5 arrow, 6 polygon, 7 circle, 8 rounded rectangle |
| 2000 | the points |
| 1000 | fill: pattern, or gradient with shape, steps, angle and center |
| 0800 | line end: 1 flat, 2 square, 3 round, 4 arrow |
| 0200 | line width, dash style, color |
| 0040 | shadow: 1 upper left, 2 lower left, 3 lower right, 4 upper right, distance 120 |
| 0020 | inner size |

An arrow points to where the mouse was pressed. Its picture always points left; image flag `80`
mirrors it. The head is 108 + 2.25 w long, its notch at 84 + 1.75 w, half as wide as 36 + 0.75 w
(w: line width). A polyline or polygon made here has at most 4000 corners, because sizes in the code have 16 bits.

Linear gradients come out the other way round in WP's PostScript (the first color at the edge, not at the
center), for every angle; its window and the other gradients agree with the description. We print what
the window shows.

## 2. Lines: dashes and styles of several lines

Dash styles 1 to 14 are the same in graphics lines, borders, table lines and shapes, for every width.
WP prints them as `[...] 0 setdash` with flat ends, from the beginning of each line:

| No. | Line, gap, ... | No. | Line, gap, ... |
|---|---|---|---|
| 1 | 218 73 | 8 | 164 55 18 55 |
| 2 | 145 73 | 9 | 145 36 18 36 18 36 |
| 3 | 73 73 | 10 | 91 55 91 55 18 55 |
| 4 | 64 16 (style "Dashed") | 11 | 91 36 91 36 18 36 18 36 |
| 5 | 18 18 (style "Dotted") | 12 | 182 73 73 73 |
| 6 | 18 55 | 13 | 182 36 55 36 55 36 |
| 7 | 18 55 18 55 18 127 | 14 | 255 73 255 73 73 73 |

On the screen every length is rounded to whole pixels by itself, an exact half down. In a line of more
than one pixel no line or gap is below 2 pixels.

A style of several lines is rounded as a whole first: T = round(thickness of the style). The line
that begins `o` from the outer edge and is `w` wide starts at pixel floor(o T / total) and is
max(1, floor(w T / total)) pixels wide. At the right and lower side of a box the same is counted
from that edge: the line starts at edge - floor((o + w) T / total). The edge is the place of the box in
pixels plus its size in pixels. 12 styles, each across and down, agree at 100 %
(`crates/wp-render/src/rules.rs` holds ten of them as a test).

Checked at 100 %: of 23,106 dark pixels of a page with all dash styles 23,088 are in the same place and
none is drawn only here; of 16,552 of a page with 12 styles of several lines 16,287. Other zooms use the
same rule and were not measured.

WP prints a solid line 4 less wide and 4 shorter than it is stored.

## 3. Boxes in a line of text

| Vertical position | On the baseline |
|---|---|
| top (bits 2-3: 0) | the upper edge stands where the letters' line begins |
| bottom (1) | the lower edge of the box |
| center (2) | the middle of the box |
| content baseline (3) | the first baseline of its text, or that of its formula |

The box keeps the size stored in it, also with an equation, which is centered in it. What is below the
baseline counts as depth of the line, together with the descenders of the letters. Live: 16 boxes of
two heights and 3 lines; all baselines agree within 2, but for one text box smaller than the room
around its text.

**Text in a box with a set height**: a line that ends below the room inside is not shown and does not count,
but the first line always is. The position of the content (left, right, center; top, bottom, center) is meant
as the box stands on the page: for text turned by 90 or 270 degrees the horizontal position moves the
lines, and for text turned by 180 "top" is still the top of the box. Live: 40 heights and 36 positions, all
equal. Not followed: a box smaller than the room around its text.

**Center page** (`D1 04`, `D1 05`). What is centered reaches from the top margin to the lower end of the
text or of the lowest box that text stands beside or below, with the 200 around it. These boxes move down
with the text, wherever they are anchored; boxes in front of or behind the text stay. Live: 8 pages, all
places equal to 1.

## 4. Captions

Section bit 2000: width byte (bits 0-1: kind; bits 2-3: quarter turns counterclockwise), width u16.

| Kind | Width of the caption |
|---|---|
| 0 | this length; above and below no more than the width of the box |
| 1 | this share (of 65535) of the side of the box its lines run along |
| 2 | automatic, whatever the number: at most that side, and no more than the text needs |

"The side its lines run along" is the width for level lines and the height for a caption turned by 90 or
270 degrees. The caption is set level and then turned as a whole. Between it and the box are 21, on all
four sides. Beside a box only the lines that end above the lower edge of the box are shown.

The offset moves it along its side: a length, or with flag `40` a share (of 32768) of that side. It never
leaves the side. A style whose counter has bit `80` shows no number.

Live, in print: 16 captions (four sides, four turns), 16 offsets and 16 widths; edges within 2 pixels at
100 dots per inch. Not done as WP does it: a caption too long for the page under a box makes the box lower
in WP; here the box moves up.

## 5. Changes to a picture (content rendering section)

Flags: 2000 mirror, 1000 scale, 0800 shift, 0400 turn (16.16 degrees counterclockwise), 0200 limit for
black and white, 0100 brightness, 0080 contrast, 0020 dithering. The numbers are 16.16.

## 6. Border and fill packets

Packet 44: bytes 2-3 are the radius of the corners. Its spacing counts only with flag bit 2, in the
order left, right, top, bottom; without it WP leaves 100 inside and 200 outside. A shadow takes its room
inside the box. WP's own print of round corners is broken, so its window was the reference.

Box styles are 0 to -7, and the styles WP 8 added are stored by name. Styles the user makes (Format >
Graphics Styles) are stored by name too, in the packets 41 (box), 42 (line), 43 (fill) and 44 (border).

## 7. Bar code (Insert > Other > Bar Code)

`D4 30`, non-deletable data: `00`, size u16 (digits + 5), width u16, `98`, height u16, the digits, `00`;
then `DD 0A`. Bars are 20 wide, 56 from one to the next, 152 and 60 high.

## 8. Equations

Insert > Equation makes a box of style -7 ("Inline Equation", vertical flags `2D`): flag `20` keeps the
height of the line, so lines overlap in WP as well. The source is text in packet 08.

Font, in the content rendering section: 8000 with mask and data (bit 0 text, 1 formula, 2 a font packet
55), 2000 the size in fiftieths of a point, 1000 red, green, blue and shade.

Packet `64` is the formula WP has set. Four header bytes, then for each piece: `01`, size across u16, size
up u16, `00`, flags (01 italic, 10 bold), depth, `00`, `02` (`04`: an accent over a letter), x i16, y i16
(baseline above the bottom), length u8, and the text (ASCII, or pairs of character set and number). Empty:
`01 00 0A 00 00 00 00 00 00 00`; WP fills it in when it opens the file.

More words than the palettes put in are known: ALEPH, BACKSLASH, BECOMES, EQUIV, ERROR, GE, GETS, GG, INFINITY,
INTER, LBRACK, LE, LITER, LL, LPAREN, MASSERT, MINUSPLUS, NE, PLUSMINUS, RBRACK, ROOT (as SQRT), RPAREN, SLASH,
UNION, VEE, WEDGE. Found by setting 262 words in live WP.

A line of a stack or matrix, or a part of a fraction, that holds only spaces has the height of a line above its baseline and
no depth: at 12 points 165 and not 208 (40 formulas printed at 10, 12, 14 and 24 points, 2027-01-02; in `1b12`).

The grammar and the distances are in `crates/wp-core/src/equation/`, measured on 1041 formulas WP set
(`tests/data/equations.txt`; at 12 pt the pieces agree within 3 across and 2 up). A formula with a mistake is
not shown, as in WP. Known differences are listed in `tests/equations.rs`: `HORZ` and `VERT` with large
numbers, signs of `SCALESYM`, a power on a `STACK`, `LINESPACE` at the top level, `BAR` over several
letters, an empty `^{~}`, a root two powers up. Of 149 more formulas, set afterwards as a test, 135 agree; the others
have scripts of scripts under large signs (`tests/data/equations_more.txt`). The distances are those of the Times-like faces; with others
(Galliard, Fenice) WP moves the fraction bar.

## 9. Charts and drawings

Both are boxes of style "Image" (packet 41 by name) with a WPG 2 picture (`6F`) through packet 40, named
"WP Draw Image (0000000001)". WP opens them in its program WP Draw (`xwpdraw`).

On current kernels `xwpdraw` stops at once: its libc 5 takes the end of its data for the beginning of the
heap, and the first `calloc` returns nothing. For the lab a private copy was changed to try again; it is
not in this repository.

Records of the picture: `01`, `05`, `04`, then for a chart

| Record | Content |
|---|---|
| `1F` | frame: `00 00`, x0 y0 x1 y1, `00 00 00` |
| `10` | settings: 12 bytes, then parts of type u8, length u8 (or longer) and data |
| `11` | the sheet: titles and cells |
| `20` | a group with the drawn picture, so that programs without charts can show it |
| `02` | end |

Settings: three parts `02` are the axes (number, lowest, highest and step as f64); `05` the kind (0 bar, 1
line, 2 area, 3 scatter, 4 high-low, 8 pie; second byte 0 overlapping, 1 side by side, 2 stacked, 3
percent); `07` bit 1 three-dimensional, bit 4 horizontal; each `08` a row of values, followed by its look `0C`
(43 bytes: pen color at 13, fill color at 35); `13` fonts of the texts.

Sheet: a section with the kind and ten texts (title, subtitle, axis titles, legend), each a length u8 and
UTF-16. Then cells: type 5 text, 3 u16, 2 f32, 1 f64, with bit `20` for the next column and bit `80` for the
format of the cell before. Type 3 has no sign, so negative numbers are written as f64. The end is
`00 00 FF FF FF FF`.

The first baseline of a block of text (`1D`) is 0.754 of the size + 58 below the top of the block, whatever its
height (12 sizes in WP's print, all within 2).

WP Draw shows a text only from a `1D` record with flags `8002` and a pen and brush set before it.

Live, 2027-01-01: bar, stacked, line and pie charts made here open in WP's chart editor with their names,
values (also -5 and 40.5), titles and colors. A drawing made here (rectangle, ellipse, arrow, polygon,
text) was opened in WP Draw, a shape moved and another drawn, and saved from WP; read back here it has the
five old shapes with their numbers and the new one.

### The looks of a chart (2027-01-02)

Read from WP's own new chart with one setting of its Options menu changed at a time. The settings (`10`) have these places:

| Part | Meaning |
|---|---|
| `07`, byte 0 | bit 1 with depth, bit 2 always, bit 4 lying bars |
| `05`, byte 1 | 0 overlapping, 1 beside each other, 2 on each other, 3 parts of a hundred |
| `02` of axis 0 | number, then f64: label factor, highest, lowest, distance of the marks; `02`, flags. Bits 1, 2 and 8 of the flags: highest, lowest and distance are automatic |
| `04` | axis (0 values, 2 names), kind of grid line (0 none, 1 solid) |
| `0F` number 6 | legend: 0-2 from left to right, 0-2 from top to bottom; bit 1 shown, bit 2 names under each other, bit 4 within the chart |
| `0F` number 7, 8, 11 | bit 1: names of the columns hidden, values of the axis hidden, values at the series shown |
| `06` | width, depth, height and overlap in percent; kept, not changed here |

All 20 variations are read as what was set in WP, and WP's chart editor opens ours with the same settings. It draws the
chart anew there. Our drawing follows the measures of WP's: the depth runs up by 19 % and to the right by 16 % of the
plot, a bar takes half of its place, overlapping rows stand behind each other, sides have half of the color, a pie
starts at the right and runs against the clock. Not done: pen, hatching and fonts of single parts, high-low charts,
charts with numbers on both axes, a second value axis, logarithmic axes.

### What WP Draw writes

| Tool | Record |
|---|---|
| Line, Polygon | `15` with all points |
| Curve, Closed Curve, Freehand | `17`: for each point the control point before it, the point, the one behind it. At a point the curve runs along the way between its neighbours (a sixth of it on each side); at an end by `(4 p1 - 3 p0 - p2) / 6`. A closed curve goes back to its first point by the control points of both ends; freehand lines have control points at the points |
| Elliptical Arc | `19` with the angles of both ends: level at the first point, upright at the last |
| pattern of lines | `29` with the number 0-15 |
| Rotate | flag `10` and a matrix in front of the object |
| Group | `20` with the number of records in it (pens included) and the area |

Ours: a turned rectangle becomes a polygon, a turned ellipse a closed curve. WP Draw opened a drawing of ours with all of
these, and took the group as one. To draw curves in the lab, the private copy of `xwpdraw` also must not grab the X server,
or `xdotool` waits for ever.

Values below zero go down from a zero line between the marks; WP prints this picture as it is shown here. Values
are kept in thousandths. A sheet can have 999 rows and columns; the editor shows 60 and keeps the rest.

What wordexact keeps: settings it has no name for stay as they are. What it does not: its own picture of a
chart is flat, so a chart of WP that is three-dimensional, horizontal or percent
becomes flat in the picture once it is changed here. In WP's editor it is as before.

Files of older versions of wordexact, with a description of their own in the picture, are still read.

## 10. Labels

A paper size code (`D1 11`) after a label code (`D1 12`) does not end the labels if it has the size of their
sheet. Any other size ends them; the margins of the label stay. (`buscard1.wpt` to `buscard4.wpt`.)

## 11. Macro commands

`BoxContentType (Image!)` must come before `BoxImageRetrieve`. Lengths need units. The size of an equation is
`BoxEquationFontSize`. `GraphicsLineCreate` has no parameter in WP; `GraphicsLineType (Vertical!)` follows it, and
a color counts only after `GraphicsLineUseColor (No!)`: lines of `GraphicsLineCreate`, `HLineCreate` and
`VLineCreate` have the color of their style. Patterns are `FillSetWPG2 (set; number)` and dashes
`LineSegmentSetWPG2 (set; number)`, with the set 0. `BoxBorder` leaves the fill alone and `BoxFill` the border. `crates/wp-core/src/macro_graphics.rs` has the commands.

## 12. How to check

    python3 scripts/gate_phase11_unknown.py --only 'shapes|styled_boxes|graphics_styles|equation|chart|drawing'
    python3 scripts/test_graphics_gui_xvfb.py
    cargo test -p wp-core --test draw_objects --test equations --test native_graphics --test graphics_review
    python3 scripts/gate_phase13_canvas.py --only phase9_m3
