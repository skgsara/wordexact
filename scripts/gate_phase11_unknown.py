#!/usr/bin/env python3
"""Phase 11 gate: live WordPerfect 8.1 knows every code wordexact writes.

One document per feature family is built with `wp-cli json`, opened in the genuine `xwp` with
Reveal Codes on, and saved again by WP. A document fails when

  - WP shows an `[Unknown]` chip for one of its codes, in the text (table cells are part of
    it) or inside a footnote, an endnote, a header, a footer, a watermark, a text box, the
    caption of a box, a comment or a Delay code,
  - WP's equation editor does not open an equation, or the source that WP saves after a
    character was typed in front of it is not the old one with that character,
  - WP's saved file has fewer codes of some kind than the file it opened, or lacks a kind of
    prefix packet that was there, or
  - WP does not save the file within the time limit.

What is inside a note, a header, a box or a comment is looked at in WP's own editing window
for it: after the document is saved, the macro goes on with `FootnoteEdit (1)`,
`HeaderA (Edit!)`, `BoxEdit (1)` and `BoxContentEdit ()` or `BoxCaptionEdit ()`,
`CommentEdit ()` and so on, one WP run for each, and the Reveal Codes window of that editing
window is read in the same way. No macro command opens the codes that a Delay code holds: its
chip is clicked twice in the Reveal Codes window, which opens WP's window for them. At most five
notes of a kind, five boxes, five captions and five equations are opened for one document.

How `[Unknown]` is found: no picture of the chip is kept in the repository. Each run makes two
small files, one plain and one with a code nobody defines (`DB 7F`) at its end, and takes the
part of the screen in which they differ as the picture of the chip. A third file with two such
codes in other places must then show exactly two; otherwise the run stops with exit code 2.
The Reveal Codes window is stepped through eight lines at a time until it stops changing.
The detector is also tried inside a footnote, a caption and a Delay code: a file with the
undefined code at the end of that text must show one chip in its window and none in the text.
(The codes of a Delay code are also shown where they take effect, so there the file ends first.)

Needs the reference setup of reference/NOTES.md (Docker, Xvfb, xdotool, reference/sysroot),
Pillow and a built wp-cli. Exit code 0 when every document passes, 1 otherwise, 2 when WP
cannot be run or the detector fails its own check.

  python3 scripts/gate_phase11_unknown.py [--display 97] [--jobs 2] [--out DIR] [--only REGEX] [FILE.wpd ...]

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
from concurrent.futures import ThreadPoolExecutor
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
    s.enter()
    for source in ("2 left ( stack {alpha # beta} right )", "longdiv 5 25", "M bar + matrix {a & b # c & d}"):
        s.send(cmd="insert_styled_box", style="Inline Equation", text=source, equation_size_50pt=900,
               equation_rgb=[255, 0, 0, 100], equation_face="Times New Roman")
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
    """Line numbers, a drop cap, borders, hidden text, typesetting (docs/re/37)."""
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


def captions(s):
    above = dict(TEXT_BOX, caption_pos="top_outside", caption_label="")
    s.send(cmd="insert_text_box", text="Text in a box.", **{"def": above}, caption="Above the text")
    s.text("After")
    s.enter()
    s.send(cmd="insert_equation_box", source="a over b", inline=False, caption="An equation", **{"def": {
        "kind": "equation", "anchor": "paragraph", "horiz_align": "center", "width_wpu": 4000, "height_wpu": 800,
        "caption_pos": "bottom_outside", "caption_label": ""}})
    s.enter()


def delay(s):
    s.text("Page one")
    s.send(cmd="insert_delay_codes", pages=1, margin_left_wpu=2400, margin_right_wpu=1800, justification="full",
           hyphenation=True, center_page="current")
    s.send(cmd="press_key", key="ctrl+enter")
    s.text("Page two")
    s.enter()


def gaps(s):
    s.send(cmd="play_macro", source='''Application (A1; "WordPerfect"; Default; "US")
UnderlineSpaces (No!)
UnderlineTabs (Yes!)
AttributeAppearanceToggle (Underline!)
Type ("one two")
Tab ()
Type ("three")
AttributeAppearanceToggle (Underline!)
HardReturn ()
LineCenter ()
Type ("mid")
EndCenterOrAlignment ()
Type ("after")
HardReturn ()
TabDecimal (Normal!)
Type ("12.50")
Tab ()
Type ("x")
HardReturn ()
TabSet (Relative!; {2i; TabCenter!; 3i; TabRightDot!})
TabKey ()
Type ("c")
HardReturn ()
ThousandsSeparator (".")
DecimalAlignmentCharacter (",")
Kerning (On!)
Type ("end")
HardReturn ()
''')


def sheetlink(s):
    sheet = str(C.REPO_ROOT / "tests/exchange/sheet.xlsx")
    for target in ("table", "text"):
        s.text(f"As {target}: ")
        s.send(cmd="insert_spreadsheet", path=sheet, range="A1:D5", target=target, link=True)
        s.send(cmd="press_key", key="ctrl+end")
        s.enter()
    s.text("end")


def sheetmerge(s):
    s.send(cmd="insert_spreadsheet", path=str(C.REPO_ROOT / "tests/exchange/sheet.xlsx"), range="A1:D5",
           target="merge_data", link=True)


PERSONAL = ["Ann Writer", "Editor", "Test Company", "12 Main Street", "Town, ST 12345", "555-1111", "555-2222"]


def template_forms(s):
    s.send(cmd="open_template", file="fax.wpt")


def template_invoice(s):
    s.send(cmd="fill_template", file="invoice.wpt", answers=["17", "Bob", "1 Side Road", "City", "30"], personal=PERSONAL)


def template_report(s):
    s.send(cmd="fill_template", file="report.wpt", answers=["Big Title", "Small title"], personal=PERSONAL)


def template_resume(s):
    s.send(cmd="fill_template", file="resume.wpt", answers=["Editor", "School of Life"], personal=PERSONAL)


def imported(ext):
    def family(s):
        s.send(cmd="import_file", path=str(C.REPO_ROOT / f"tests/exchange/rich.{ext}"))
    family.__name__ = f"import_{ext}"
    return family


def definitions(s):
    """Lists and tables with styles, page number formats, captions and a concordance (docs/re/40)."""
    s.text("Words of the text here")
    s.enter()
    for spec in (
          {"kind": "list", "name": "Pictures", "formats": ["follows_entry_parens"], "captions": "figure",
           "page_format": "p. [Pg #]", "styles": ["Index1"]},
          {"kind": "authorities", "name": "Cases", "formats": ["flush_right"], "underlining_allowed": False,
           "combine": False, "page_format": "[Chp #]-[Pg #]"},
          {"kind": "index", "formats": ["follows_entry"], "styles": ["List", "Index2"], "concordance": "/batch/in/words.wpd",
           "page_format": "[Vol #]/[Pg #]"},
          {"kind": "contents", "levels": 3, "formats": ["none", "follows_entry", "flush_right_dot_leader"],
           "wrap_last_level": True, "styles": ["TableOfCont2"], "page_format": "[Pg #] of [Tot Pages #]"}):
        s.send(cmd="insert_definition", **spec)
        s.enter()


def own_outlines(s):
    """Outline definitions of the user, with styles for the levels and with numbers only."""
    s.send(cmd="store_outline", name="Mine", description="My numbers", levels=["I-", "I.a)", "(1)", "1.", "a.", "i.", "0", "1"],
           with_styles=True)
    s.send(cmd="store_outline", name="Plain", levels=["1)", "a)", "i)", "1", "a", "i", "A", "I"])
    s.send(cmd="begin_outline", name="Mine")
    s.send(cmd="insert_outline_item", level=1)
    s.text("one")
    s.enter()
    s.text("two")
    s.enter()
    s.send(cmd="demote_outline")
    s.text("below")
    s.enter()
    s.send(cmd="insert_text", text="plain")
    s.enter()
    s.send(cmd="begin_outline", name="Plain")
    s.send(cmd="insert_outline_item", level=1)
    s.text("numbers only")


def wp_outlines(s):
    """WP's own outlines with the styles of their levels, and contents whose last level wraps."""
    down = "".join(f'HardReturn ()\nOutlineParagraphDemote ()\nType ("level {n}")\n' for n in range(2, 9))
    for name in ("Legal_2OutlnStyle", "HeadingsOutlnStyle", "BulletsOutlnStyle", "NumbersOutlnStyle"):
        s.send(cmd="play_macro", source=f'OutlineBeginNew ({name}!)\nType ("level 1")\n{down}PosDocBottom ()\n')
    s.send(cmd="play_macro", source="""HardReturn ()
ToCDefine (Yes!; ; {ToC1Style!; DefNone!; ToC2Style!; DefLeader!})
GenerateDoc (DontSave!; NoUndo!)""")


