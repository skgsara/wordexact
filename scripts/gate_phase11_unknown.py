#!/usr/bin/env python3
"""Phase 11 gate: live WordPerfect 8.1 knows every code wordexact writes.

One document per feature family is built with `wp-cli json`, opened in the genuine `xwp` with
Reveal Codes on, and saved again by WP. A document fails when

  - WP shows an `[Unknown]` chip for one of its codes, in the text (table cells are part of
    it) or inside a footnote, an endnote, a header, a footer, a watermark, a text box or a
    comment,
  - WP's saved file has fewer codes of some kind than the file it opened, or lacks a kind of
    prefix packet that was there, or
  - WP does not save the file within the time limit.

What is inside a note, a header, a box or a comment is looked at in WP's own editing window
for it: after the document is saved, the macro goes on with `FootnoteEdit (1)`,
`HeaderA (Edit!)`, `BoxEdit (1)` and `BoxContentEdit ()`, `CommentEdit ()` and so on, one
WP run for each, and the Reveal Codes window of that editing window is read in the same way.
At most five notes of a kind and five boxes are opened for one document.

How `[Unknown]` is found: no picture of the chip is kept in the repository. Each run makes two
small files, one plain and one with a code nobody defines (`DB 7F`) at its end, and takes the
part of the screen in which they differ as the picture of the chip. A third file with two such
codes in other places must then show exactly two; otherwise the run stops with exit code 2.
The Reveal Codes window is stepped through eight lines at a time until it stops changing.
The detector is also tried inside a footnote: a file with the undefined code at the end of
its footnote must show one chip in the footnote window and none in the text.

Needs the reference setup of reference/NOTES.md (Docker, Xvfb, xdotool, reference/sysroot),
Pillow and a built wp-cli. Exit code 0 when every document passes, 1 otherwise, 2 when WP
cannot be run or the detector fails its own check.

  python3 scripts/gate_phase11_unknown.py [--display 97] [--out DIR] [--only REGEX] [FILE.wpd ...]

Files named on the command line are checked in place of the generated documents.
"""

from __future__ import annotations

import argparse
import collections
import hashlib
import json
import os
import re
import shutil
import subprocess
import sys
import time
from pathlib import Path

from PIL import Image, ImageChops

sys.path.insert(0, str(Path(__file__).resolve().parent))
import compare_real_files as C  # noqa: E402
import gate_phase10_live as G  # noqa: E402

MACRO = """Application (A1; "WordPerfect"; Default; "US")
FileOpen ("/batch/in/{n}.wp")
RevealCodes (On!)
PosDocVeryTop ()
FileSave ("/batch/out/{n}.wpd"; WordPerfect_60!; Yes!)
"""
# A variable-length function of a group WP uses, with a subgroup it does not define.
UNDEFINED_CODE = bytes([0xDB, 0x7F, 0x0A, 0x00, 0x00, 0x00, 0x00, 0x0A, 0x00, 0xDB])

IMAGE_BOX = {"kind": "image", "anchor": "paragraph", "horiz_align": "left", "wrap": "square_right",
             "width_wpu": 2100, "height_wpu": 1400, "border": {"style": "double", "thickness_wpu": 12, "rgb": [0, 0, 0]},
             "caption_pos": "bottom_outside", "caption_label": "Fig 1"}
TEXT_BOX = {"kind": "text_box", "anchor": "paragraph", "horiz_align": "center", "wrap": "neither_side",
            "width_wpu": 5400, "height_wpu": 780, "fill_rgb": [240, 244, 250],
            "border": {"style": "single", "thickness_wpu": 14, "rgb": [42, 98, 168]}}
VECTOR_SCENE = {"width_wpu": 2400, "height_wpu": 1400, "bg_rgb": [248, 250, 254], "shapes": [
    {"type": "rect", "x": 120, "y": 140, "w": 1100, "h": 720, "radius_wpu": 80, "fill_rgb": [205, 224, 248],
     "stroke_rgb": [0, 0, 0], "stroke_wpu": 12}]}
CHART = {"chart_type": "bar", "title": "Quarterly Sales", "x_label": "Quarter", "y_label": "USD",
         "categories": ["Q1", "Q2"], "series": [{"name": "North", "values_milli": [120000, 185000], "rgb": [42, 98, 168]}],
         "width_wpu": 4200, "height_wpu": 2100}
