#!/usr/bin/env python3
"""Play the macros shipped with WP 8.1 in live WordPerfect and in wordexact and compare the codes.

Every case is one of WP's 28 US macros (read from the reference set-up, never copied here) with a
document to play it on. Dialogs are answered in the source, the same way for both programs: where
the macro says `XDialogDisplay (name; ...)` the case gives the values of the controls and the
button, and `MacroDialogResult` becomes a variable. Windows that only say "please wait" are left
out. `Quit` becomes a jump to the end, where the harness saves the document.

  python3 scripts/check_shipped_macros.py --display 120 --name NAME --out DIR [--only REGEX] [--ours-only]

Needs the reference set-up of reference/NOTES.md, Docker, Xvfb and a built wp-cli.
"""

from __future__ import annotations

import argparse
import json
import re
import subprocess
import sys
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
import compare_real_files as C  # noqa: E402
import gate_phase10_live as G  # noqa: E402
import wp_code_probe as P  # noqa: E402

WP8 = C.SYSROOT / "usr/lib/wp8"
PICTURE = "samples/draft.wpg"
NOTES = """Type ("one")
{0}noteCreate ()
Type ("first note")
SubstructureExit ()
Type (" two")
{0}noteCreate ()
Type ("second ")
AttributeAppearanceOn (Bold!)
Type ("note")
AttributeAppearanceOff (Bold!)
SubstructureExit ()
Type (" three")
"""
LINES = "\n".join(f'Type ("line {w} here")\nHardReturn ()' for w in ("one", "two", "three", "four")) + "\n"
WORDS = 'Type ("some plain words")\n'
TABLE = 'TableCreate (2; 2)\nType ("head")\nPosTableCellNext ()\nType ("more")\nPosTableCellPrevious ()\n'

# Name of the case, the macro, what stands in front of it, and the answers: for each dialog the
# button (1 OK, 2 Cancel, or a name in quotes) and the values of variables.
CASES: list[dict] = [
    dict(name="capital", before='Type ("hello big world")\nPosWordPrevious ()\n'),
    dict(name="checkbox", before=WORDS),
    dict(name="edocbeg", before=WORDS),
    dict(name="filestmp", before=WORDS),
    dict(name="fontdn", before=WORDS),
    dict(name="fontup", before=WORDS),
    dict(name="pagexofy", before=WORDS, answers={"Dlg1": (1, {"PositionStr": "Bottom Center"})}),
    dict(name="transpos", before='Type ("ab")\n'),
    dict(name="endfoot", before=NOTES.format("End")),
    dict(name="endfoot_block", macro="endfoot", before=NOTES.format("End") + "PosDocTop ()\nSelectDocBottom ()\n"),
    dict(name="endfoot_none", macro="endfoot", before=WORDS, answers={"XMB": (1, {})}),
    dict(name="footend", before=NOTES.format("Foot")),
    dict(name="footend_block", macro="footend", before=NOTES.format("Foot") + "PosDocTop ()\nSelectDocBottom ()\n"),
    dict(name="linenum", before=LINES, answers={"LINE": (1, {"TheLine": 3, "TheChar": 4})}, after='Type ("Q")\n'),
    dict(name="linenum_far", macro="linenum", before=LINES, answers={"LINE": (1, {"TheLine": 30, "TheChar": 4})}, after='Type ("Q")\n'),
    dict(name="ctrlsftf", strings={"From": "a", "To": "b"}),
    dict(name="resume", before=WORDS),
    dict(name="exec", before=WORDS),
    dict(name="ctrlm", before=WORDS),
    dict(name="softfonts"),
    dict(name="lawfax", open="wpexpdocs/us/lawfax.wpt",
         answers={"Fax": ("OKBttn", {}), "Fax2": ("OKBttn2", {"XB1": 1, "XB4": 1, "Response": "Monday"})}),
    dict(name="lawfax_conf", macro="lawfax", open="wpexpdocs/us/lawfax.wpt",
         answers={"Fax": ("OKBttn", {"RB1": 0, "RB3": 1}), "Fax2": ("OKBttn2", {"XB2": 1, "XB3": 1})}),
    dict(name="graph", open="wpexpdocs/us/graph.wpt", answers={"Graph": ("OKBttn", {})}),
    dict(name="graph_small", macro="graph", open="wpexpdocs/us/graph.wpt", answers={"Graph": ("OKBttn", {"Medium": 0, "Small": 1})}),
    dict(name="calfill_up", macro="calfill", open="wpexpdocs/us/cal_up.wpt", answers={"Calendar": ("OK", {"Month[1,2]": "March", "Year": 2027})}),
    dict(name="calfill_side", macro="calfill", open="wpexpdocs/us/cal_side.wpt", answers={"Calendar": ("OK", {"Month[1,2]": "February", "Year": 2028})}),
    dict(name="abbrev", before='Type ("one ASAP two")\n', answers={"Dlg1": ("Pb1", {})}, name_labels=True),
    dict(name="closeall", before=WORDS, answers={"Dlg1": (1, {"Doc[?DocNumber;2]": 0})}, after='FileNew ()\nType ("new "+?DocBlank)\n'),
    dict(name="saveall", before=WORDS, answers={"Dlg1": (2, {})}),
    dict(name="macrocnv", before=WORDS, answers={"ConvertDlg": (2, {})}),
    dict(name="pleading", before=WORDS, answers={"Pleading": ("OK", {})}),
    dict(name="pleading_plain", macro="pleading", before=WORDS,
         answers={"Pleading": ("OK", {"LinesLeft": 1, "LinesRight": 0, "StopNum": 25, "Justify": "Full"})}),
    dict(name="pgborder", before=WORDS, answers={"Dlg1": (1, {"Choice": "Modern"})}),
    dict(name="watermrk_text", macro="watermrk", before=WORDS,
         answers={"Dlg1": [(1, {"TxtWtmk": 1, "WpgWtmk": 0}), (1, {"WatermarkText": "Draft copy"})], "XMB": (2, {})}),
    dict(name="watermrk_picture", macro="watermrk", before=WORDS,
         answers={"Dlg1": [(1, {}), (1, {}), (1, {"Choice": "Draft"})]}),
    *(dict(name=f"parabrk_{kind.split()[0].lower()}", macro="parabrk", before='Type ("first")\nHardReturn ()\nType ("second")\nPosLineUp ()\n',
           answers={"Dlg1": ("Pb1", {"Choice": kind})})
      for kind in ("Dots", "Squares", "Pound Signs", "Star (wpg)", "Fancy Floral (wpg)", "Line 1 (wpg)", "Line 4 (wpg)")),
    dict(name="reverse_box", macro="reverse", before=WORDS, answers={"Dlg1": (1, {})}),
    dict(name="reverse_para", macro="reverse", before=WORDS, answers={"Dlg1": (1, {"TextBox": 0, "Paragraph": 1})}),
    dict(name="reverse_cell", macro="reverse", before=TABLE, answers={"Dlg1": (1, {"CntrTxt": 1, "FillColor": "Dark Blue"})}),
]