def style_settings(s):
    """Styles with a description, an Enter key that goes on with another style, codes at the end, and deleted ones."""
    s.send(cmd="play_macro", source="""StyleCreate ("Next"; ParagraphStyle!)
StyleCreate ("First"; ParagraphStyle!)
StyleEditBegin ("First"; CurrentDoc!)
StyleDescription ("goes on with Next")
StyleEnterKeySetting (LinkToStyle!)
StyleLinkTo ("Next")
StyleCodes (WithoutOffCodes!; CurrentDoc!)
AttributeAppearanceOn (Bold!)
SubstructureExit ()
StyleEditEnd (Save!)
StyleOn ("First")
Type ("one")
HardReturn ()
Type ("two")
HardReturn ()
StyleOff ()
StyleCreate ("Gone"; CharacterStyle!)
StyleEditBegin ("Gone"; CurrentDoc!)
StyleCodes (WithoutOffCodes!; CurrentDoc!)
AttributeAppearanceOn (Italics!)
SubstructureExit ()
StyleEditEnd (Save!)
StyleOn ("Gone")
Type ("three")
StyleDelete ("Gone"; LeavingCodes!; CurrentDoc!)""")


def page_links(s):
    """Generate with Build Hypertext Links: numbered bookmarks and links in lists, an index and a reference."""
    s.send(cmd="play_macro", source="""ToCDefine (No!; ; {ToC1Style!; DefLeader!})
ListDefinition ("LL"; ListStyle!; DefFlushRight!; NoBox!)
IndexDefinition (Heading: Index1Style!; Subheading: Index2Style!; NumMode: DefFollows!; PGCombine: Combine!)
HardPageBreak ()
Type ("Chapter one")
PosLineBegin ()
SelectLineEnd ()
ToCMark (1)
PosDocBottom ()
HardReturn ()
Type ("Listed")
PosLineBegin ()
SelectLineEnd ()
ListMark ("LL")
PosDocBottom ()
IndexMark ("head"; "sub")
CrossRefMarkTarget ("tt")
Type (" see ")
CrossRefMarkReference ("tt"; RefPage!)
HardPageBreak ()
IndexMark ("head"; "")
Type ("end")""")
    s.send(cmd="generate", links=True)