CHART_BOX = {"kind": "chart", "anchor": "paragraph", "horiz_align": "center", "wrap": "neither_side",
             "width_wpu": 4200, "height_wpu": 2100, "caption_pos": "bottom_outside", "caption_label": "Fig 3"}
TABLE_META = {"name": "Table1", "header_rows": 1, "default_border": {"style": "double", "thickness_wpu": 12, "rgb": [0, 0, 0]},
              "header_fill_rgb": [208, 216, 232], "header_shading_pct": 0, "alt_row_fill_rgb": [242, 244, 248],
              "alt_row_shading_pct": 0}


def cursor(s: G.Session) -> int:
    return s.send(cmd="dump_reveal_codes")["cursor"]


def hyperlink(s):
    s.send(cmd="insert_bookmark", name="bm1")
    s.text("Link doc ")
    s.send(cmd="insert_hyperlink", target="https://example.org/spec", bookmark="", label="External Spec")
    s.text(" and ")
    s.send(cmd="insert_hyperlink", target="", bookmark="bm1", label="Jump")
    s.enter()


def toc_index_toa(s):
    s.text("Contents")
    s.enter()
    s.send(cmd="insert_def_toc", num_levels=2, format="follows_entry")
    s.text("Index")
    s.enter()
    s.send(cmd="insert_def_index", format="follows_entry")
    s.text("Authorities")
    s.enter()
    s.send(cmd="insert_def_toa", section="Cases", format="follows_entry", underlining_allowed=True)
    s.text("List")
    s.enter()
    s.send(cmd="insert_def_list", name="Figures")
    s.send(cmd="press_key", key="ctrl+enter")
    a = cursor(s)
    s.text("Section Findings")
    s.send(cmd="mark_toc", level=1, start=a, end=cursor(s))
    s.send(cmd="insert_index_mark", heading="Pagination", subheading="Soft")
    s.send(cmd="insert_toa_full", section="Cases", short_form="Smith", full_text="Smith v. Doe, 123 U.S. 456")
    s.enter()
    a = cursor(s)
    s.text("Figure one")
    s.send(cmd="mark_list", name="Figures", start=a, end=cursor(s))
    s.enter()
    s.send(cmd="press_key", key="ctrl+enter")
    s.send(cmd="insert_toa_short", short_form="Smith")
    s.text("More text")
    s.enter()
    s.send(cmd="generate")


def crossref(s):
    s.text("See page ")
    s.send(cmd="insert_cross_ref", kind="page", target="tgt")
    s.text(" for details.")
    s.enter()
    s.send(cmd="press_key", key="ctrl+enter")
    s.send(cmd="insert_cross_ref_target", name="tgt")
    s.text("Target text")
    s.enter()
    s.send(cmd="generate")


def subdoc(s):
    s.text("Master doc")
    s.enter()
    s.send(cmd="insert_subdoc_link", path="sub.wpd")
    s.enter()
    s.text("After")
    s.enter()


def imagebox(s):
    s.send(cmd="insert_image_box", synthetic="png_gradient", **{"def": IMAGE_BOX}, caption="Fig 1: Raster")
    s.text("Text beside the image box.")
    s.enter()


def textbox(s):
    s.send(cmd="insert_text_box", text="Callout inside a text box.", **{"def": TEXT_BOX})
    s.enter()
    s.text("After text box")
    s.enter()


def vectorbox(s):
    s.send(cmd="insert_vector_box", scene=VECTOR_SCENE,
           **{"def": {"kind": "image", "anchor": "paragraph", "width_wpu": 2400, "height_wpu": 1400}})
    s.text("Vector")
    s.enter()


def graphline(s):
    s.text("Line below")
    s.enter()
    s.send(cmd="insert_graphics_line", vertical=False, rgb=[0, 0, 0])
    s.enter()
    s.send(cmd="insert_graphics_line", vertical=True, rgb=[0, 0, 0])
    s.text("x")
    s.enter()