def value(v) -> str:
    return f'"{v}"' if isinstance(v, str) else str(v)


def source(case: dict, cli: Path, pictures: str) -> str:
    """The macro with its dialogs answered, ready to stand inside another macro."""
    path = WP8 / "wpmacros/us" / f"{case.get('macro', case['name'])}.wcm"
    done = subprocess.run([str(cli), "inspect-macro", "--macro", str(path)], capture_output=True, text=True, check=True)
    text = json.loads(done.stdout)["source"]
    text = re.sub(r'(?im)^\s*Application\s*\(.*\)\s*$', "", text)
    answers = {k.lower(): list(v) if isinstance(v, list) else v for k, v in case.get("answers", {}).items()}
    names = {m[1].lower(): m[2] for m in re.finditer(r'(?i)(\w+)\s*:=\s*"([^"]*)"', text)}

    def known(name: str) -> str:
        name = name.strip()
        return name.strip('"') if name.startswith('"') else names.get(name.lower(), name)

    groups, controls = {}, []
    for kind, rest in re.findall(r"(?im)XDialogAdd(\w+)\s*\((.*)\)", text):
        parts = [p.strip() for p in rest.split(";")]
        owner = known(parts[0]).lower()
        owner = groups.get(owner, owner)
        if kind.lower() == "groupbox" and len(parts) > 1:
            groups[known(parts[1]).lower()] = owner
        controls.append((kind.lower(), parts, owner))

    def display(m: re.Match) -> str:
        name = known(m[1])
        given = answers.get(name.lower(), (1, {}))
        if isinstance(given, list):  # one dialog after the other, in the order of the source
            given = given.pop(0) if len(given) > 1 else given[0]
        button, values = given
        # A dialog gives every variable of its controls a value; a macro may read one it never set.
        unset = []
        for kind, parts, owner in controls:
            at = {"popupbutton": 6, "text": 99, "listitem": 99, "pushbutton": 99, "groupbox": 99}.get(kind, 7)
            if owner == name.lower() and len(parts) > at and re.fullmatch(r"[A-Za-z]\w*", parts[at]) and parts[at] not in values:
                empty = "0" if kind in ("radiobutton", "checkbox", "counter") else '""'
                unset.append(f"If (Exists ({parts[at]}) = 0)\n{parts[at]} := {empty}\nEndIf")
        lines = unset + [f"{k} := {value(v)}" for k, v in values.items()]
        return "\n".join(lines + [f"AnsResult := {value(button)}"])

    text = re.sub(r"(?i)\bXDialogDisplay\s*\(([^;)]*)[^)\n]*\)", display, text)
    for var, v in case.get("strings", {}).items():
        text = re.sub(rf"(?im)^\s*GetString\s*\({var};.*$", f"{var} := {value(v)}", text)
    text = re.sub(r"(?i)\?PathGraphicsSupplemental\b", f'"{pictures}"', text)
    text = text.replace('"/borders"', '""').replace('?PathMacros+"abbrev.data"', f'"{pictures}/abbrev.data"')
    text = re.sub(r"(?i)\bMacro(X?)DialogResult\b", "AnsResult", text)
    text = re.sub(r"(?im)^(\s*)Quit\b", r"\1Go (HarnessEnd)", text)
    # WP's compiler takes some of the macros only if their labels were named before they come.
    labels = re.findall(r"(?im)^\s*Label\s*\(([^)]*)\)", text) if case.get("name_labels") else []
    text = "".join(f"If (1 = 2)\nGo ({x})\nEndIf\n" for x in labels) + text
    return f"{case.get('before', '')}{text}\nGo (HarnessEnd)\nLabel (HarnessEnd)\n{case.get('after', '')}"