def counters(s):
    """A counter with three levels, its values and methods changed in the text. (WP drops the codes of a deleted
    counter when it opens the file again, also in a file of its own, so none is deleted here.)"""
    s.send(cmd="play_macro", source="""CounterCreate ("Mine"; Numbers!)
CounterEditLevel ("Mine"; 3)
CounterEditLevelMethod ("Mine"; 2; LowLetter!)
CounterDisplay ("Mine"; 1)
CounterSetValue ("Mine"; 4; 2)
CounterSetMethod ("Mine"; 1; UpperRoman!)
CounterIncrement ("Mine"; 1)
CounterDisplay ("Mine"; 1)
Type (" text")""")


def style_values(s):
    """Styles that change font, size, margins and spacing, and bring the old values back at their end."""
    s.send(cmd="play_macro", source="""StyleCreate ("Big"; ParagraphStyle!)
StyleEditBegin ("Big"; CurrentDoc!)
StyleCodes ()
Font ("Courier 10 Pitch")
FontSize (20p)
MarginLeft (2.0")
JustifyCenter ()
LineSpacing (1.5)
ParagraphSpacing (1.5)
TabAdd (2.25"; TabRight!)
SubstructureExit ()
StyleEditEnd (Save!)
StyleCreate ("Red"; CharacterStyle!)
StyleEditBegin ("Red"; CurrentDoc!)
StyleCodes ()
FontSize (16p)
TextColor ("Red"; 200; 0; 0)
Language ("DE")
SubstructureExit ()
StyleEditEnd (Save!)
StyleCreate ("A"; CharacterStyle!)
StyleEditBegin ("A"; CurrentDoc!)
StyleCodes ()
AttributeAppearanceOn (Bold!)
SubstructureExit ()
StyleEditEnd (Save!)
Type ("one")
StyleOn ("Big")
HardReturn ()
HardReturn ()
StyleOff ()
Type ("two ")
StyleOn ("Red")
Type ("three")
StyleOff ()
Type (" four ")
StyleOn ("A")
Type ("five")""")


def associated_styles(s):
    """An outline whose first level has a style of the document, and one that is deleted while it is used."""
    s.send(cmd="store_outline", name="Gone", levels=["I-", "a", "(1)", "1.", "a.", "i.", "0", "1"], with_styles=True)
    s.send(cmd="begin_outline", name="Gone")
    s.send(cmd="insert_outline_item", level=1)
    s.text("one")
    s.enter()
    s.text("two")
    s.send(cmd="delete_outline", name="Gone")
    s.enter()
    s.send(cmd="play_macro", source='StyleCreate ("Level own"; ParagraphStyle!)')
    s.send(cmd="store_outline", name="Mine", levels=["1.", "a.", "i.", "(1)", "(a)", "(i)", "1)", "a)"], with_styles=True,
           level_styles=["Level own", "Heading 2"])
    s.send(cmd="begin_outline", name="Mine")
    s.send(cmd="insert_outline_item", level=1)
    s.text("own style")
    s.enter()
    s.send(cmd="demote_outline")
    s.text("heading")


def note_styles(s):
    """The number of a note in the text and in the note, as the Styles Editor changes them."""
    s.text("Text")
    s.send(cmd="insert_footnote", text="first")
    s.send(cmd="set_note_number_style", endnote=False, in_note=False, before="(", after=")")
    s.send(cmd="set_note_number_style", endnote=False, in_note=True, before="", after="] ")
    s.text(" more")
    s.send(cmd="insert_footnote", text="second")
    s.send(cmd="insert_endnote", text="end")
    s.send(cmd="set_note_number_style", endnote=True, in_note=True, before="", after=". ")


def language(s):
    """Tools > Language: the language of a part of the text, and writing tools switched off."""
    s.text("One ")
    s.send(cmd="set_language", code="DE")
    s.text("zwei ")
    s.send(cmd="set_language", code="US", tools_off=True)
    s.text("three ")
    s.send(cmd="set_language", tools_off=False)
    s.text("four")


def greek_map(s):
    """Tools > Language > Character Mapping, with text in a note, which the map holds for too."""
    s.text("Καλημέρα κόσμε, word 123. ")
    s.send(cmd="insert_footnote", text="αβγ note")
    s.send(cmd="set_character_map", name="Greek")
    s.text("Ωραία")


def cyrillic_map(s):
    """The same with Cyrillic letters, set before the text is typed."""
    s.send(cmd="set_character_map", name="Cyrillic")
    s.text("Привет, мир! Hello 42. Їжак")