def equation(s):
    s.text("Euler inline: ")
    s.send(cmd="insert_equation_box", source="e^{i pi} + 1 = 0", inline=True)
    s.text(" ok.")
    s.enter()
    s.send(cmd="insert_equation_box", source="x = {-b +- sqrt{b^2 - 4ac}} over {2a}", inline=False,
           **{"def": {"kind": "equation", "anchor": "paragraph", "horiz_align": "center", "width_wpu": 4000, "height_wpu": 800}})
    s.enter()


def chart(s):
    s.send(cmd="insert_chart_box", chart=CHART, **{"def": CHART_BOX}, caption="Fig 3: Bar")
    s.enter()
    s.text("After chart")
    s.enter()


def tableformula(s):
    s.text("Table doc")
    s.enter()
    s.send(cmd="insert_table", cols=3, rows=3, cells=["Item", "Qty", "Total", "A", "2", "", "B", "3", ""])
    s.send(cmd="table_move_cell", dir="prev")
    s.send(cmd="table_set_cell_formula", row=1, col=2, formula="B2*10", num_format={"currency": 2})
    s.send(cmd="table_set_cell_formula", row=2, col=2, formula="SUM(B2:B3)", num_format={"currency": 2})
    s.send(cmd="table_set_cell_style", row=1, col=1, style={
        "num_format": {"currency": 2}, "vert_align": "center",
        "border_top": {"style": "dashed", "thickness_wpu": 10, "rgb": [96, 96, 96]}})
    s.send(cmd="table_set_pro_meta", meta=TABLE_META)
    s.send(cmd="recalculate_tables")


def floatcell(s):
    s.text("Table doc")
    s.enter()
    s.send(cmd="insert_table", cols=2, rows=2, cells=["1", "2", "3", "4"])
    s.send(cmd="move_cursor", direction="doc_end")
    s.enter()
    s.text("Total: ")
    s.send(cmd="insert_floating_cell", name="TotalAmt", formula="Table A.A1+Table A.B2", num_format={"currency": 2})
    s.text(" end")
    s.enter()
    s.send(cmd="recalculate_tables")


def mergeform(s):
    def code(kind, arg=""):
        s.send(cmd="insert_merge_code", kind=kind, arg=arg)

    code("date")
    s.text("\n")
    s.send(cmd="insert_merge_field", name="Name")
    s.text("\nDear ")
    s.send(cmd="insert_merge_field", name="Name")
    s.text(",\n")
    code("if", "Tier=Gold")
    s.text("Gold")
    code("else")
    s.text("Std")
    code("endif")
    s.text("\n")
    code("ifnotblank", "Note")
    s.text("Note: ")
    code("endif")
    code("ifblank", "Note")
    s.text("none")
    code("endif")
    code("nextrecord")
    s.text("\nBye")


def mergedata(s):
    s.send(cmd="insert_merge_field_names", names=["Name", "Tier", "Note"])
    for record in (("Alice", "Gold", "Hi"), ("Bob", "Std", "")):
        for value in record:
            if value:
                s.text(value)
            s.send(cmd="insert_merge_end_field")
        s.send(cmd="insert_merge_end_record")


def date(s):
    s.text("Date code: ")
    s.send(cmd="insert_date_code")
    s.enter()
    s.send(cmd="insert_date_format", format="[Day #] [Month] [Year(4)#]")
    s.send(cmd="insert_date_code")
    s.enter()


def labels(s):
    s.send(cmd="create_labels", preset="avery5160",
           entries=["Alice\n100 River Rd\nAustin, TX 78701", "Bob\n200 Oak St\nPortland, OR 97201"])


def labels_insert(s):
    s.send(cmd="insert_labels", preset="avery5160")
    s.text("Label one")
    s.send(cmd="press_key", key="ctrl+enter")
    s.text("Label two")


def subdivide(s):
    s.send(cmd="subdivide_page", columns=2, rows=2)
    s.text("Part one")
    s.send(cmd="press_key", key="ctrl+enter")
    s.text("Part two")


def envelope(s):
    s.send(cmd="create_envelope", size="com10", return_address="wordexact Press\n10 Main St\nAustin, TX 78701",
           mailing_address="Jane Doe\n456 Sunset Blvd\nBeverly Hills, CA 90210-1234", include_postnet=True, append=False)


