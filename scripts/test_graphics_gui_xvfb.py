#!/usr/bin/env python3
"""Drive the real wp-gui in Xvfb through the graphics commands (docs/re/38-graphics.md).

Checks: every shape of Insert > Shape is drawn with the mouse and saved as WP's draw object; the
commands of the QuickMenu of a box; Custom Box with each of WP's styles; Custom Line and Edit
Graphic Line; Bar Code; Graphics Styles. What was done is read back from the saved file.

  python3 scripts/test_graphics_gui_xvfb.py [--display 97] [--only NAME] [--list]
"""

from __future__ import annotations

import sys
from pathlib import Path
import json
import shutil
import subprocess
import time

sys.path.insert(0, str(Path(__file__).resolve().parent))
import test_phase14_gui_xvfb as P  # noqa: E402

SHAPES = ("Draw Line", "Polyline", "Polygon", "Rectangle", "Rounded Rectangle", "Circle", "Ellipse", "Arrow")


class Graphics(P.Phase14):
    def graphics(self, path: Path) -> list[dict]:
        """Boxes and lines of a file as `list_graphics` of wp-cli tells them."""
        script = self.tmp / "list.jsonl"
        script.write_text(json.dumps({"cmd": "open_wpd", "path": str(path)}) + "\n" + '{"cmd": "list_graphics"}\n')
        out = subprocess.check_output([str(self.cli), "json", "--script", str(script)], text=True, env=self.env)
        last = json.loads(out.strip().splitlines()[-1])
        return last.get("graphics", last.get("result", {}).get("graphics"))

    def saved_graphics(self, g: P.Gui, doc: Path) -> list[dict]:
        g.key("ctrl+s")
        time.sleep(0.5)
        return self.graphics(doc)

    def part_text(self, path: Path, at: int) -> str:
        """Text of the box at a token of a file."""
        script = self.tmp / "part.jsonl"
        commands = [{"cmd": "open_wpd", "path": str(path)}, {"cmd": "get_part_text", "token_index": at}]
        script.write_text("\n".join(map(json.dumps, commands)))
        out = subprocess.run([self.cli, "json", "--script", script], capture_output=True, text=True, check=True).stdout
        return json.loads(out.splitlines()[-1])["text"]

    def drag(self, g: P.Gui, *places: tuple[int, int]) -> None:
        """Press at the first place, let go at the last."""
        g.run("mousemove", *places[0])
        g.run("mousedown", 1)
        for x, y in places[1:]:
            g.run("mousemove", x, y)
            time.sleep(0.1)
        g.run("mouseup", 1)
        time.sleep(0.4)

    def click(self, g: P.Gui, x: int, y: int, button: int = 1, times: int = 1) -> None:
        g.run("mousemove", x, y)
        g.run("click", "--repeat", times, "--delay", 60, button)
        time.sleep(0.4)

    def shape(self, g: P.Gui, name: str) -> None:
        g.choose(f"Insert/Shape/{name}")
        # A menu that opens under the mouse chooses what is there; keys go to the window under it.
        g.run("mousemove", 800, 640)
        time.sleep(0.3)

    def box_menu(self, g: P.Gui, x: int, y: int, *keys: str) -> None:
        """Open the QuickMenu of the box at a place and choose with the keyboard."""
        self.click(g, x, y, button=3)
        g.shot("quickmenu")
        g.key(*keys, "Return")
        time.sleep(0.4)

    def shapes(self) -> str:
        doc = self.make("shapes.wpd", {"cmd": "insert_text", "text": "Shapes\n"})
        g = self.start("--no-reveal-codes", "--hide-cursor", doc)
        x, y = 200, 300
        for name in SHAPES:
            self.shape(g, name)
            if name in ("Polyline", "Polygon"):
                self.click(g, x, y)
                time.sleep(0.4)
                self.click(g, x + 60, y + 40)
                time.sleep(0.4)
                self.click(g, x + 90, y + 10)
                time.sleep(0.4)
                self.click(g, x + 90, y + 10, times=2)
            else:
                self.drag(g, (x, y), (x + 50, y + 20), (x + 100, y + 60))
            g.key("Escape")
            x += 150
            if x > 700:
                x, y = 200, y + 120
        g.shot("shapes")
        found = self.saved_graphics(g, doc)
        names = [b["shape"] for b in found]
        assert sorted(names) == sorted(SHAPES), names
        assert [b["layer"][1] for b in found] == list(range(1, 9)), found
        by = {b["shape"]: b for b in found}
        # 100 by 60 pixels are 1200 by 720 WPU; an area is one thin line larger.
        assert by["Rectangle"]["shape_size"] == [1212, 732], by["Rectangle"]
        assert by["Draw Line"]["shape_size"] == [1201, 721], by["Draw Line"]
        assert by["Circle"]["shape_size"] == [1212, 1212], by["Circle"]
        assert all(b["style"] == "Draw Object" for b in found)
        # Undo takes the last one away.
        g.key("ctrl+z")
        time.sleep(0.5)
        found = self.saved_graphics(g, doc)
        assert len(found) == 7, [b["shape"] for b in found]
        # Escape ends drawing: the mouse selects text again and no shape comes.
        self.shape(g, "Rectangle")
        time.sleep(0.5)
        g.key("Escape")
        self.drag(g, (300, 600), (400, 660))
        found = self.saved_graphics(g, doc)
        assert len(found) == 7, [b["shape"] for b in found]
        return "OK (8 shapes, Undo, Escape)"

    def boxes(self) -> str:
        """The commands of a selected box."""
        doc = self.make("boxes.wpd", {"cmd": "insert_text", "text": "Boxes\n"},
                        {"cmd": "insert_shape", "shape": "rectangle", "points": [[2400, 2400], [4800, 3600]]})
        g = self.start("--no-reveal-codes", "--hide-cursor", doc)
        ox, oy = self.page_origin(g)
        at = (ox + 300, oy + 250)
        one = lambda: self.saved_graphics(g, doc)[0]
        before = one()
        labels = {n: i for i, n in enumerate(self.labels(before))}

        def choose(label: str, *more: str) -> None:
            self.box_menu(g, *at, *["Down"] * (labels[label] + 1), *more)

        choose("Size...")
        self.answer(g, "Box Size", (150, 35, "3"))
        assert one()["width"] == [0, 3600], one()
        choose("Position...")
        self.answer(g, "Box Position", (100, 143, "1.5"))
        assert one()["x_wpu"] == 1800, one()
        choose("Wrap...")
        self.answer(g, "Wrap Text", clicks=((16, 87),))
        assert one()["wrap"] == 3, one()
        choose("Border/Fill...")
        wid = g.dialog("Box Border/Fill")
        self.click_in(g, wid, 170, 45)
        # The list stands at the look a shape has of its own, its last entry.
        g.key("Up", "Up", "Up", "Return")
        g.shot("box_border")
        g.key("Return")
        g.no_dialog()
        assert one()["border"] not in (None, "Spacing Only", "Column Between"), one()
        choose("Caption...")
        self.answer(g, "Box Caption", (200, 251, "A caption"))
        assert one()["caption"] == "A caption", one()
        choose("Flip Left/Right")
        assert one()["image_flags"] & 0x80, one()
        choose("Shape Look...")
        wid = g.dialog("Shape")
        self.click_in(g, wid, 130, 61)
        g.key("Down", "Down", "Return")
        g.shot("shape_look")
        g.key("Return")
        g.no_dialog()
        assert one()["line_width_wpu"] == 48, one()
        choose("Style...")
        wid = g.dialog("Box Styles")
        g.shot("box_styles")
        g.key("Escape")
        g.no_dialog()
        choose("Content...")
        g.dialog("Box Content")
        g.shot("box_content")
        g.key("Escape")
        g.no_dialog()
        choose("Image Settings...")
        self.answer(g, "Image Settings", (160, 115, "30"))
        assert one()["turn"] == 30 << 16, one()
        choose("Delete Box")
        assert self.saved_graphics(g, doc) == []
        g.shot("boxes")
        return "OK (size, position, wrap, border, caption, mirror, line, turn, delete)"

    def labels(self, _box: dict) -> list[str]:
        """The top level of the QuickMenu of a shape."""
        return ["Edit...", "Order", "Flip Left/Right", "Flip Top/Bottom", "Size...", "Position...", "Caption...",
                "Content...", "Border/Fill...", "Style...", "Wrap...", "Image Settings...", "Shape Look...", "Next Box",
                "Previous Box", "Unselect Box", "Delete Box"]

    def page_origin(self, g: P.Gui) -> tuple[int, int]:
        """Upper left corner of the first page on the screen: that of the large white area."""
        shot = self.shots / "origin.png"
        subprocess.run(["import", "-window", "root", str(shot)], env=self.env, check=True)
        from PIL import Image
        im = Image.open(shot).convert("RGB")
        x = 400
        y = next(y for y in range(60, 700) if all(im.getpixel((x, y + k)) == (255, 255, 255) for k in range(8)))
        x = next(x for x in range(400, 0, -1) if im.getpixel((x, y + 4)) != (255, 255, 255) and im.getpixel((x, y + 5)) != (255, 255, 255)
                 and sum(im.getpixel((x - 1, y + 4))) != 765)
        return x + 1, y

    def order(self) -> str:
        """Order of two shapes that overlap."""
        doc = self.make("order.wpd", {"cmd": "insert_text", "text": "Order\n"},
                        {"cmd": "insert_shape", "shape": "rectangle", "points": [[2400, 2400], [4800, 3600]]},
                        {"cmd": "insert_shape", "shape": "ellipse", "points": [[3600, 3000], [6000, 4800]]})
        g = self.start("--no-reveal-codes", "--hide-cursor", doc)
        ox, oy = self.page_origin(g)
        self.box_menu(g, ox + 230, oy + 220, "Down", "Down", "Right")
        front = self.saved_graphics(g, doc)
        assert front[0]["layer"][1] > front[1]["layer"][1], front
        g.shot("order")
        return "OK"

    def lines(self) -> str:
        own = {"cmd": "save_graphics_style", "sort": "line", "name": "Mine", "lines": [[30, 20, [0, 0, 0], 0], [10, 0, [0, 0, 0], 2]]}
        doc = self.make("lines.wpd", {"cmd": "insert_text", "text": "Lines\n"}, own)
        g = self.start("--no-reveal-codes", "--hide-cursor", doc)
        g.key("ctrl+End")
        g.choose("Insert/Shape/Custom Line...")
        wid = g.dialog("Create Graphics Line")
        g.pick("Line Style:", "Extra Thick Single")
        g.shot("custom_line")
        g.key("Return")
        g.no_dialog()
        line = self.saved_graphics(g, doc)[0]
        assert (line["style"], line["thickness_wpu"]) == ("Extra Thick Single", 80), line
        g.choose("Edit/Edit Graphic Line...")
        self.answer(g, "Edit Graphics Line", ("Thickness:", "0.1"))
        line = self.saved_graphics(g, doc)[0]
        assert line["thickness_wpu"] == 120, line
        # A style of the document stands at the end of the list.
        g.choose("Edit/Edit Graphic Line...")
        wid = g.dialog("Edit Graphics Line")
        g.pick("Line Style:", "Mine")
        g.key("Return")
        g.no_dialog()
        line = self.saved_graphics(g, doc)[0]
        assert line["thickness_wpu"] in (60, 120) and line["style"] is None, line
        return "OK (Create and Edit Graphics Line, WP's styles and one of the document)"

    def row(self, g: P.Gui, wid: str, x: int, y: int, index: int) -> None:
        """Choose a line of the list at a place by its number: the height of the lines depends on the font."""
        self.click_in(g, wid, x, y)
        g.key(*["Up"] * 6, *["Down"] * index)

    def custombox(self) -> str:
        doc = self.make("custombox.wpd", {"cmd": "insert_text", "text": "Custom\n"})
        g = self.start("--no-reveal-codes", "--hide-cursor", doc)
        g.key("ctrl+End")
        self.submenu(g, "i", "g", at=[3])
        wid = g.dialog("Custom Box")
        self.row(g, wid, 50, 60, 4)  # Table
        g.shot("custom_box")
        g.key("Return")
        g.no_dialog()
        found = self.saved_graphics(g, doc)
        assert len(found) == 1 and found[0]["style"] == "Table", found
        return "OK"

    def barcode(self) -> str:
        doc = self.make("barcode.wpd", {"cmd": "insert_text", "text": "ZIP "})
        g = self.start("--no-reveal-codes", "--hide-cursor", doc)
        g.key("ctrl+End")
        self.submenu(g, "i", "o", at=[3])
        self.answer(g, "Bar Code", (60, 91, "12345-6789"))
        codes, data = self.saved(g, doc)
        g.shot("barcode")
        assert "[Bar Code]" in codes, codes
        assert bytes.fromhex("d4301d000011000 00e003c0b9800".replace(" ", "")) in data
        return "OK (WP's own bytes)"


    def styles(self) -> str:
        """Format > Graphics Styles: a new border with round corners, a changed box style and a box of it."""
        doc = self.make("styles.wpd", {"cmd": "insert_text", "text": "Styles\n"})
        g = self.start("--no-reveal-codes", "--hide-cursor", doc)
        g.key("ctrl+End")
        g.choose("Format/Graphics Styles...")
        wid = g.dialog("Graphics Styles")
        g.shot("graphics_styles")
        g.press("Border")
        g.press("Create...")
        wid = g.dialog("Create Graphics Style")
        g.put("Style Name:", "My Round")
        g.key("Return")
        wid = g.dialog("Edit Border Style")
        self.fill(g, wid, 150, 207, "0.2")
        g.shot("edit_border_style")
        g.key("Return")
        wid = g.dialog("Graphics Styles")
        g.press("Box")
        self.row(g, wid, 60, 125, 3)  # Figure
        g.press("Edit...")
        wid = g.dialog("Edit Box Style")
        g.shot("edit_box_style")
        g.press("Size...")
        wid = g.dialog("Box Size")
        self.fill(g, wid, 150, 35, "2")
        g.key("Return")
        g.dialog("Edit Box Style")
        g.key("Return")
        g.dialog("Graphics Styles")
        g.key("Return")
        g.no_dialog()
        g.choose("Insert/Graphics/Custom Box...")
        wid = g.dialog("Custom Box")
        self.row(g, wid, 50, 60, 3)  # Figure
        g.key("Return")
        g.no_dialog()
        box = self.saved_graphics(g, doc)[0]
        assert (box["style"], box["width"]) == ("Figure", [0, 2400]), box
        assert "My Round".encode("utf-16le") in doc.read_bytes()
        return "OK (new border style, changed Figure style)"


    def equation(self) -> str:
        """Insert > Equation: words from the palettes and typed ones, its font, and changing it later."""
        doc = self.make("equation.wpd", {"cmd": "insert_text", "text": "Equation "})
        g = self.start("--no-reveal-codes", "--hide-cursor", doc)
        g.key("ctrl+End")
        g.choose("Insert/Equation...")
        wid = g.dialog("Equation Editor")
        g.type("x^2 ")
        g.press("Keyword")  # OVER
        g.type("2 + ")
        self.click_in(g, wid, 80, 46)  # Commands
        g.key("Down")
        g.key("Down")
        g.key("Down")
        g.key("Return")
        time.sleep(0.5)
        g.shot("equation_greek")
        self.click_in(g, wid, 17, 76)  # alpha
        g.press("Keyword")
        self.menu(g, "o", "e")
        wid = g.dialog("Equation Font")
        self.fill(g, wid, 130, 53, "18")
        g.key("Return")
        g.dialog("Equation Editor")
        g.shot("equation_editor")
        g.press("OK")
        g.no_dialog()
        g.shot("equation_page")
        box = self.saved_graphics(g, doc)[0]
        assert box["style"] == "Inline Equation", box
        text = self.part_text(doc, box["token_index"])
        assert text.strip() == "x^2 OVER 2 + alpha", text
        g.key("shift+F11")
        wid = g.dialog("Equation Editor")
        g.key("ctrl+End")
        g.type("+ 1")
        g.press("OK")
        g.no_dialog()
        self.saved_graphics(g, doc)
        text = self.part_text(doc, box["token_index"])
        assert text.strip() == "x^2 OVER 2 + alpha + 1", text
        return "OK (palettes, typing, font, changed afterwards)"


    def draw(self) -> str:
        """Insert > Graphics > Draw Picture: a rectangle, an ellipse and a text; then one is moved and one deleted."""
        doc = self.make("draw.wpd", {"cmd": "insert_text", "text": "Drawing "})
        g = self.start("--no-reveal-codes", "--hide-cursor", doc)
        g.key("ctrl+End")
        g.choose("Insert/Graphics/Draw Picture")
        wid = g.dialog("WP Draw")
        x0, y0 = self.corner(g, wid)
        canvas = (x0 + 130, y0 + 36)
        place = lambda x, y: (canvas[0] + x, canvas[1] + y)
        g.press("Rectangle")
        self.drag(g, place(50, 50), place(100, 80), place(200, 150))
        g.press("Ellipse")
        self.drag(g, place(250, 50), place(300, 80), place(400, 150))
        g.press("Text")
        self.click(g, *place(100, 250))
        g.dialog("Text")
        g.type("Label")
        g.key("Return")
        g.dialog("WP Draw")
        g.press("Select")
        self.drag(g, place(100, 100), place(120, 120), place(150, 200))
        g.shot("draw")
        g.press("OK")
        g.no_dialog()
        g.shot("draw_page")
        shapes = self.drawing(g, doc)
        assert [s["type"] for s in shapes] == ["rect", "ellipse", "text"], shapes
        assert abs(shapes[0]["x"] - 2222) < 60 and abs(shapes[0]["y"] - 3333) < 60, shapes[0]
        assert shapes[2]["text"] == "Label", shapes[2]
        # Once more: take the ellipse away.
        g.key("shift+F11")
        wid = g.dialog("WP Draw")
        self.click(g, *place(325, 100))
        g.key("Delete")
        time.sleep(0.3)
        g.press("OK")
        g.no_dialog()
        shapes = self.drawing(g, doc)
        assert [s["type"] for s in shapes] == ["rect", "text"], shapes
        return "OK (rectangle, ellipse, text, moved, deleted)"

    def curves(self) -> str:
        """WP Draw: curve, arc, freehand, a dashed line; all in a group, which is turned."""
        doc = self.make("curves.wpd", {"cmd": "insert_text", "text": "Curves "})
        g = self.start("--no-reveal-codes", "--hide-cursor", doc)
        g.key("ctrl+End")
        g.choose("Insert/Graphics/Draw Picture")
        wid = g.dialog("WP Draw")
        x0, y0 = self.corner(g, wid)
        place = lambda x, y: (x0 + 130 + x, y0 + 36 + y)
        for tool, points in (("Curve", ((60, 100), (110, 60), (160, 120), (210, 70))), ("Closed Curve", ((300, 60), (360, 90), (320, 140)))):
            g.press(tool)
            for p in points:
                self.click(g, *place(*p))
                time.sleep(0.6)
            self.click(g, *place(*points[-1]))
            time.sleep(0.3)
        g.press("Elliptical Arc")
        self.drag(g, place(60, 250), place(90, 230), place(140, 200))
        g.press("Freehand")
        self.drag(g, place(200, 250), place(230, 210), place(260, 250))
        g.press("Line")
        g.pick("Style:", "Dash 2")
        self.drag(g, place(300, 200), place(340, 220), place(400, 260))
        g.shot("curves")
        g.press("Select")
        # An area around the arc and the freehand line, then both are one.
        self.drag(g, place(40, 180), place(100, 200), place(280, 270))
        g.key("alt+a")
        g.run("key", "g")
        time.sleep(0.3)
        g.key("alt+e")
        g.run("key", "o")
        time.sleep(0.3)
        self.drag(g, place(260, 250), place(262, 200), place(180, 130))
        g.shot("curves_turned")
        g.press("OK")
        g.no_dialog()
        g.shot("curves_page")
        shapes = self.drawing(g, doc)
        assert [s["type"] for s in shapes] == ["curve", "curve", "group", "line"], shapes
        assert (shapes[0]["closed"], shapes[1]["closed"], len(shapes[0]["segments"])) == (False, True, 3), shapes
        assert shapes[3]["dash"] == 2 and shapes[1]["fill_rgb"] == [0, 0, 255], shapes
        inside = shapes[2]["shapes"]
        assert [s["type"] for s in inside] == ["polyline", "polyline"], inside
        ends = inside[0]["points"]
        assert abs(ends[0][0] - ends[-1][0]) != 80, ends
        shutil.copy(doc, self.shots / "curves.wpd")
        return "OK (curves, arc, freehand, dashes, group, turned)"

    def corner(self, g: P.Gui, wid: str) -> tuple[int, int]:
        """Upper left corner of a window on the screen."""
        out = subprocess.check_output(["xdotool", "getwindowgeometry", "--shell", str(wid)], text=True, env=self.env)
        values = dict(line.split("=") for line in out.split())
        return int(values["X"]), int(values["Y"])

    def drawing(self, g: P.Gui, doc: Path) -> list[dict]:
        box = self.saved_graphics(g, doc)[0]
        out = self.json(doc, {"cmd": "get_drawing", "token_index": box["token_index"]})
        return out["drawing"]["shapes"]

    def json(self, doc: Path, command: dict) -> dict:
        script = self.tmp / "one.jsonl"
        script.write_text("\n".join(map(json.dumps, [{"cmd": "open_wpd", "path": str(doc)}, command])))
        out = subprocess.run([self.cli, "json", "--script", script], capture_output=True, text=True).stdout
        return json.loads(out.splitlines()[-1])

    def chart(self) -> str:
        """Insert > Graphics > Chart: another kind, title and value, and the chart changed later."""
        doc = self.make("chart.wpd", {"cmd": "insert_text", "text": "Chart\n"})
        g = self.start("--no-reveal-codes", "--hide-cursor", doc)
        g.key("ctrl+End")
        g.choose("Insert/Graphics/Chart...")
        wid = g.dialog("Chart Editor")
        g.put("Title:", "Rain")
        self.fill(g, wid, 110, 75, "12.5")  # first value of North
        g.pick("Chart:", "Line")
        time.sleep(0.5)
        g.shot("chart")
        # WP's looks: a chart without depth, its legend under it, values at the lines, the axis up to 200.
        g.press("Options...")
        g.dialog("Chart Options")
        g.press("3-D")
        g.pick("Position:", "Bottom Center")
        g.press("Data Labels")
        g.put("Maximum Value:", "200")
        g.shot("chart_options")
        g.press("OK")
        g.dialog("Chart Editor")
        g.press("OK")
        g.no_dialog()
        g.shot("chart_page")
        box = self.saved_graphics(g, doc)[0]
        chart = self.json(doc, {"cmd": "get_chart", "token_index": box["token_index"]})["chart"]
        assert (chart["chart_type"], chart["title"]) == ("line", "Rain"), chart
        assert chart["series"][0]["values_milli"] == [12500, 50000, 65000, 85000], chart
        look = chart["look"]
        assert not look["three_d"] and look["data_labels"] and look["highest_milli"] == 200000, look
        assert look["legend"]["place"] == [1, 2] and look["legend"]["show"], look
        g.key("shift+F11")
        wid = g.dialog("Chart Editor")
        g.put("Title:", "Snow")
        g.press("OK")
        g.no_dialog()
        box = self.saved_graphics(g, doc)[0]
        chart = self.json(doc, {"cmd": "get_chart", "token_index": box["token_index"]})["chart"]
        assert chart["title"] == "Snow" and len(chart["series"]) == 4 and chart["look"] == look, chart
        return "OK (values, kind, title, looks, changed afterwards)"


CHECKS = ("draw", "curves", "chart", "equation", "styles", "shapes", "boxes", "order", "lines", "custombox", "barcode")

if __name__ == "__main__":
    sys.exit(P.main(Graphics, CHECKS, __doc__, "graphics_gui"))