def macro_parts(s):
    """What macros write: a border with its own spacing, a note and a header typed from a macro, a style."""
    s.text("one")
    s.send(cmd="play_macro", source="""TextBorderCreate (SingleBorder!; Fill10!; ParagraphBorder!)
BorderSetSpacing (No!)
BorderInsideSpacing (0.1"; 0.1"; 0.1"; 0.1")
BorderOutsideSpacing (0.2"; 0.2"; 0.1"; 0.1")
TextBorderEnd (Save!)
FootnoteCreate ()
Type ("a note")
SubstructureExit ()
HeaderA (Create!)
Type ("a header")
SubstructureExit ()
HardReturn ()
StyleCreate ("Mine"; ParagraphStyle!; CreateFromCurrent!; CurrentDoc!)
StyleEditBegin ("Mine"; CurrentDoc!)
AttributeAppearanceOn (Italics!)
StyleEditEnd (Save!)
StyleOn ("Mine")
Type ("two")""")


def blocks(s):
    """Cells, rows and columns cut, copied and pasted, their look, and lines cut as a rectangle (docs/re/39)."""
    s.text("Lines one\nLines two\nLines six")
    at = cursor(s)
    s.send(cmd="select_block", kind="rectangle", anchor=at - 27, cursor=at - 2)
    s.send(cmd="cut_block")
    s.send(cmd="press_key", key="ctrl+End")
    s.send(cmd="paste_block")
    s.send(cmd="press_key", key="ctrl+End")
    s.enter()
    s.send(cmd="insert_table", cols=3, rows=3, cells=[f"{c}{r}" for r in "123" for c in "abc"])
    s.send(cmd="press_key", key="Up")
    b3 = cursor(s)
    s.send(cmd="select_block", kind="cells", anchor=b3, cursor=b3)
    s.send(cmd="format_cells", attribute=12, justify="center")
    for cells in ("row", "column", "selection"):
        s.send(cmd="select_block", kind="cells", anchor=b3, cursor=b3)
        s.send(cmd="cut_block", cells=cells, copy=True)
        s.send(cmd="set_cursor", pos=b3)
        s.send(cmd="paste_block")
    s.send(cmd="press_key", key="ctrl+End")
    s.send(cmd="paste_block")


def web_page(s):
    """View > Web Page: the codes WP puts into the style the document begins with (docs/re/39, section 15)."""
    s.text("First line\nSecond line with some words")
    s.send(cmd="set_web_page", on=True)
    s.send(cmd="set_web_page_properties", title="My page", base="https://example.org/", background=[250, 240, 230])
    for html in (False, True):
        s.send(cmd="set_web_style", custom_html=html)
        s.text("<hr>" if html else "one width")
        s.send(cmd="move_cursor", direction="doc_end")
        s.text(" and ")


def quick_typing(s):
    """What QuickCorrect makes of typed text: lists, lines, ordinals, links and marks (docs/re/39)."""
    s.send(cmd="set_quick_correct", enabled=True)
    for text in ("*\tone\ntwo\n\tsub\n", "BACK", "3.\tfirst\nsecond\n", "BACK", "a)\tfirst\nsecond\n", "BACK",
                 "i.\tfirst\n", "BACK", "----\n", "====\n", "\"The 3rd\" -- it's www.x.org, me@x.org end\n"):
        if text == "BACK":
            s.send(cmd="press_key", key="Backspace")
        else:
            s.send(cmd="type_text", text=text)
    s.send(cmd="set_quick_correct", enabled=False)




def shapes(s):
    """Every shape of Insert > Shape, with each kind of line, fill, end and shadow (docs/re/38)."""
    s.text("Shapes")
    s.enter()
    for command in (
          {"shape": "line", "points": [[1500, 2000], [3500, 2400]], "ends": ["arrow", "round"], "line_width_wpu": 48},
          {"shape": "polyline", "points": [[4000, 2000], [5000, 2800], [6000, 2100]], "dash": 8},
          {"shape": "polygon", "points": [[6500, 2000], [8500, 2200], [7000, 3200]], "pattern": 7},
          {"shape": "rectangle", "points": [[1500, 4000], [3500, 5000]], "shadow": "bottom_right"},
          {"shape": "rounded_rectangle", "points": [[4000, 4000], [6000, 5000]], "gradient": ["linear", 45, 50, 50]},
          {"shape": "circle", "points": [[6500, 4000], [7700, 4900]], "fill": False},
          {"shape": "ellipse", "points": [[1500, 6000], [3500, 7000]], "gradient": ["radial", 0, 25, 25]},
          {"shape": "arrow", "points": [[4000, 6000], [6000, 7000]], "line_rgb": [255, 0, 0]},
          {"shape": "arrow", "points": [[8500, 6000], [6500, 7000]], "line_width_wpu": 0}):
        s.send(cmd="insert_shape", **command)