def comment(s):
    s.text("Before ")
    s.send(cmd="insert_comment", text="REVIEWER NOTE")
    s.text("after.")
    s.enter()


def watermark(s):
    s.send(cmd="insert_watermark", kind="a", occurrence="every", text="DRAFT", shading_pct=25)
    s.text("Body with watermark.")
    s.enter()


def notes(s):
    s.text("Footnote ref")
    s.send(cmd="insert_footnote", text="First footnote.")
    s.text(" and endnote")
    s.send(cmd="insert_endnote", text="An endnote.")
    s.enter()
    s.send(cmd="insert_endnote_placement", restart_numbering=False)


def highlight_colour(s):
    a = cursor(s)
    s.text("Highlighted words")
    s.send(cmd="highlight", start=a, end=cursor(s))
    s.enter()
    s.send(cmd="insert_text_color", r=255, g=0, b=0)
    s.text("Red")
    s.enter()


def headers_pages(s):
    s.send(cmd="insert_header_footer", kind="headera", occurrence="all", text="Running head")
    s.send(cmd="insert_page_number_position", position="bottom_center")
    s.text("Page one")
    s.send(cmd="press_key", key="ctrl+enter")
    s.text("Page two")
    s.enter()

def format_menu(s):
    """Line numbers, a drop cap, borders, hidden text, typesetting (docs/re/35)."""
    for command in (
          {"cmd": "insert_text", "text": "First paragraph of some length.\nSecond paragraph.\nThird one here.\nFourth."},
          {"cmd": "press_key", "key": "ctrl+Home"},
          {"cmd": "set_page_border", "border": "Thick/Thin 2", "fill": "5% Fill", "only_this": True},
          {"cmd": "set_two_sided", "edge": 1, "offset_wpu": 300, "duplex": "long"},
          {"cmd": "set_line_numbering", "interval": 2, "from_margin": True},
          {"cmd": "set_line_number_method", "method": 4}, {"cmd": "set_line_number", "number": 3},
          {"cmd": "set_drop_cap", "lines": 2, "margin_percent": 50, "border": "Shadow", "fill": "20% Fill",
           "font": "Helve-WP"},
          {"cmd": "press_key", "key": "ctrl+End"},
          {"cmd": "set_paragraph_border", "border": "Gray Mat", "fill": "Waves", "border_color": [255, 0, 0, 100],
           "fill_colors": [[0, 0, 255, 100], [255, 255, 255, 100]], "only_this": True},
          {"cmd": "insert_text", "text": " More"}, {"cmd": "insert_overstrike", "text": "a/"},
          {"cmd": "insert_printer_command", "text": "%<65>"},
          {"cmd": "set_typesetting", "leading_wpu": 60, "kerning": True, "justification_limits": [50, 300],
           "baseline_placement": True},
          {"cmd": "toggle_hidden_text", "from": 20, "to": 30},
          {"cmd": "set_redline_method", "method": "alternating", "character": "#"},
          {"cmd": "set_initial_font", "family": "Helve-WP", "size_50pt": 700}):
        s.send(**command)


def note_options(s):
    """Options and steps of notes, with each kind of separator."""
    for command in (
          {"cmd": "insert_text", "text": "Text"},
          {"cmd": "set_note_options", "below_text": True, "continued_message": True, "restart_each_page": True,
           "space_wpu": 300, "keep_together_wpu": 900,
           "separator": {"style": "Triple 2", "place": 4, "position_wpu": 2400, "width_wpu": 2000, "above_wpu": 100,
                         "below_wpu": 240}},
          {"cmd": "insert_footnote", "text": "first"}, {"cmd": "step_note_number", "up": True},
          {"cmd": "insert_footnote", "text": "second"}, {"cmd": "step_note_number", "up": False},
          {"cmd": "insert_footnote", "text": "third"},
          {"cmd": "set_note_options", "endnote": True, "space_wpu": 400, "keep_together_wpu": 900},
          {"cmd": "step_note_number", "endnote": True, "up": True}, {"cmd": "insert_endnote", "text": "end"}):
        s.send(**command)


