#!/usr/bin/env python3
"""Drive the real wp-gui in Xvfb through the commands of the Tools menu (docs/re/40-tools-menu.md).

Each check works as a person does, with the menus, bars and dialogs, and reads the result from the
saved file. Pictures of the dialogs go to --shots.
"""

from __future__ import annotations

import json
import shutil
import subprocess
import sys
import time
from pathlib import Path

import test_phase14_gui_xvfb as P


class Tools(P.Phase14):
    BAR_Y = 102  # the middle of a tool's bar below the top of the window

    def state(self, path: Path, *cmds: dict) -> list[dict]:
        """Answers of `wp-cli json` for a saved document."""
        script = self.tmp / "ask.jsonl"
        script.write_text("".join(json.dumps(c) + "\n" for c in ({"cmd": "open_wpd", "path": str(path)}, *cmds)))
        out = subprocess.check_output([str(self.cli), "json", "--script", str(script)], env=self.env, text=True)
        return [json.loads(line) for line in out.splitlines()][1:]

    def bar(self, g: P.Gui, x: int) -> None:
        """Click on the bar."""
        gx, gy, _, _ = self.geometry(g)
        g.run("mousemove", gx + x, gy + self.BAR_Y)
        g.run("click", 1)
        g.run("mousemove", gx + x, gy + 300)  # a QuickTip would count as a window
        time.sleep(0.4)

    def give(self, g: P.Gui, title: str, *fills: tuple, shot: str = "") -> None:
        """Like `answer`, where another dialog comes back."""
        wid = g.dialog(title, 5.0)
        for x, y, text in fills:
            self.fill(g, wid, x, y, text)
        if shot:
            g.shot(shot)
        g.key("Return")

    def reference(self, g: P.Gui, index: int) -> None:
        self.menu(g, "t", "f", sub=index)
        time.sleep(0.4)

    def lists(self) -> str:
        """The bar and the dialogs of a list: create, mark, insert, generate."""
        doc = self.make("lists.wpd", {"cmd": "insert_text", "text": "First words\nSecond words\n"})
        g = self.start("--no-reveal-codes", "--hide-cursor", doc)
        self.reference(g, 0)
        g.shot("bar_list")
        self.bar(g, 281)  # Define...
        wid = g.dialog("Define List")
        g.shot("define_list_empty")
        self.click_in(g, wid, 450, 37)  # Create...
        self.give(g, "Create List", (200, 18, "Figures"), shot="create_list")
        wid = g.dialog("Define List")
        g.shot("define_list")
        self.click_in(g, wid, 450, 73)  # Edit...
        wid = g.dialog("Edit List")
        self.click_in(g, wid, 220, 119)  # Page Numbering...
        sub = g.dialog("Page Number Format")
        self.click_in(g, sub, 20, 43)
        self.fill(g, sub, 80, 70, "p. [Pg #]")
        g.shot("page_number_format")
        g.key("Return")
        g.dialog("Edit List")
        g.key("Return")
        wid = g.dialog("Define List")
        g.key("Escape")
        g.no_dialog()
        g.key("ctrl+Home", "shift+End")
        self.bar(g, 130)
        g.key("ctrl+a")
        g.run("type", "Figures")
        self.bar(g, 228)  # Mark
        g.key("ctrl+End")
        self.bar(g, 281)
        wid = g.dialog("Define List")
        g.key("Return")  # Insert
        g.no_dialog()
        g.key("ctrl+F9")
        wid = g.dialog("Generate")
        g.shot("generate")
        self.click_in(g, wid, 170, 60)  # Options...
        sub = g.dialog("Generate Options")
        self.click_in(g, sub, 20, 47)  # Build Hypertext Links
        g.shot("generate_options")
        self.click_in(g, sub, 40, 87)  # OK
        self.answer(g, "Generate")
        time.sleep(0.5)
        codes, _ = self.saved(g, doc)
        assert codes.count("[Hypertext") == 2 and codes.count("[Bookmark") == 1, codes
        g.key("ctrl+F9")
        self.answer(g, "Generate")
        time.sleep(0.5)
        codes, _ = self.saved(g, doc)
        assert "[Hypertext" not in codes and "[Bookmark" not in codes, codes
        assert "First words[" in codes and "First words" in codes.split("[Def Mark", 1)[1], codes
        text = self.state(doc, {"cmd": "list_references"})[0]
        assert text["lists"] == ["Figures"] and text["definitions"][0]["page_format"] == "p. [Pg #]", text
        out = subprocess.check_output([str(self.cli), "inspect", "--wpd", str(doc)], env=self.env)
        plain = json.loads(out)["plain_text"]
        assert "First wordsp. 1" in plain.replace("\t", ""), plain
        shutil.copy(doc, self.shots / "lists.wpd")
        return "OK (Create, Edit with page format, Mark, Insert, Generate)"

    def index(self) -> str:
        """Index marks from the bar, and a concordance."""
        words = self.make("words.wpd", {"cmd": "insert_text", "text": "pears\napples\n"})
        doc = self.make("index.wpd", {"cmd": "insert_text", "text": "Some apples and pears.\n"})
        g = self.start("--no-reveal-codes", "--hide-cursor", doc)
        g.key("ctrl+Home", "ctrl+shift+Right")
        self.reference(g, 1)
        g.shot("bar_index")
        self.bar(g, 471)  # Mark: the selected word is the heading
        g.key("ctrl+End")
        self.bar(g, 524)  # Define...
        self.answer(g, "Define Index", (120, 277, words.name), shot="define_index")
        g.key("ctrl+F9")
        self.answer(g, "Generate")
        time.sleep(0.5)
        codes, data = self.saved(g, doc)
        plain = self.plain(doc)
        rows = [line for line in plain.splitlines() if line]
        assert rows[1:] == ["apples1", "pears1", "Some1"], rows
        assert data.count(bytes([0xD4, 0x14])) == 2, "WP's mark for each word of the concordance"
        return f"OK ({rows[1:]})"

    def plain(self, doc: Path) -> str:
        out = subprocess.check_output([str(self.cli), "inspect", "--wpd", str(doc)], env=self.env)
        return json.loads(out)["plain_text"]

    def crossref(self) -> str:
        """Mark Target and Mark Reference, with another kind of reference."""
        doc = self.make("xref.wpd", {"cmd": "insert_text", "text": "See \nmore"}, {"cmd": "press_key", "key": "ctrl+enter"},
                        {"cmd": "insert_text", "text": "Target"})
        g = self.start("--no-reveal-codes", "--hide-cursor", doc)
        g.key("ctrl+End")
        self.reference(g, 2)
        self.bar(g, 360)
        g.run("type", "place")
        g.shot("bar_crossref")
        self.bar(g, 600)  # Mark Target
        g.key("ctrl+Home", "End")
        self.bar(g, 505)  # Mark Reference
        g.key("ctrl+F9")
        self.answer(g, "Generate")
        time.sleep(0.5)
        codes, _ = self.saved(g, doc)
        assert self.plain(doc).startswith("See 2"), self.plain(doc)
        assert "[Target" in codes and "[Ref Pg" in codes, codes
        return "OK (page 2)"

    def contents(self) -> str:
        """Mark 1 and Mark 2, and a table of contents with two levels."""
        doc = self.make("toc.wpd", {"cmd": "insert_text", "text": "One\nTwo\n"})
        g = self.start("--no-reveal-codes", "--hide-cursor", doc)
        self.reference(g, 3)
        g.shot("bar_contents")
        g.key("ctrl+Home", "shift+End")
        self.bar(g, 210)
        g.key("Down", "Home", "shift+End")
        self.bar(g, 263)
        g.key("ctrl+End")
        self.bar(g, 483)
        wid = g.dialog("Define Table of Contents")
        self.click_in(g, wid, 169, 13)  # one level more
        g.shot("define_contents")
        g.key("Return")
        g.no_dialog()
        g.key("ctrl+F9")
        self.answer(g, "Generate")
        time.sleep(0.5)
        self.saved(g, doc)
        rows = [line for line in self.plain(doc).splitlines() if line]
        assert rows == ["One", "Two", "One1", "Two1"], rows
        return "OK (two levels)"

    def authorities(self) -> str:
        """A full form in its own window, a short form, and the table."""
        doc = self.make("toa.wpd", {"cmd": "insert_text", "text": "Ames v. Bell rules.\nAmes again\n"})
        g = self.start("--no-reveal-codes", "--hide-cursor", doc)
        self.reference(g, 4)
        g.shot("bar_authorities")
        g.key("ctrl+Home", "shift+ctrl+Right", "shift+ctrl+Right", "shift+ctrl+Right")
        self.bar(g, 353)  # Create Full Form...
        self.answer(g, "Create Full Form", (190, 18, "Cases"), (190, 48, "Ames"), shot="create_full_form")
        time.sleep(0.6)
        g.key("ctrl+End")
        g.type(" (1999)")
        g.shot("full_form_window")
        self.bar(g, 540)  # Close
        time.sleep(0.5)
        g.key("ctrl+End")
        self.bar(g, 541)  # Define...
        wid = g.dialog("Define Table of Authorities")
        g.shot("define_authorities")
        self.click_in(g, wid, 450, 37)
        self.give(g, "Create Table of Authorities", (200, 18, "Cases"), shot="create_authorities")
        g.dialog("Define Table of Authorities")
        g.key("Return")
        g.no_dialog()
        g.key("ctrl+F9")
        self.answer(g, "Generate")
        time.sleep(0.5)
        self.saved(g, doc)
        # The space behind "Bell" is there already; QuickCorrect drops the second one, as WP does.
        assert "Ames v. Bell (1999)1" in self.plain(doc), self.plain(doc)
        refs = self.state(doc, {"cmd": "list_references"})[0]
        assert refs["full_forms"][0]["short_form"] == "Ames" and refs["sections"] == ["Cases"], refs
        return "OK (full form edited in its window)"

    def outlines(self) -> str:
        """Define Outline: a definition of one's own; Enter and Tab in its items."""
        doc = self.make("outl.wpd", {"cmd": "insert_text", "text": "Text\n"})
        g = self.start("--no-reveal-codes", "--hide-cursor", doc)
        g.key("ctrl+End")
        self.menu(g, "t", "o")
        wid = g.dialog("Outline Define")
        g.shot("outline_define")
        self.click_in(g, wid, 250, 35)  # Create...
        wid = g.dialog("Edit Outline Definition")
        self.fill(g, wid, 200, 18, "Mine")
        self.fill(g, wid, 215, 116, "A)")
        self.click_in(g, wid, 60, 275)  # Associated Style: the first row, Level 1
        g.key("Down")  # Heading 1
        g.shot("edit_outline")
        self.click_in(g, wid, 40, 434)  # OK
        wid = g.dialog("Outline Define")
        self.click_in(g, wid, 252, 87)  # Options
        g.key("Down", "Return")  # Setup...
        sub = g.dialog("Outline Define Setup")
        g.shot("outline_setup")
        self.click_in(g, sub, 20, 81)  # no System Styles
        self.click_in(g, sub, 40, 130)  # OK
        g.dialog("Outline Define")
        g.shot("outline_define_own")
        g.key("Return")
        g.no_dialog()
        self.menu(g, "i", "n")
        self.answer(g, "Bullets")
        codes, _ = self.saved(g, doc)
        outlines = self.state(doc, {"cmd": "list_outlines"})[0]["outlines"]
        mine = [o for o in outlines if o["name"] == "Mine"]
        assert mine and mine[0]["templates"][0] == "A)", outlines
        assert "[Outline" in codes, codes
        assert any(mine[0].get("styles", [])) or "Heading 1" in json.dumps(self.state(doc, {"cmd": "get_state"})), mine
        answer = self.state(doc, {"cmd": "delete_outline", "name": "Mine"}, {"cmd": "dump_reveal_codes"})
        assert "[Outline" not in answer[-1]["reveal_codes"], answer[-1]["reveal_codes"]
        return "OK (definition stored and started)"

    def styles(self) -> str:
        """The Styles Editor for the number of notes: OK keeps, Cancel leaves."""
        doc = self.make("fn.wpd", {"cmd": "insert_text", "text": "Text"}, {"cmd": "insert_footnote", "text": "note"})
        g = self.start("--no-reveal-codes", "--hide-cursor", doc)
        g.key("ctrl+Home")
        for keep in (False, True):
            self.menu(g, "i", "f", sub=3)
            wid = g.dialog("Footnote Options")
            self.click_in(g, wid, 46, 108)  # In Text...
            time.sleep(0.8)
            g.key("ctrl+End")
            g.type(")" if keep else "?")
            g.shot("styles_editor_note")
            # OK and Cancel stand behind "Style: Ftn#inDoc".
            self.bar(g, 163 if keep else 210)
            time.sleep(0.5)
        self.saved(g, doc)
        assert self.plain(doc) == "Text1)", self.plain(doc)
        g.stop()
        # Format > Styles > Edit...: a code put into a style of the document.
        doc = self.make("own.wpd", {"cmd": "insert_text", "text": "Title\n"}, {"cmd": "play_macro", "source": "PosDocTop ()\nStyleSystemOn (Heading1Style!)"})
        g = self.start("--no-reveal-codes", "--hide-cursor", doc)
        g.key("ctrl+shift+F8")
        wid = g.dialog("Styles")
        self.click_in(g, wid, 60, 32)
        g.key("Down")  # Heading 1
        self.click_in(g, wid, 268, 62)  # Edit...
        time.sleep(0.8)
        g.key("ctrl+Home", "ctrl+i")
        g.shot("styles_editor_heading")
        self.bar(g, 163)
        time.sleep(0.5)
        codes, _ = self.saved(g, doc)
        assert "Ital" in codes, codes
        return "OK (1) in the text, Italic in Heading 1"

    def stylelist(self) -> str:
        """The list of styles: properties with the Enter key, Copy, off codes, Delete; the default for new documents."""
        make = ('StyleCreate ("My"; CharacterStyle!)\nStyleEditBegin ("My"; CurrentDoc!)\nStyleCodes (WithoutOffCodes!; CurrentDoc!)\n'
                'AttributeAppearanceOn (Bold!)\nSubstructureExit ()\nStyleEditEnd (Save!)\nStyleOn ("My")\nType ("Q one")')
        doc = self.make("my.wpd", {"cmd": "play_macro", "source": make})
        g = self.start("--no-reveal-codes", "--hide-cursor", doc)
        g.key("ctrl+shift+F8")
        wid = g.dialog("Styles")
        self.click_in(g, wid, 60, 32)
        g.key(*["Down"] * 7)  # My is the last one
        g.shot("styles_list")
        self.click_in(g, wid, 268, 88)  # Properties...
        sub = g.dialog("Styles Editor")
        self.fill(g, sub, 200, 54, "strong words")
        g.shot("style_properties")
        self.click_in(g, sub, 20, 118)  # no chain
        self.click_in(g, sub, 40, 192)  # OK
        wid = g.dialog("Styles")
        self.click_in(g, wid, 40, 324)  # Apply, to the word of the cursor
        g.no_dialog()
        g.key("ctrl+Home", "End", "Left")
        g.key("Return")
        codes, _ = self.saved(g, doc)
        answer = self.state(doc, {"cmd": "play_macro", "source": 'StyleDelete ("My"; IncludingCodes!; CurrentDoc!)'}, {"cmd": "dump_reveal_codes"})
        assert self.plain(doc).count("\n") == 1, repr(self.plain(doc))
        assert "Bold" in codes and "Bold" not in answer[-1]["reveal_codes"], (codes, answer[-1]["reveal_codes"])
        # File > Document > Current Document Style: Use as Default, then a new document.
        self.menu(g, "f", "d", sub=8)
        time.sleep(0.8)
        g.key("ctrl+End", "ctrl+u")
        g.shot("style_of_document")
        self.bar(g, 290)  # Use as Default
        time.sleep(0.4)
        self.bar(g, 210)  # Cancel: this document stays as it was
        time.sleep(0.4)
        g.key("ctrl+n")
        time.sleep(0.6)
        g.type("x")
        new = self.tmp / "new.wpd"
        g.key("F3")
        wid = g.dialog("Save As")
        g.run("type", str(new))
        g.key("Return")
        g.no_dialog()
        time.sleep(0.5)
        codes = self.state(new, {"cmd": "dump_reveal_codes"})[0]["reveal_codes"]
        assert "Und On" in codes, codes
        return "OK"

    def master(self) -> str:
        """Subdocument, Expand Master and Condense Master with their lists."""
        self.make("a.wpd", {"cmd": "insert_text", "text": "Chapter A"})
        self.make("b.wpd", {"cmd": "insert_text", "text": "Chapter B"})
        doc = self.make("master.wpd", {"cmd": "insert_text", "text": "Master\n"})
        g = self.start("--no-reveal-codes", "--hide-cursor", doc)
        g.key("ctrl+End")
        for name in ("a.wpd", "b.wpd"):
            self.menu(g, "f", "d", sub=0)
            self.answer(g, "Include Subdocument", (120, 38, name), shot="include_subdocument")
        self.menu(g, "f", "d", sub=1)
        wid = g.dialog("Expand Master Document")
        self.click_in(g, wid, 20, 54)  # not the second
        g.shot("expand_master")
        g.key("Return")
        g.no_dialog()
        time.sleep(0.5)
        self.saved(g, doc)
        text = self.plain(doc)
        assert "Chapter A" in text and "Chapter B" not in text, text
        self.menu(g, "f", "d", sub=2)
        self.answer(g, "Condense/Save Subdocuments", shot="condense_master")
        time.sleep(0.5)
        self.saved(g, doc)
        assert "Chapter" not in self.plain(doc), self.plain(doc)
        return "OK (one of two expanded, then condensed)"

    def macros(self) -> str:
        """Record with Edit After, the macro's window with its bar, Save & Compile, Play by name."""
        doc = self.make("mac.wpd", {"cmd": "insert_text", "text": "x\n"})
        g = self.start("--no-reveal-codes", "--hide-cursor", doc)
        g.key("ctrl+End", "ctrl+F10")
        wid = g.dialog("Record Macro")
        g.run("type", "first")
        self.click_in(g, wid, 18, 67)
        g.shot("record_macro")
        g.key("Return")
        g.no_dialog()
        g.type("ab")
        g.key("ctrl+F10")
        time.sleep(0.6)
        g.shot("macro_window")
        file = self.tmp / "first.wcm"
        assert file.exists(), "no first.wcm beside the document"
        assert "first.wcm" in self.title(g), self.title(g)
        g.key("ctrl+End")
        g.type('\nType ("cd")')
        self.bar(g, 288)  # Save & Compile
        time.sleep(0.4)
        source = subprocess.check_output([str(self.cli), "inspect-macro", "--macro", str(file)], env=self.env, text=True)
        assert "cd" in source, source
        self.bar(g, 160)  # Command Inserter...
        wid = g.dialog("Macro Command Inserter")
        g.run("type", "HardReturn")
        g.shot("command_inserter")
        g.key("Return")
        g.no_dialog()
        g.key("ctrl+s")
        time.sleep(0.4)
        g.key("ctrl+F4")
        time.sleep(0.5)
        g.key("alt+F10")
        g.dialog("Play Macro")
        g.run("type", "first")
        g.shot("play_macro")
        g.key("Return")
        g.no_dialog()
        time.sleep(0.5)
        self.saved(g, doc)
        assert self.plain(doc) == "x\nababcd\n", repr(self.plain(doc))
        return "OK (recorded, edited in a window, compiled, played by name)"


    def merge(self) -> str:
        """Create Data File, Quick Data Entry, Create Form File, the bars, Perform Merge."""
        data = self.tmp / "people.wpd"
        empty = self.make("people.wpd", {"cmd": "insert_text", "text": ""})
        g = self.start("--no-reveal-codes", "--hide-cursor", empty)
        g.key("shift+F9")
        wid = g.dialog("Merge")
        g.shot("merge")
        self.click_in(g, wid, 50, 41)  # Data...
        wid = g.dialog("Create Data File")
        for name in ("Name", "City"):
            self.fill(g, wid, 60, 35, name)
            self.click_in(g, wid, 285, 35)  # Add
        g.shot("create_data_file")
        g.key("Return")
        wid = g.dialog("Quick Data Entry")
        rows = [("Ann", "Oslo"), ("Bob", "Rome"), ("Cleo", "Oslo")]
        for i, (name, city) in enumerate(rows):
            self.fill(g, wid, 200, 42, name)
            self.fill(g, wid, 200, 70, city)
            if i < 2:
                self.click_in(g, wid, 415, 35)  # New Record
        g.shot("quick_data_entry")
        self.click_in(g, wid, 38, 338)  # Close
        g.no_dialog()
        g.shot("bar_data")
        codes, _ = self.saved(g, data)
        assert codes.count("ENDRECORD") == 4 and "Cleo" in codes, codes
        g.stop()
        form = self.make("letter.wpd", {"cmd": "insert_text", "text": "Dear "},
                         {"cmd": "set_merge_file", "kind": "form", "data_file": str(data)})
        g = self.start("--no-reveal-codes", "--hide-cursor", form)
        g.key("ctrl+End")
        g.shot("bar_form")
        self.bar(g, 75)  # Insert Field...
        g.dialog("Insert Field Name or Number")
        g.shot("insert_field")
        g.key("Return")
        g.dialog("Insert Field Name or Number")
        g.key("Escape")
        g.no_dialog()
        g.key("shift+F9")
        wid = g.dialog("Merge")
        self.click_in(g, wid, 50, 211)  # Merge...
        wid = g.dialog("Perform Merge")
        g.shot("perform_merge")
        self.click_in(g, wid, 405, 59)  # Select Records...
        sub = g.dialog("Select Records")
        self.click_in(g, sub, 282, 79)  # the second condition is about the City
        g.key("Home", "Down", "Return")
        self.fill(g, sub, 282, 109, "Os*")
        g.shot("select_records")
        g.key("Return")
        wid = g.dialog("Perform Merge")
        self.click_in(g, wid, 405, 31)  # Options...
        g.dialog("Perform Merge Options")
        g.shot("merge_options")
        g.key("Return")
        wid = g.dialog("Perform Merge")
        out = self.tmp / "out.wpd"
        self.fill(g, wid, 190, 105, str(out))
        g.shot("perform_merge_ready")
        g.key("Return")
        g.no_dialog()
        plain = self.plain(out)
        assert "Dear Ann" in plain and "Dear Cleo" in plain and "Bob" not in plain, plain
        # The address book as data file, and an envelope for each record after the letters.
        book = Path(self.env["HOME"]) / ".wprc" / "addresses.json"
        people = [{"first_name": n, "city": c} for n, c in (("Dora", "Ulm"), ("Emil", "Bonn"))]
        script = self.tmp / "book.jsonl"
        script.write_text(json.dumps({"cmd": "address_book", "path": str(book), "add": people}) + "\n")
        subprocess.check_output([str(self.cli), "json", "--script", str(script)], env=self.env)
        letters = self.make("plain.wpd", {"cmd": "insert_text", "text": "Hello "}, {"cmd": "insert_merge_field", "name": "First Name"},
                            {"cmd": "set_merge_file", "kind": "none"})
        g.stop()
        g = self.start("--no-reveal-codes", "--hide-cursor", letters)
        g.key("shift+F9")
        wid = g.dialog("Merge")
        self.click_in(g, wid, 50, 211)
        wid = g.dialog("Perform Merge")
        self.fill(g, wid, 190, 73, "<Address Book>")
        self.click_in(g, wid, 405, 87)  # Envelopes...
        sub = g.dialog("Envelope")
        self.fill(g, sub, 380, 60, "FIELD(First Name), FIELD(City)")
        g.shot("merge_envelope")
        self.click_in(g, sub, 36, 238)  # OK
        wid = g.dialog("Perform Merge")
        both = self.tmp / "both.wpd"
        self.fill(g, wid, 190, 105, str(both))
        g.shot("perform_merge_book")
        g.key("Return")
        g.no_dialog()
        plain = self.plain(both)
        places = [plain.find(t) for t in ("Hello Dora", "Hello Emil", "Dora, Ulm", "Emil, Bonn")]
        assert -1 not in places and places[:2] == sorted(places[:2]) and max(places[:2]) < min(places[2:]), plain
        return "OK (data file, records, bars, field, conditions, merge into a file, address book, envelopes)"

    def mergemacros(self) -> str:
        """A form with a macro: one question for all records, No is the answer of the Enter key."""
        trace = self.tmp / "trace.wpd"
        source = self.tmp / "mark.src"
        source.write_text(f'Application (A1; "WordPerfect"; Default; "US")\nType ("PLAYED")\nFileSave ("{trace}"; WordPerfect_60!; Yes!)\n')
        subprocess.check_output([str(self.cli), "encode-macro", "--src", str(source), "--out", str(self.tmp / "mark.wcm")], env=self.env)
        data = self.make("two.wpd", {"cmd": "set_merge_file", "kind": "data"}, {"cmd": "insert_merge_field_names", "names": ["Name"]},
                         *(c for n in ("Ann", "Bob") for c in ({"cmd": "insert_text", "text": n}, {"cmd": "insert_merge_end_field"},
                                                               {"cmd": "insert_merge_end_record"})))
        form = self.make("macroform.wpd", {"cmd": "insert_merge_field", "name": "Name"}, {"cmd": "insert_text", "text": " "},
                         {"cmd": "insert_merge_code", "kind": "nestmacro", "arg": "mark"},
                         {"cmd": "set_merge_file", "kind": "form", "data_file": str(data)})
        for play in (False, True):
            g = self.start("--no-reveal-codes", "--hide-cursor", form)
            g.key("shift+F9")
            wid = g.dialog("Merge")
            self.click_in(g, wid, 50, 211)  # Merge...
            wid = g.dialog("Perform Merge")
            out = self.tmp / f"played{play}.wpd"
            self.fill(g, wid, 190, 105, str(out))
            g.key("Return")
            g.dialog("Macros in the Form")
            g.shot("macros_in_the_form")
            g.key("alt+p" if play else "Return")
            time.sleep(1.0)
            plain = self.plain(out)
            assert trace.exists() == play and plain.count("PLAYED") == 2 * play and "Bob" in plain, (play, trace.exists(), plain)
            g.stop()
        return "OK (not played without a yes, asked once, played with it)"

    def writing(self) -> str:
        """Grammatik, Grammar-As-You-Go, Prompt-As-You-Go, Language and Character Mapping."""
        text = "He have a dog. An book is big. They was here. Then we saw the house in the town."
        doc = self.make("writing.wpd", {"cmd": "insert_text", "text": text})
        g = self.start("--no-reveal-codes", "--hide-cursor", doc)
        blue = lambda name: (g.shot(name), self.pixels(g, "640x200+0+100", "#1E3CDC"))[1]
        assert blue("grammar_at_start") > 20, "the marks are on in a new window, as in WP"
        self.menu(g, "t", "r", sub=0)  # Proofread > Off
        time.sleep(0.5)
        assert blue("grammar_off") == 0
        self.menu(g, "t", "r", sub=2)  # Proofread > Grammar-As-You-Go
        time.sleep(0.5)
        marked = blue("grammar_on")
        assert marked > 20, f"only {marked} blue pixels"
        g.key("alt+shift+F1")
        wid = g.dialog("Grammatik")
        g.shot("grammatik")
        self.click_in(g, wid, 236, 161)  # Replace: has
        self.click_in(g, wid, 328, 161)  # Skip: An
        self.click_in(g, wid, 236, 161)  # Replace: were
        g.shot("grammatik_end")
        self.click_in(g, wid, 236, 187)  # Undo the last one
        self.click_in(g, wid, 328, 161)  # Skip: An
        self.click_in(g, wid, 236, 161)  # Replace again
        self.click_in(g, wid, 328, 213)  # Close
        g.no_dialog()
        g.key("ctrl+Home")
        time.sleep(1.0)
        g.key("ctrl+End", "ctrl+Left", "ctrl+Left", "ctrl+Left", "ctrl+Left", "ctrl+Left")
        time.sleep(1.0)
        g.shot("prompt")
        g.key("ctrl+Home", "ctrl+shift+Right", "ctrl+shift+Right")
        self.menu(g, "t", "l", sub=0)
        wid = g.dialog("Language")
        self.fill(g, wid, 100, 163, "FR")
        g.shot("language")
        g.key("Return")
        g.no_dialog()
        self.menu(g, "t", "l", sub=2)
        wid = g.dialog("Document Character Map")
        self.click_in(g, wid, 60, 99)  # Greek
        g.shot("character_map")
        g.key("Return")
        g.no_dialog()
        codes, data = self.saved(g, doc)
        want = "[Lang]He has [Lang]a dog. An book is big. They were here."
        assert want in codes, codes
        assert "Greek\0".encode("utf-16-le") in data, "the map is in the file"
        return f"OK ({marked} blue pixels; replaced, undone, language, map)"

    def addresses(self) -> str:
        """The address book: new entry, search, groups, import; used in an envelope."""
        people = self.tmp / "people.csv"
        people.write_text("First Name,Last Name,City,E-mail\nBob,Berg,Oslo,bob@example.org\nCleo,Dahl,Rome,\n")
        doc = self.make("letter.wpd", {"cmd": "insert_text", "text": "To:\n"})
        g = self.start("--no-reveal-codes", "--hide-cursor", doc)
        g.key("ctrl+End")
        self.menu(g, "t", "a")
        wid = g.dialog("Address Book")
        self.click_in(g, wid, 560, 73)  # New...
        sub = g.dialog("New Address")
        for x, y, text in ((170, 19, "Ann"), (400, 19, "Lee"), (200, 113, "1 High Street"), (170, 154, "Bergen"), (170, 182, "5003")):
            self.fill(g, sub, x, y, text)
        g.shot("new_address")
        g.key("Return")
        wid = g.dialog("Address Book")
        self.click_in(g, wid, 560, 201)  # Import...
        sub = g.dialog("Open")
        g.run("type", str(people))
        g.key("Return")
        sub = g.dialog("Address Book")
        time.sleep(0.5)
        g.shot("imported")
        g.key("Return")
        time.sleep(0.5)
        g.shot("address_book")
        self.fill(g, wid, 390, 19, "ann")
        g.shot("address_found")
        g.key("Return")  # Insert the only one found
        g.no_dialog()
        for letter, title in (("v", "Envelope"), ("b", "Labels")):
            self.menu(g, "r", letter)
            wid = g.dialog(title)
            self.click_in(g, wid, 60, 106 if title == "Envelope" else 185)
            sub = g.dialog("Address Book")
            self.fill(g, sub, 390, 19, "berg")
            self.click_in(g, sub, 60, 73)
            g.key("Return")
            time.sleep(0.5)
            g.shot(title.lower())
            g.key("Escape")
            g.no_dialog()
        plain = self.saved(g, doc)[0]
        assert "Ann Lee[HRt]1 High Street[HRt]Bergen, 5003" in plain, plain
        book = next(Path(self.env["HOME"]).rglob("addresses.json"))
        assert (book.stat().st_mode & 0o777) == 0o600, "others can read the book"
        names = [e["last_name"] for e in json.loads(book.read_text())["entries"]]
        assert sorted(names) == ["Berg", "Dahl", "Lee"], names
        return f"OK ({names}, inserted, private)"

    def macrodialog(self) -> str:
        """A macro shows a dialog of its own and asks for text."""
        doc = self.make("asked.wpd", {"cmd": "insert_text", "text": ""})
        source = self.tmp / "ask.wcm"
        source.write_text("""Application (A1; "WordPerfect"; Default; "US")
Who := "Ann"
Big := 0
Left := 1
Right := 0
Kind := "Two"
XDialogDefine ("D"; 50; 50; 240; 150; 1+2+16; "Ask me")
XDialogAddText ("D"; "T"; 10; 10; 60; 12; 1; "Name:")
XDialogAddEditBox ("D"; "E"; 70; 8; 20; 1; 0; Who; 40)
XDialogAddCheckBox ("D"; "C"; 10; 30; 80; 12; "Big letters"; Big)
XDialogAddGroupBox ("D"; "G"; 10; 56; 90; 50; "Side")
XDialogAddRadioButton ("G"; "L"; 8; 8; 60; 12; "Left"; Left)
XDialogAddRadioButton ("G"; "R"; 8; 28; 60; 12; "Right"; Right)
XDialogAddListBox ("D"; "B"; 120; 50; 90; 4; 1; Kind)
XDialogAddListItem ("D"; "B"; "One")
XDialogAddListItem ("D"; "B"; "Two")
XDialogDisplay ("D"; "E")
If (MacroDialogResult = 1)
Type (Who + Big + Left + Right + Kind)
EndIf
GetString (More; "And more:"; "Macro asks")
Type (More)
""")
        g = self.start("--no-reveal-codes", "--hide-cursor", doc)
        g.key("ctrl+shift+F10")
        wid = g.dialog("Play Macro")
        self.fill(g, wid, 100, 39, str(source))
        g.key("Return")
        wid = g.dialog("Ask me")
        self.fill(g, wid, 150, 21, "Bob")
        self.click_in(g, wid, 24, 46)  # Big letters
        self.click_in(g, wid, 32, 122)  # Right
        self.click_in(g, wid, 170, 72)  # One
        g.shot("macro_dialog")
        self.click_in(g, wid, 40, 210)  # OK
        wid = g.dialog("Macro asks")
        g.run("type", "end")
        g.shot("get_string")
        g.key("Return")
        g.no_dialog()
        codes, _ = self.saved(g, doc)
        assert codes.endswith("Bob101Oneend"), codes
        return "OK (typed, checked, chosen, asked for text)"

    def quicklinks(self) -> str:
        """A dialog command in the middle of a macro; QuickLinks and the exceptions to capitals in the dialog it opens."""
        doc = self.make("links.wpd", {"cmd": "insert_text", "text": ""})
        source = self.tmp / "mid.wcm"
        source.write_text('Application (A1; "WordPerfect"; Default; "US")\nType ("Q a")\nQuickCorrectDlg ()\nType ("b ")\n')
        g = self.start("--no-reveal-codes", "--hide-cursor", doc)
        g.key("ctrl+shift+F10")
        wid = g.dialog("Play Macro")
        self.fill(g, wid, 100, 39, str(source))
        g.key("Return")
        wid = g.dialog("QuickCorrect")
        g.shot("quick_correct")
        self.click_in(g, wid, 116, 16)  # QuickLinks
        self.fill(g, wid, 60, 74, "home")
        self.fill(g, wid, 260, 74, "http://www.a.org")
        self.click_in(g, wid, 478, 60)  # Add Entry
        g.shot("quick_links")
        self.click_in(g, wid, 206, 16)  # Format-As-You-Go
        self.click_in(g, wid, 468, 66)  # Exceptions...
        sub = g.dialog("Exceptions")
        self.fill(g, sub, 60, 42, "mr.")
        self.click_in(g, sub, 300, 42)  # Add Entry
        g.shot("quick_exceptions")
        self.click_in(g, sub, 46, 318)  # OK
        time.sleep(0.4)
        g.shot("quick_format")
        self.click_in(g, wid, 46, 440)  # OK
        g.no_dialog()
        time.sleep(0.4)
        g.key("ctrl+End")
        g.type("@Home mr. x dr. y vol. z ")
        codes, _ = self.saved(g, doc)
        text = self.plain(doc)
        assert text == "Q ab Home mr. x dr. y vol. Z ", repr(text)
        assert "[Hypertext]Home" in codes, codes
        return "OK (the macro went on behind the dialog; @Home, mr. and vol.)"

    def recording(self) -> str:
        """Record a footnote, a table and a row, and play the macro in another document."""
        doc = self.make("rec.wpd", {"cmd": "insert_text", "text": ""})
        g = self.start("--no-reveal-codes", "--hide-cursor", doc)
        g.key("ctrl+F10")
        g.dialog("Record Macro")
        g.run("type", "parts")
        g.key("Return")
        g.no_dialog()
        g.type("Q one")
        self.menu(g, "i", "f", sub=0)  # Footnote > Create
        time.sleep(0.5)
        g.type("my note")
        g.key("ctrl+F4")
        time.sleep(0.4)
        g.key("Return", "F12")
        g.dialog("Create Table")
        g.key("Return")
        g.no_dialog()
        g.type("a")
        g.key("Tab")
        g.type("b")
        g.key("ctrl+F10")
        time.sleep(0.6)
        source = subprocess.check_output([str(self.cli), "inspect-macro", "--macro", str(self.tmp / "parts.wcm")], env=self.env, text=True)
        lines = json.loads(source)["source"].splitlines()[1:]
        want = ['Type ({Text: "Q one"})', "FootnoteCreate ()", 'Type ({Text: "my note"})', "Close ()", "HardReturn ()"]
        assert lines[:5] == want, lines
        assert lines[5].startswith("TableCreate (Columns: ") and lines[6:] == [
            "TablePosition (PositionVal: AlignFull!)", 'Type ({Text: "a"})', "PosTableTopCellNext ()", 'Type ({Text: "b"})'], lines
        return f"OK ({len(lines)} commands)"

CHECKS = ("stylelist", "quicklinks", "recording", "macrodialog", "addresses", "writing", "merge", "mergemacros", "lists", "index", "crossref", "contents", "authorities", "outlines", "styles", "master", "macros")

if __name__ == "__main__":
    sys.exit(P.main(Tools, CHECKS, __doc__, "tools_gui"))