def styled_boxes(s):
    """Boxes of WP's styles with their commands; lines of its list; a bar code."""
    s.text("Boxes")
    s.enter()
    for command in (
          {"style": "Text Box", "text": "turned", "text_turns": 1, "height_wpu": 900},
          {"style": "Sticky Note Text", "text": "a note", "x_wpu": 2000, "y_wpu": 4000},
          {"style": "Inline Text", "text": "in the line"}, {"style": "Draw Object Text", "text": "over it"},
          {"style": "User", "text": "user", "horizontal": "left", "wrap": "contour", "wrap_side": "both"},
          {"style": "Table", "text": "table", "anchor": "page", "horizontal": "center", "vertical": "center"},
          {"style": "Button", "text": "OK"}):
        s.send(cmd="insert_styled_box", **command)
    at = s.send(cmd="insert_image_box", synthetic="png_gradient", **{"def": IMAGE_BOX}, caption="Turned")
    at = cursor(s) - 1
    s.send(cmd="edit_box", token_index=at, image_degrees=30, mirror=[True, False], contrast_percent=40,
           image_shift_percent=[10, -10], caption_turns=1, caption_side="right",
           looks={"border": "Shadow", "fill": "10% Fill", "fill_colors": [[255, 0, 0, 30], [255, 255, 255, 100]]})
    s.send(cmd="insert_custom_line", style="Triple 1", space_wpu=[100, 200])
    s.send(cmd="insert_custom_line", style="Dashed", vertical=True, x_wpu=900, y_wpu=3000, length_wpu=4000, rgb=[0, 0, 255])
    s.text("ZIP ")
    s.send(cmd="insert_bar_code", digits="84057-1234")
    s.text(" end")


def drawing(s):
    """A drawing as Draw Picture makes it, a box in a line of text and turned captions."""
    s.text("Drawing")
    s.enter()
    look = {"fill_rgb": [255, 220, 120], "stroke_rgb": [0, 0, 0], "stroke_wpu": 34}
    at = s.send(cmd="insert_styled_box", style="Image")["token_index"]
    s.send(cmd="set_drawing", token_index=at, drawing={"width_wpu": 13200, "height_wpu": 10200, "bg_rgb": None, "shapes": [
        {"type": "rect", "x": 1500, "y": 1500, "w": 3000, "h": 2000, "radius_wpu": 0, **look},
        {"type": "ellipse", "cx": 7500, "cy": 2500, "rx": 1500, "ry": 1000, **look},
        {"type": "line", "x0": 4500, "y0": 2500, "x1": 6000, "y1": 2500, "stroke_rgb": [200, 0, 0], "stroke_wpu": 34,
         "arrow_end": True, "dash": 2},
        {"type": "text", "x": 6500, "y": 6000, "text": "Text", "size_50pt": 2400, "rgb": [0, 0, 0], "bold": False}]})
    for turns, width, offset in ((1, [2, 65535], 0), (2, [1, 32768], 50), (3, [0, 800], 25)):
        at = s.send(cmd="insert_styled_box", style="Figure", anchor="character", vertical="bottom", width_wpu=1200,
                    height_wpu=900, caption_turns=turns, caption_width=width, caption_offset_percent=offset)["token_index"]
        s.send(cmd="edit_box", token_index=at, caption="Turned")
    s.enter()


def drawing_curves(s):
    """Curves, an arc, freehand lines, patterns of lines and a group, as WP Draw keeps them."""
    s.text("Curves")
    s.enter()
    look = {"stroke_rgb": [0, 0, 0], "stroke_wpu": 34}
    at = s.send(cmd="insert_styled_box", style="Image")["token_index"]
    s.send(cmd="set_drawing", token_index=at, drawing={"width_wpu": 13200, "height_wpu": 10200, "bg_rgb": None, "shapes": [
        {"type": "curve", "start": [1000, 6000], "segments": [[1500, 5000, 2000, 4500, 2500, 5000], [3000, 5500, 3500, 6500, 4000, 6000]], **look},
        {"type": "curve", "start": [5000, 6000], "closed": True, "fill_rgb": [0, 200, 0],
         "segments": [[5500, 4500, 6500, 4500, 7000, 6000], [7500, 7000, 4500, 7000, 5000, 6000]], **look},
        {"type": "arc", "cx": 8000, "cy": 2000, "rx": 1500, "ry": 1000, "start_deg10": 2700, "end_deg10": 3600, **look},
        {"type": "polyline", "points": [[1000, 3000], [2500, 1200], [4000, 3600], [5500, 1600]], "dash": 2, **look},
        {"type": "group", "shapes": [
            {"type": "rect", "x": 8500, "y": 4500, "w": 1500, "h": 1000, "fill_rgb": [255, 200, 0], **look},
            {"type": "ellipse", "cx": 10500, "cy": 6500, "rx": 800, "ry": 500, "fill_rgb": [200, 0, 0], "dash": 3, **look},
            {"type": "text", "x": 8600, "y": 7600, "text": "Group", "size_50pt": 1500, "rgb": [0, 0, 200]}]}]})
    s.text("end")


def chart_looks(s):
    """The looks of WP's chart editor: with depth, lying, as parts of a hundred, flat with its own axis, a pie."""
    legend = {"show": True, "inside": False, "vertical": False, "place": [0, 1], "title": "Legend"}
    deep = {"three_d": True, "legend": legend}
    for kind, look in (("bar", {**deep, "places": "overlap"}), ("stacked_bar", {**deep, "places": "percent", "horizontal": True}),
                       ("line", {"data_labels": True, "x_grid": True, "subtitle": "Second line", "lowest_milli": -50000, "highest_milli": 200000,
                                 "legend": {**legend, "place": [1, 2]}}), ("pie", deep)):
        s.send(cmd="insert_chart_box", chart={**CHART, "chart_type": kind, "look": look}, **{"def": CHART_BOX})
        s.enter()
    s.text("end")