FAMILIES = {f.__name__: f for f in (
    G.outline, G.styles, G.table, hyperlink, toc_index_toa, crossref, subdoc, imagebox, textbox, vectorbox,
    graphline, equation, chart, tableformula, floatcell, mergeform, mergedata, date, labels, labels_insert,
    subdivide, envelope, comment, watermark, notes, highlight_colour, headers_pages, format_menu, note_options)}


def build(cli: Path, name: str, dest: Path) -> str | None:
    """Make the document of one family; the error text if wp-cli refused a command."""
    s = G.Session(cli)
    try:
        s.send(cmd="new_doc")
        FAMILIES[name](s)
        s.send(cmd="save_wpd", path=str(dest))
        return None
    except RuntimeError as e:
        return str(e)
    finally:
        s.close()


PER_KIND = 5
AREAS = {(0xD6, 0): "HeaderA", (0xD6, 1): "HeaderB", (0xD6, 2): "FooterA", (0xD6, 3): "FooterB",
         (0xD6, 4): "WatermarkA", (0xD6, 5): "WatermarkB"}


def subdocuments(data: bytes) -> list[tuple[str, str]]:
    """(label, macro lines that open it) for every text WP keeps outside the document text."""
    w = C.Wpd(data)
    out: list[tuple[str, str]] = []
    seen: collections.Counter = collections.Counter()
    boxes = 0
    for b, sub, _flags, pids, nd in w.main:
        if (b, sub) in AREAS:
            # A code with an occurrence of 0 ends the header; it has no text.
            name = AREAS[(b, sub)]
            if not seen[name] and any(w.packets.get(p, (0, b""))[0] == 0x08 for p in pids):
                out.append((name, f"{name} (Edit!)"))
            seen[name] += 1
        elif (b, sub) in ((0xD7, 0x00), (0xD7, 0x02)):
            name = "Footnote" if sub == 0 else "Endnote"
            seen[name] += 1
            if seen[name] <= PER_KIND:
                out.append((f"{name}{seen[name]}", f"{name}Edit ({seen[name]})"))
        elif b == 0xDF and sub in (0, 1, 2):
            boxes += 1
            # A box with text names a subdocument packet and no picture.
            kinds = [w.packets.get(p, (0, b""))[0] for p in pids]
            if 0x08 in kinds and 0x40 not in kinds and 0x64 not in kinds and seen["Box"] < PER_KIND:
                seen["Box"] += 1
                out.append((f"Box{boxes}", f"BoxEdit ({boxes})\nBoxContentEdit ()"))
        elif (b, sub) == (0xD4, 0x1D) and not seen["Comment"]:
            seen["Comment"] += 1
            out.append(("Comment", "PosDocBottom ()\nCommentEdit ()"))
    return out


def with_code_in_packet(data: bytes, pid: int) -> bytes:
    """`data` with the undefined code at the end of the text of prefix packet `pid`."""
    index = C.u16(data, 14) or 16
    entry = index + 14 * pid
    size, offset = C.u32(data, entry + 6), C.u32(data, entry + 10)
    at = offset + size
    out = bytearray(data[:at] + UNDEFINED_CODE + data[at:])
    grow = len(UNDEFINED_CODE)
    out[entry + 6:entry + 10] = (size + grow).to_bytes(4, "little")
    # A packet of text blocks starts with their number, then offset and length of each.
    if data[entry] & 0x02 and C.u16(data, offset) == 1 and C.u32(data, offset + 2) + C.u32(data, offset + 6) == size:
        out[offset + 6:offset + 10] = (C.u32(data, offset + 6) + grow).to_bytes(4, "little")
    count = C.u16(data, index + 2)
    for k in range(1, count):
        e = index + 14 * k
        other = C.u32(data, e + 10)
        if other >= at and k != pid:
            out[e + 10:e + 14] = (other + grow).to_bytes(4, "little")
    out[4:8] = (C.u32(data, 4) + grow).to_bytes(4, "little")
    out[20:24] = len(out).to_bytes(4, "little")
    return bytes(out)


def with_codes(plain: bytes, at: list[int]) -> bytes:
    """`plain` with the undefined code put in at the given offsets of its text."""
    start = C.u32(plain, 4)
    body = plain[start:]
    for k in sorted(at, reverse=True):
        k = len(body) if k < 0 else k
        body = body[:k] + UNDEFINED_CODE + body[k:]
    out = bytearray(plain[:start] + body)
    out[20:24] = len(out).to_bytes(4, "little")
    return bytes(out)