def main() -> int:
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument("--display", type=int, default=120)
    ap.add_argument("--name", default="shipped_macros")
    ap.add_argument("--out", type=Path, required=True)
    ap.add_argument("--only")
    ap.add_argument("--stall", type=float, default=25)
    ap.add_argument("--ours-only", action="store_true", help="compare with the files WP saved before")
    ap.add_argument("--full", action="store_true")
    ap.add_argument("--wp-cli", type=Path, default=G.default_cli())
    a = ap.parse_args()
    out, cli = a.out.resolve(), a.wp_cli.resolve()
    out.mkdir(parents=True, exist_ok=True)
    # The macros' own pictures are not in the reference set-up: one of WP's drawings stands for each.
    drawn = out / "pictures"
    drawn.mkdir(parents=True, exist_ok=True)
    wanted = [f"ender{i:02}.wpg" for i in range(1, 11)] + [f"bord{i:02}{p}.wpg" for i in range(1, 14) for p in "lp"]
    texts = (WP8 / "wpmacros/us/watermrk.wcm").read_bytes()
    wanted += sorted({m.decode() for m in re.findall(rb"\w+\.wpg", texts)})
    for w in wanted:
        (drawn / w).write_bytes((WP8 / PICTURE).read_bytes())
    pictures = [drawn / w for w in wanted]
    # Two abbreviations in place of WP's data file, which has none.
    data = G.Session(cli)
    data.send(cmd="insert_merge_field_names", names=["Abbreviation", "Expansion"])
    for short, long in (("ASAP", "as soon as possible"), ("FYI", "for your information")):
        for part in (short, long):
            data.text(part)
            data.send(cmd="insert_merge_end_field")
        data.send(cmd="insert_merge_end_record")
    data.send(cmd="save_wpd", path=str(drawn / "abbrev.data"))
    data.close()
    pictures.append(drawn / "abbrev.data")
    equal = tried = 0
    for case in CASES:
        name = case["name"]
        if a.only and not re.search(a.only, name):
            continue
        tried += 1
        opened = str(WP8 / case["open"]) if "open" in case else None
        probe = [(name, opened, source(case, cli, "/batch/in"))]
        saved = out / f"{name}.wpd"
        if not a.ours_only:
            saved.unlink(missing_ok=True)
            (out / name).mkdir(exist_ok=True)
            try:
                data = P.run(probe, a.display, a.name, out / name, cli, a.stall, pictures)[name]
            except SystemExit as wrong:
                data = print(f"   {wrong}")
            if data:
                saved.write_bytes(data)
        wp = P.show(P.area(saved.read_bytes()), a.full) if saved.is_file() else "(not saved)"
        mine = P.ours([(name, opened, source(case, cli, str(drawn)))], out, cli)[name]
        our = P.show(P.area(mine), a.full) if mine else "(not saved)"
        if mine:
            (out / f"{name}.ours.wpd").write_bytes(mine)
        same = saved.is_file() and P.alike(our, wp)
        equal += same
        print(f"{name:16} {'same' if same else 'DIFFERENT'}", flush=True)
        if not same:
            print(f"   WP   {wp[:3000]}\n   ours {our[:3000]}", flush=True)
    print(f"{equal} of {tried} cases have the same codes")
    return 0 if equal == tried else 1


if __name__ == "__main__":
    sys.exit(main())