def table_looks(s):
    """Table > SpeedFormat and QuickSum."""
    for look in (3, 17):
        s.send(cmd="insert_table", cols=3, rows=4, cells=["Item", "One", "Two", "a", "1", "2", "b", "3", "4", "", "", ""])
        s.send(cmd="press_key", key="left")
        assert s.send(cmd="quick_sum")["formula"] == "SUM(C2:C3)"
        s.send(cmd="speed_format", look=look)
        s.send(cmd="press_key", key="ctrl+end")
        s.enter()
    s.text("end")


def bookmarks(s):
    """A bookmark at a place, one around text, and a QuickMark (docs/re/42)."""
    s.text("one two three four")
    s.send(cmd="insert_bookmark", name="place")
    s.enter()
    s.send(cmd="insert_selected_bookmark", name="around", start=4, end=8)
    s.send(cmd="set_quickmark")
    s.text("end")


def outline_families(s):
    """An outline with a hidden family and hidden body text."""
    G.outline(s)
    s.send(cmd="press_key", key="ctrl+home")
    for _ in range(3):
        s.send(cmd="press_key", key="down")
        if s.send(cmd="outline_family", action="hide")["ok"]:
            break


def graphics_styles(s):
    """Styles of boxes, lines, borders and fills: new ones and changed ones, all in use."""
    s.text("Styles")
    s.enter()
    for command in (
          {"sort": "line", "name": "My Line", "lines": [[40, 20, [255, 0, 0], 0], [16, 16, [0, 0, 0], 0]]},
          {"sort": "border", "name": "My Border", "edges": ["My Line", "Double", None, "Single"], "inside_wpu": [60, 60, 60, 60]},
          {"sort": "border", "name": "Round", "radius_wpu": 240, "border_shadow": [3, 100, [128, 0, 0]]},
          {"sort": "fill", "name": "My Fill", "colors": [[255, 0, 0, 100], [255, 255, 0, 100]], "gradient": ["radial", 30, 25, 75]},
          {"sort": "box", "name": "My Box", "width_wpu": 2400, "height_wpu": 900, "looks": {"border": "Round", "fill": "My Fill"}},
          {"sort": "box", "name": "User", "width_wpu": 3000, "horizontal": "left"}):
        s.send(cmd="save_graphics_style", **command)
    for style in ("My Box", "User"):
        s.send(cmd="insert_styled_box", style=style, text="text")
    s.send(cmd="edit_box", token_index=cursor(s) - 1, looks={"border": "My Border", "fill": "Waves"})
    s.send(cmd="insert_custom_line", style="Triple 1")
    s.text("end")


FAMILIES = {f.__name__: f for f in (
    G.outline, G.styles, G.table, hyperlink, toc_index_toa, crossref, subdoc, imagebox, textbox, vectorbox,
    graphline, equation, chart, tableformula, floatcell, mergeform, mergedata, date, labels, labels_insert,
    subdivide, envelope, comment, watermark, notes, highlight_colour, headers_pages, captions, delay, gaps,
    format_menu, note_options, shapes, styled_boxes, graphics_styles, drawing, drawing_curves, chart_looks, table_looks, bookmarks, outline_families, blocks, quick_typing, web_page, definitions, own_outlines, wp_outlines, note_styles, language, greek_map, cyrillic_map, macro_parts, style_settings, page_links, counters, associated_styles, style_values,
    sheetlink, sheetmerge, template_forms, template_invoice, template_report,
    template_resume, *map(imported, ("doc", "docx", "rtf", "html")))}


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
# After `BoxContentEdit ()` of an equation: type in front of its source, and save the document.
EQUATION_EDIT = '\nType ("+z")\nClose (Yes!)\nBoxEnd (Save!)'
# Marks the Delay code, which is opened with the mouse.
DELAY = "delay"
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
            # The text of a box and its caption are text packets, in that order; a picture is none.
            kinds = [w.packets.get(p, (0, b""))[0] for p in pids]
            texts = kinds.count(0x08)
            if 0x40 not in kinds and texts:
                texts -= 1
                name, close = ("Equation", EQUATION_EDIT) if 0x64 in kinds else ("Box", "")
                seen[name] += 1
                if seen[name] <= PER_KIND:
                    out.append((f"{name}{boxes}", f"BoxEdit ({boxes})\nBoxContentEdit (){close}"))
            if texts:
                seen["Caption"] += 1
                if seen["Caption"] <= PER_KIND:
                    out.append((f"Caption{boxes}", f"BoxEdit ({boxes})\nBoxCaptionEdit ()"))
        elif (b, sub) == (0xD1, 0x15):
            seen["Delay"] += 1
            if seen["Delay"] == 1:
                out.append(("Delay", DELAY))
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

    def press(self, *keys: str) -> None:
        # Without a window manager keys go to the window under the pointer.
        subprocess.run(["xdotool", "mousemove", "400", "300", "key", "--delay", "40", *keys],
                       env=self.env, capture_output=True)

    def frames(self) -> list[Image.Image]:
        return list(self.walk())

    def walk(self, limit: int = 60, keys: tuple[str, ...] = ("Down",) * 8):
        """The window while the cursor goes down through the document (or as `keys` move it), until
        nothing changes."""
        seen = set()
        for _ in range(limit):
            im = self.shot()
            digest = hashlib.sha256(im.tobytes()).hexdigest()
            if digest in seen:
                break
            seen.add(digest)
            yield im
            self.press(*keys)
            time.sleep(0.6)