def inventory(data: bytes) -> tuple[collections.Counter, set]:
    """Codes of the text by kind, and the kinds of prefix packets."""
    w = C.Wpd(data)
    codes = collections.Counter()
    for b, sub, _flags, _pids, _nd in w.main:
        if sub is not None:
            codes[f"{b:02X}.{sub:02X}"] += 1
        elif b >= 0xF0 and b != 0xF1:  # F1 is WP's own undo marker
            codes[f"{b:02X}"] += 1
    return codes, {f"{kind:02X}" for kind, _ in w.packets.values()}


class Screen:
    def __init__(self, wp: C.Xwp, work: Path):
        self.wp, self.work = wp, work
        self.env = dict(os.environ, DISPLAY=f":{wp.display}")

    def shot(self) -> Image.Image:
        png = self.work / "frame.png"
        self.wp.shot(png)
        return Image.open(png).convert("L")

    def down(self) -> None:
        # Without a window manager keys go to the window under the pointer.
        subprocess.run(["xdotool", "mousemove", "400", "300", "key", "--delay", "40", *["Down"] * 8],
                       env=self.env, capture_output=True)

    def frames(self, limit: int = 60) -> list[Image.Image]:
        """The window while the cursor goes down through the document, until nothing changes."""
        out, seen = [], set()
        for _ in range(limit):
            im = self.shot()
            digest = hashlib.sha256(im.tobytes()).hexdigest()
            if digest in seen:
                break
            seen.add(digest)
            out.append(im)
            self.down()
            time.sleep(0.6)
        return out


def count_template(frame: Image.Image, template: Image.Image) -> int:
    """How often `template` occurs in `frame`, pixel for pixel."""
    fw, fh = frame.size
    tw, th = template.size
    rows = [frame.tobytes()[y * fw:(y + 1) * fw] for y in range(fh)]
    trows = [template.tobytes()[y * tw:(y + 1) * tw] for y in range(th)]
    hits = 0
    for y in range(fh - th + 1):
        x = rows[y].find(trows[0])
        while x >= 0:
            if all(rows[y + k][x:x + tw] == trows[k] for k in range(1, th)):
                hits += 1
            x = rows[y].find(trows[0], x + 1)
    return hits


def open_in_wp(wp: C.Xwp, cli: Path, batch: Path, n: int, src: Path, stall: float,
               enter: str = "") -> tuple[str, float, Path]:
    """Open `src` in WP and save it; with `enter`, go on into one of its subdocuments."""
    shutil.copyfile(src, batch / "in" / f"{n}.wp")
    saved = batch / "out" / f"{n}.wpd"
    saved.unlink(missing_ok=True)
    source = MACRO.format(n=n) + (enter + "\nPosDocVeryTop ()\n" if enter else "")
    status, secs = G.run_macro(wp, cli, batch, source, saved, stall)
    time.sleep(3.0 if enter else 2.0)  # the window is drawn after the file is saved
    return status, secs, saved


def chips_inside(wp: C.Xwp, cli: Path, batch: Path, n: int, src: Path, stall: float, screen: "Screen",
                 template: Image.Image, enter: str, shot: Path) -> tuple[int | None, Image.Image | None]:
    """`[Unknown]` chips in the editing window that `enter` opens; None if WP did not get there.

    WP got there when its window differs from the one that shows the document itself."""
    status, _, _ = open_in_wp(wp, cli, batch, n, src, stall)
    if status != "ok":
        wp.stop()
        return None, None
    plain = screen.shot()
    wp.stop()
    status, _, _ = open_in_wp(wp, cli, batch, n, src, stall, enter)
    if status != "ok":
        wp.stop()
        return None, None
    first = screen.shot()
    if hashlib.sha256(first.tobytes()).digest() == hashlib.sha256(plain.tobytes()).digest():
        first.save(shot)
        wp.stop()
        return None, first
    frames = screen.frames()
    wp.stop()
    best = max(frames, key=lambda f: count_template(f, template))
    return count_template(best, template), best


def chip_template(wp: C.Xwp, cli: Path, batch: Path, out: Path, stall: float) -> Image.Image | None:
    """The picture of WP's `[Unknown]` chip, taken from this run's own screen."""
    s = G.Session(cli)
    try:
        s.send(cmd="new_doc")
        s.text("One two three")
        s.send(cmd="save_wpd", path=str(out / "probe_plain.wpd"))
    finally:
        s.close()
    plain = (out / "probe_plain.wpd").read_bytes()
    (out / "probe_one.wpd").write_bytes(with_codes(plain, [-1]))
    text_len = len(plain) - C.u32(plain, 4)
    (out / "probe_two.wpd").write_bytes(with_codes(plain, [text_len - 9, text_len - 5]))
    screen = Screen(wp, out)
    shots = {}
    for n, name in enumerate(("probe_plain", "probe_one", "probe_two"), 9001):
        status, _, _ = open_in_wp(wp, cli, batch, n, out / f"{name}.wpd", stall)
        if status != "ok":
            print(f"gate: WP did not save {name}.wpd ({status})", file=sys.stderr)
            wp.stop()
            return None
        shots[name] = screen.shot()
        shots[name].save(out / f"{name}.png")
        wp.stop()
    box = ImageChops.difference(shots["probe_plain"], shots["probe_one"]).getbbox()
    if not box:
        print("gate: WP shows nothing for an undefined code", file=sys.stderr)
        return None
    template = shots["probe_one"].crop(box)
    template.save(out / "unknown_chip.png")
    found = [count_template(shots[name], template) for name in ("probe_plain", "probe_one", "probe_two")]
    if found != [0, 1, 2]:
        print(f"gate: the chip detector found {found} chips in the probe files, expected [0, 1, 2]", file=sys.stderr)
        return None
    # The same inside a footnote: one chip in its window, none in the text.
    s = G.Session(cli)
    try:
        s.send(cmd="new_doc")
        s.text("Note here")
        s.send(cmd="insert_footnote", text="Inside the note.")
        s.send(cmd="save_wpd", path=str(out / "probe_note_plain.wpd"))
    finally:
        s.close()
    plain = (out / "probe_note_plain.wpd").read_bytes()
    note = next(pids[0] for b, sub, _f, pids, _nd in C.Wpd(plain).main if (b, sub) == (0xD7, 0x00))
    (out / "probe_note.wpd").write_bytes(with_code_in_packet(plain, note))
    status, _, _ = open_in_wp(wp, cli, batch, 9004, out / "probe_note.wpd", stall)
    in_text = count_template(screen.shot(), template) if status == "ok" else None
    wp.stop()
    in_note, picture = chips_inside(wp, cli, batch, 9004, out / "probe_note.wpd", stall, screen, template,
                                    "FootnoteEdit (1)", out / "probe_note_not_opened.png")
    if picture is not None:
        picture.save(out / "probe_note.png")
    if (in_text, in_note) != (0, 1):
        print(f"gate: an undefined code in a footnote gave {in_text} chips in the text and {in_note} in the "
              "footnote window, expected 0 and 1", file=sys.stderr)
        return None
    return template