def places(frame: Image.Image, template: Image.Image):
    """Where `template` occurs in `frame`, pixel for pixel: the left and top of each place."""
    fw, fh = frame.size
    tw, th = template.size
    data, small = frame.tobytes(), template.tobytes()
    trows = [small[y * tw:(y + 1) * tw] for y in range(th)]
    # Look for the row with the most changes first: an even one occurs in every background.
    key = max(range(th), key=lambda y: sum(a != b for a, b in zip(trows[y], trows[y][1:])))
    for y in range(key, fh - th + key + 1):
        row = data[y * fw:(y + 1) * fw]
        x = row.find(trows[key])
        while x >= 0:
            top = y - key
            if all(data[(top + k) * fw + x:(top + k) * fw + x + tw] == trows[k] for k in range(th)):
                yield x, top
            x = row.find(trows[key], x + 1)


def count_template(frame: Image.Image, template: Image.Image) -> int:
    return sum(1 for _ in places(frame, template))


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


def equations(data: bytes) -> list[bytes]:
    """The sources of the equations, in the order of their boxes."""
    w = C.Wpd(data)
    out = []
    undone = 0
    for b, _sub, _flags, pids, nd in w.main:
        if b == 0xF1 and nd[:1] in (b"\0", b"\1"):  # WP keeps the old box for its own undo
            undone += 1 if nd[0] == 0 else -1
        if undone > 0:
            continue
        kinds = [w.packets.get(p, (0, b"")) for p in pids]
        if b == 0xDF and any(kind == 0x64 for kind, _ in kinds):
            out.append(next((text[10:] for kind, text in kinds if kind == 0x08), b""))
    return out


def equation_edited(wp: C.Xwp, cli: Path, batch: Path, n: int, src: Path, stall: float, enter: str,
                    which: int) -> bool:
    """Whether WP's equation editor opens the equation box with number `which` among the equations
    of the document and saves its source with the two characters typed in front of it."""
    before = equations(src.read_bytes())
    shutil.copyfile(src, batch / "in" / f"{n}.wp")
    saved = batch / "out" / f"{n}.wpd"
    saved.unlink(missing_ok=True)
    source = MACRO.format(n=n)
    at = source.index("FileSave")
    status, _ = G.run_macro(wp, cli, batch, source[:at] + enter + "\n" + source[at:], saved, stall)
    wp.stop()
    if status != "ok":
        return False
    after = equations(saved.read_bytes())
    before[which] = b"+z" + before[which]
    return after == before