def main() -> int:
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument("files", nargs="*", type=Path, help="check these .wpd files in place of the generated ones")
    ap.add_argument("--display", type=int, default=97, help="free X display number for Xvfb")
    ap.add_argument("--out", type=Path, default=C.REF / "gate_phase11", help="directory for files, shots and the report")
    ap.add_argument("--wp-cli", type=Path, default=G.default_cli())
    ap.add_argument("--stall", type=float, default=40, help="seconds to wait for WP's saved file")
    ap.add_argument("--only", help="regular expression on the family names")
    ap.add_argument("--name", default=f"wordexact_gate11_{os.getpid()}", help="name of the Docker container")
    args = ap.parse_args()
    tools = ("docker", "Xvfb", "xdotool", "import")
    if not (C.SYSROOT / "usr/lib/wp8/wpbin/xwp").is_file() or not all(shutil.which(t) for t in tools):
        print("gate: WP 8.1, Docker, Xvfb, xdotool or ImageMagick is missing; see reference/NOTES.md", file=sys.stderr)
        return 2
    out = args.out.resolve()
    (out / "made").mkdir(parents=True, exist_ok=True)
    (out / "wp_saved").mkdir(exist_ok=True)
    cli = args.wp_cli.resolve()
    batch = out / "batch"
    G.prepare_batch(batch)

    results = []
    todo: list[tuple[str, Path]] = []
    if args.files:
        todo = [(p.stem, p.resolve()) for p in args.files]
    else:
        # The document that a subdocument link names.
        G.generate(cli, "styles", batch / "in" / "sub.wpd")
        for name in FAMILIES:
            if args.only and not re.search(args.only, name):
                continue
            dest = out / "made" / f"{name}.wpd"
            error = build(cli, name, dest)
            if error:
                results.append({"family": name, "pass": False, "error": f"wp-cli: {error}"})
                print(f"FAIL {name}: wp-cli: {error}", flush=True)
            else:
                todo.append((name, dest))

    with C.Xwp(args.display, batch) as wp:
        wp.name = args.name
        template = chip_template(wp, cli, batch, out, args.stall)
        if template is None:
            return 2
        screen = Screen(wp, out)
        for n, (name, path) in enumerate(todo, 1):
            status, secs, saved = open_in_wp(wp, cli, batch, n, path, args.stall)
            r = {"family": name, "status": status, "secs": secs}
            if status == "ok":
                frames = screen.frames()
                r["frames"] = len(frames)
                r["unknown_chips"] = max((count_template(f, template) for f in frames), default=0)
                if r["unknown_chips"]:
                    best = max(frames, key=lambda f: count_template(f, template))
                    best.save(out / f"{name}_unknown.png")
                shutil.copyfile(saved, out / "wp_saved" / f"{name}.wpd")
                before, packets_before = inventory(path.read_bytes())
                after, packets_after = inventory(saved.read_bytes())
                r["codes_lost"] = {k: [v, after[k]] for k, v in sorted(before.items()) if after[k] < v}
                r["codes_added"] = {k: after[k] - before[k] for k in sorted(after) if after[k] > before[k]}
                r["packets_lost"] = sorted(packets_before - packets_after)
            else:
                wp.shot(out / f"{name}_{status}.png")
            wp.stop()
            # Notes, headers, footers, watermarks, text boxes and comments, each in its own window.
            r["inside"] = {}
            if status == "ok":
                for label, enter in subdocuments(path.read_bytes()):
                    chips, picture = chips_inside(wp, cli, batch, n, path, args.stall, screen, template, enter,
                                                  out / f"{name}_{label}_not_opened.png")
                    r["inside"][label] = chips
                    if chips and picture is not None:
                        picture.save(out / f"{name}_{label}_unknown.png")
            inside_ok = all(chips == 0 for chips in r["inside"].values())
            r["pass"] = (status == "ok" and not r["unknown_chips"] and not r["codes_lost"] and not r["packets_lost"]
                         and inside_ok)
            results.append(r)
            why = "" if r["pass"] else f" {json.dumps(r)}"
            opened = f", inside: {' '.join(r['inside'])}" if r["inside"] else ""
            print(f"{'PASS' if r['pass'] else 'FAIL'} {name} ({status}, {secs} s, {r.get('frames', 0)} frames{opened}){why}",
                  flush=True)

    passed = sum(r["pass"] for r in results)
    summary = {
        "documents": len(results),
        "passed": passed,
        "with_unknown_chip": sum(bool(r.get("unknown_chips")) for r in results),
        "subdocuments_opened": sum(len(r.get("inside", {})) for r in results),
        "subdocuments_with_unknown_chip": sum(bool(c) for r in results for c in r.get("inside", {}).values()),
        "subdocuments_not_opened": sum(c is None for r in results for c in r.get("inside", {}).values()),
        "with_lost_code_or_packet": sum(bool(r.get("codes_lost") or r.get("packets_lost")) for r in results),
        "not_saved_by_wp": sum(r.get("status") not in (None, "ok") for r in results),
    }
    (out / "report.json").write_text(json.dumps({"summary": summary, "results": results}, indent=1))
    print(json.dumps(summary))
    return 0 if results and passed == len(results) else 1


if __name__ == "__main__":
    sys.exit(main())