def chips_inside(wp: C.Xwp, cli: Path, batch: Path, n: int, src: Path, stall: float, screen: "Screen",
                 template: Image.Image, enter: str, shot: Path,
                 delay_chip: Image.Image | None = None) -> tuple[int | None, Image.Image | None]:
    """`[Unknown]` chips in the editing window that `enter` opens; None if WP did not get there.

    WP got there when its window differs from the one that shows the document itself."""
    status, _, _ = open_in_wp(wp, cli, batch, n, src, stall)
    if status != "ok":
        wp.stop()
        return None, None
    plain = screen.shot()
    if enter == DELAY:
        # The first page with the chip of a Delay code on it.
        # It can stand beyond the right side of the pane, which goes along with the cursor: then
        # the codes at the start of the document are passed one by one.
        place = None
        ways = (screen.walk(), screen.walk(30, ("Right",))) if delay_chip else ()
        for frames in ways:
            for frame in frames:
                place = next(places(frame, delay_chip), None)
                if place:
                    break
            if place:
                break
            screen.press("ctrl+Home", "ctrl+Home")
            time.sleep(0.6)
        if not place:
            plain.save(shot)
            wp.stop()
            return None, plain
        subprocess.run(["xdotool", "mousemove", str(place[0] + delay_chip.width // 2),
                        str(place[1] + delay_chip.height // 2), "click", "--repeat", "2", "--delay", "80", "1"],
                       env=screen.env, capture_output=True)
        time.sleep(3.0)
    else:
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


def chip_template(wp: C.Xwp, cli: Path, batch: Path, out: Path, stall: float) -> tuple[Image.Image, Image.Image] | None:
    """The pictures of WP's `[Unknown]` and `[Delay]` chips, taken from this run's own screen."""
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
    # The picture of the chip of a Delay code, in the same way.
    s = G.Session(cli)
    try:
        s.send(cmd="new_doc")
        s.text("One two three")
        s.send(cmd="insert_delay_codes", pages=1, margin_left_wpu=2400)
        s.send(cmd="save_wpd", path=str(out / "probe_delay_plain.wpd"))
    finally:
        s.close()
    status, _, _ = open_in_wp(wp, cli, batch, 9005, out / "probe_delay_plain.wpd", stall)
    box = ImageChops.difference(shots["probe_plain"], screen.shot()).getbbox() if status == "ok" else None
    if not box:
        print("gate: WP shows no chip for a Delay code", file=sys.stderr)
        wp.stop()
        return None
    delay_chip = screen.shot().crop(box)
    delay_chip.save(out / "delay_chip.png")
    wp.stop()
    # The same inside a footnote, a caption and a Delay code: one chip in its window, none in the text.
    s = G.Session(cli)
    try:
        s.send(cmd="new_doc")
        s.text("Note here")
        s.send(cmd="insert_footnote", text="Inside the note.")
        s.send(cmd="save_wpd", path=str(out / "probe_note_plain.wpd"))
        s.send(cmd="new_doc")
        s.send(cmd="insert_text_box", text="Text in a box.", **{"def": dict(TEXT_BOX, caption_pos="bottom_outside")},
               caption="Caption")
        s.send(cmd="save_wpd", path=str(out / "probe_caption_plain.wpd"))
    finally:
        s.close()
    for n, (name, code, which) in enumerate((("note", (0xD7, 0x00), 0), ("caption", (0xDF, 0x01), -1),
                                             ("delay", (0xD1, 0x15), 0)), 9006):
        plain = (out / f"probe_{name}_plain.wpd").read_bytes()
        w = C.Wpd(plain)
        pids = next(pids for b, sub, _f, pids, _nd in w.main if (b, sub) == code)
        text = [p for p in pids if w.packets.get(p, (0, b""))[0] == 0x08][which]
        probe = out / f"probe_{name}.wpd"
        probe.write_bytes(with_code_in_packet(plain, text))
        status, _, _ = open_in_wp(wp, cli, batch, n, probe, stall)
        in_text = count_template(screen.shot(), template) if status == "ok" else None
        wp.stop()
        enter = next(enter for label, enter in subdocuments(plain) if label.lower().startswith(name) or name == "note")
        inside, picture = chips_inside(wp, cli, batch, n, probe, stall, screen, template, enter,
                                       out / f"probe_{name}_not_opened.png", delay_chip)
        if picture is not None:
            picture.save(out / f"probe_{name}.png")
        if (in_text, inside) != (0, 1):
            print(f"gate: an undefined code in a {name} gave {in_text} chips in the text and {inside} in its "
                  "window, expected 0 and 1", file=sys.stderr)
            return None
    return template, delay_chip


def check(wp: C.Xwp, cli: Path, batch: Path, out: Path, n: int, name: str, path: Path, stall: float,
          screen: "Screen", template: Image.Image, delay_chip: Image.Image) -> dict:
    """What WP makes of one document, as an entry of the report."""
    status, secs, saved = open_in_wp(wp, cli, batch, n, path, stall)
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
    # Notes, headers, footers, watermarks, text boxes, captions, comments and the codes of a
    # Delay code, each in its own window.
    r["inside"] = {}
    if status == "ok":
        parts = subdocuments(path.read_bytes())
        edits = [label for label, _ in parts if label.startswith("Equation")]
        for label, enter in parts:
            if label in edits:
                ok = equation_edited(wp, cli, batch, n, path, stall, enter, edits.index(label))
                r["inside"][label] = 0 if ok else None
                continue
            chips, picture = chips_inside(wp, cli, batch, n, path, stall, screen, template, enter,
                                          out / f"{name}_{label}_not_opened.png", delay_chip)
            r["inside"][label] = chips
            if chips and picture is not None:
                picture.save(out / f"{name}_{label}_unknown.png")
    inside_ok = all(chips == 0 for chips in r["inside"].values())
    r["pass"] = (status == "ok" and not r["unknown_chips"] and not r["codes_lost"] and not r["packets_lost"]
                 and inside_ok)
    return r


def main() -> int:
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument("files", nargs="*", type=Path, help="check these .wpd files in place of the generated ones")
    ap.add_argument("--display", type=int, default=97, help="free X display number for Xvfb")
    ap.add_argument("--jobs", type=int, default=2, help="WP programs side by side, on displays from --display on")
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

    queue = collections.deque(enumerate(todo, 1))

    def work(wp: C.Xwp, batch: Path, template: Image.Image, delay_chip: Image.Image) -> None:
        screen = Screen(wp, batch)
        while queue:
            n, (name, path) = queue.popleft()
            r = check(wp, cli, batch, out, n, name, path, args.stall, screen, template, delay_chip)
            results.append(r)
            why = "" if r["pass"] else f" {json.dumps(r)}"
            opened = f", inside: {' '.join(r['inside'])}" if r["inside"] else ""
            print(f"{'PASS' if r['pass'] else 'FAIL'} {name} ({r['status']}, {r['secs']} s, {r.get('frames', 0)} "
                  f"frames{opened}){why}", flush=True)

    def extra(k: int, template: Image.Image, delay_chip: Image.Image) -> None:
        batch_k = out / f"batch{k}"
        shutil.rmtree(batch_k, ignore_errors=True)
        shutil.copytree(batch, batch_k)
        os.chmod(batch_k / "out", 0o777)
        with C.Xwp(args.display + k, batch_k) as wp:
            wp.name = f"{args.name}_{k}"
            work(wp, batch_k, template, delay_chip)

    with C.Xwp(args.display, batch) as wp:
        wp.name = args.name
        found = chip_template(wp, cli, batch, out, args.stall)
        if found is None:
            return 2
        with ThreadPoolExecutor(max(args.jobs, 1)) as pool:
            jobs = [pool.submit(extra, k, *found) for k in range(1, args.jobs)]
            jobs.append(pool.submit(work, wp, batch, *found))
            for job in jobs:
                job.result()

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
