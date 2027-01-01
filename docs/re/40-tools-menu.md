# 40. The Tools menu

How WP 8.1 for Linux does the commands of its Tools menu, what wordexact does, and what is left. All of
it was looked at in the live program on 2027-01-01. The comparisons are macros played in both programs
with `scripts/wp_code_probe.py --ours`, which compares the codes and the text of the two saved files.
Codes are described in the notes on their subject (18, 24, 26); this note has what they did not.

## 1. Reference, outlines and number styles

**Bars.** Tools > Reference has no dialogs of its own. Each of its five commands opens a bar above the
text with fields, Mark, Define..., Close and Generate... . wordexact has the same bars
(`crates/wp-gui/src/tool_bar.rs`) and the dialogs behind them (`reference_forms.rs`).

**Packet `0B`.** The list of child packets in front of its data, by kind:

| Kind | Children |
|---|---|
| Contents | a style for each level, page format |
| List | style, page format, counter of the captions |
| Index | style 1, style 2, concordance (a packet `07` with the path), page format |
| Authorities | style, page format |

**Packet `62`** is a page number format: UTF-16 text with `F920` for the page, `F921` for the secondary page,
`F922` chapter, `F923` volume and `F926` all pages. A range of pages leaves out the text in front of the
first number the second time: with `S. ` and the page `3-5` becomes `S. 3-5`. A `-` in the format is the
hyphen code `84`; the dash of a range is a character.

**Concordance.** Generate puts `D4 14` (flags 00, heading, zero, subheading, zero) behind every match and
renews them each time. Reveal Codes does not show them. Whole words match, in capitals or not; an
apostrophe belongs to a word, a hyphen does not; codes are passed over, a paragraph end is not; notes are
not read. A missing file gives a question in WP and a message here.

**List of captions.** With Auto Reference Box Captions the text of each caption, with its attributes, is an
entry.

**Deleting a definition that is in the text.** WP turns its packet into type `2E` and leaves the code.
wordexact refuses and says why.

**Outline definitions.** Packet `31`: eight PIDs of level styles, a byte of flags at 18, a number (hash), eight
methods from 21, then offsets of a description and of one text for each level, and the name. One of WP's own has its
system number (`AD` to `B3`) in the place of the name and again in that of the description. `OutlineEnd` writes the
same `D3 0E` once more and `D8 06`. Flags: `20` own numbers and styles, `24` own numbers only; of WP's own `23`
Paragraph, Outline and Bullets, `43` Legal and Legal 2, `03` Headings, `27` Numbers.

**The seven outlines of WP**, each played through all eight levels in both programs with the same codes:

| Outline | Styles of the items | Numbers |
|---|---|---|
| Paragraph, Outline, Bullets | `Level 1` to `8`, system `B4` to `BB`: an indent for each level above, number, indent | as in the dialog |
| Legal, Legal 2 | `Legal 1` to `8`, `BC` to `C3`: number at the margin, indent | `1.1.1`, `1.01.01`, no full stop |
| Headings | `Heading 1` to `5`, `C4` to `C8`, without numbers; `Heading 6` to `8`, `C9` to `CB` | `1.`, `a.`, `1)` |
| Numbers | none | as Paragraph; the text follows at once |

In Numbers a new line has no number; Demote then makes an item one level below the last one, Promote one of its level.
Without any outline `OutlineParagraphNumber` makes an item of Paragraph and writes no definition.
The older command `insert_outline_define` of `wp-cli json` and Insert > Outline/Bullets still write numbers of our
own without styles.

**Contents.** The last level, if it wraps (`ToCDefine (Yes!...)`), begins with `[Back Tab][Hd Left Ind]`, and its number
stands behind the text, in brackets where the format would put it at the margin. Entries without a number keep the
two codes around it (`8A`, `8B`); in lists and indexes they do not.

**Number styles of notes.** The number in the text has the system style `90` (footnote) or `91` (endnote), that in
the note `A4` or `A5`. An edited style has bit 0 of byte 27 cleared and a new hash, and WP writes all
notes anew.

**Left out.** In Generate: saving subdocuments and building hypertext links. In Define Outline: Associated
Style, Setup and Reset. In the Styles Editor: Description, Type, Enter Key, Show Off Codes and Use as
Default; the codes are edited, the rest stays as it was.

## 2. Merge

**Dialogs.** Merge (Data, Form, Merge), Create Merge File, Create Data File, Quick Data Entry, Insert Merge
Codes, Insert Field Name or Number, Create Form File, Associate, Perform Merge, its Options and Select Records.
A document that is a form or a data file has a bar: Insert Field, Date, Merge Codes, Keyboard, Merge, Go to
Data, Options; or End Field, End Record, Merge Codes, Quick Entry, Merge, Go to Form, Options.

**Commands that depend on the program around the merge:**

| Command | WP 8.1 | wordexact |
|---|---|---|
| `SYSTEM(page)` | the page of the result | equal |
| `SYSTEM(name)`, `(path)` | nothing: the result has no name | equal |
| `SYSTEM(row)`, `(column)`, `(cell)`, `(footnote)`, `(endnote)` | `0` in plain text | equal there; inside tables not compared |
| `SYSTEM(line)` | `1.0` | empty, with a warning |
| `SYSTEM` with another name or a number | the merge ends there | equal |
| `NESTMACRO` | the macro is played at this place | equal |
| `CHAINMACRO` | played at the end of the result; a macro that was never compiled is passed over | equal |
| `EMBEDMACRO` | WP stood still in our runs | played like `NESTMACRO` |
| `PRINT` | prints what was made, and goes on with an empty document | the window does, after a question |

BEEP, CANCELOFF, CANCELON, DISPLAYSTOP, PROCESSON, PROCESSOFF, REWRITE, STEPOFF, FEPOFF, FEPON, ONCANCEL,
ONERROR, PROMPT, STATUSPROMPT, WAIT and LOOK leave the text of the result as it is in both programs. STEPON
makes WP wait for a key after every step; here it is skipped with a warning.

A form is a file that may come from anybody. So the window asks once before it plays the macros of a form, and
once before it prints. The Enter key answers the first question with No. A macro and a form that start each other end after four rounds. Macros, like all files a form names, come only from the folder of the form.

**Select Records** (`MergeCondition`, `MergeSelect`, `MergeMark`), 76 cases equal: a record must meet all
conditions of one row; `a;b` is a list, `!` in front means all but these, `*` and `?` stand for letters, capitals do
not matter. `a-b` is a range, also in a name: `Smith-Jones` does not find Smith-Jones. An end that is left out is open.
Two ends of a range are compared as whole numbers if both begin with one, where WP reads up to the first sign that is
no digit (`1.5` and `1,200` are 1), else as text. What these commands and `MergeRepeat`,
`MergePageBreak` and `MergeBlankField` set holds for all later merges of the macro. Without page breaks WP
puts nothing between the records.

**Envelopes** in Perform Merge are written after the letters, one for each record. WP's were not compared.

## 3. Grammatik, Grammar-As-You-Go, Prompt-As-You-Go

WP's Grammatik is a program of its own in a window of its own. Its dialog names a rule class, explains the
problem, and has Replace, Skip, Next Sentence and Close. Check chooses the part of the text, Options > Writing
Style one of ten styles and three degrees of formality, and Edit switches rule classes on and off.

**Our checker** (`crates/wp-core/src/grammar.rs`) has the same frame with its own rules and texts. Nothing was
taken from Corel's rules or messages. It is **not** equal to Grammatik. Grammatik takes sentences apart; ours looks
at a few neighbouring words. It has 29 of WP's classes:

- grammar: articles, verbs that do not fit a pronoun in front of them, wrong forms after `have`, `did` and
  `to`, `could of`, `their is`, `more then`, double negatives, `more better`, `between you and I`;
- mechanics: doubled words, spaces at commas, brackets without a partner, small letters after a full stop,
  days and months, questions with a full stop, `with out`;
- style: wordy, redundant, worn, old and colloquial expressions, long sentences, many passives.

Not there: classes that need the structure of a sentence (comma splice, run-on and incomplete sentences, tense
shift, noun phrases and so on), number style, trademarks. The dialog lists only the classes that have rules.

**False alarms.** Measured with `wp-cli json` `check_grammar` on the 335 files of the corpus, 2.2 million words, with the
style General. The corpus is mostly edited reports, letters and transcripts of meetings.

- The grammar and mechanics classes marked 142 places: brackets 36, articles 29, doubled words 18,
  subject and verb 17, punctuation 11, capitals 8, possessive forms 8, homonyms 4, verb forms 4,
  double negatives 3, infinitives 3, question mark 1. Read one by one from extracts of 200 letters, two are wrong: a word a
  program wants twice, and `should of you have`, where the advice does not fit. Of the 36 brackets, whose partner
  may stand in the next paragraph, the extracts do not always tell. A second reading had found six more that were wrong
  (`as they need to to support it`, `an hypothesis`); they are silent now. The 17
  about subject and verb are all from spoken English (`we was`).
- The style classes marked 19,882 places, about 9 in 1000 words: 10,120 passives (only where more than 3 of the last 10
  sentences are passive), 7,266 sentences with more than 40 words, 1,374 wordy expressions and 1,122 others. They
  are advice, not mistakes, and were not read one by one. Grammar-As-You-Go does not show them.
- How many mistakes stay unmarked was not measured. It is most of them. Of 25 common mistakes made up for a test, 18 were
  found; not found were for instance `The dogs is here`, `There house is big` and `I seen him`.

Text in another language, in capitals, or without writing tools is not read.

All three are on in a fresh WP 8.1 (live: "I receive an letter. He have a dog." gets blue lines under "an" and "have"
without any setting), so they are on here until the user switches them off.

**Prompt-As-You-Go** is a field on the property bar: the correction for the word at the cursor in red (spelling) or
blue (grammar), or words of a similar meaning in black. wordexact looks the word up after the keys have been
still for a moment.

## 4. Language

**Settings** writes `D4 1C`: the new language as two letters, then the old one with its signs for decimals and
thousands, as in `D4 1C 12 00 | 00 | 02 00 | 'DE' | 'US' 2E 00 2C 00 | 12 00 D4`. Behind selected text the old language
returns. Disable Writing Tools writes `D4 2D` with 1 (off) or 0. Reveal Codes shows `Lang` and `Writing Tools`.
`XX` is "other"; WP still checks such text as English. Three macros gave equal codes, and WP opened and saved our file.

In wordexact spelling, grammar and hyphenation are for the four kinds of English. For another language the
spelling is checked if a hunspell list is in `dictionaries` beside the preferences or in `/usr/share/hunspell`;
without one nothing is marked. None is included. There is no hyphenation for other languages, as in WP.

**Character Mapping** makes the file smaller: packet `06` says which characters the bytes `01`..`7F` stand for. Its layout:
size, one zero byte, the offset of the name, the offset of the table, the name, and 127 pairs of number and set. A file brings its
table along, so wordexact writes tables of its own for Greek and Cyrillic. Live WP 8.1 opened both files,
showed the text and saved it. While doing this, the Greek letters with accents (set 8, 52 to 69) were missing in
wordexact's table of characters and were saved as `?`; they are there now.

## 5. Address Book

WP 8.1 for Linux has no address book. Its command shows a text that explains how another program can be linked.
wordexact's is its own (`crates/wp-core/src/address_book.rs`): one JSON file, `addresses.json`, beside the preferences.

- The file has the mode 0600 and a new folder 0700. It is written in one step. Every change reads the file again first,
  so that two windows do not undo each other. A damaged, foreign or newer file is never written over.
- vCard 2.1, 3.0 and 4.0 and CSV can be read; vCard 3.0 and CSV are written.
- It serves envelopes, labels and merges (data file "Address Book").
- It is not encrypted.

## 6. Macros

**Dialogs.** `XDialogDefine`, 15 `XDialogAdd...` commands, `XDialogDisplay`, `XDialogDestroy` and `GetString` work in the
window. `MacroDialogResult` is 1 for OK, 2 for Cancel and for closing the window, or the name of the button. A check
box gives 0 or 1. `wp-cli play-macro --answers` takes prepared answers; without an answer a dialog counts as cancelled.

**Searching.** A search that finds nothing ends the macro, unless `OnNotFound` names a label or `NotFound (Off!)` came
before. 11 cases of `Match...` and `Search...` are equal.

**Notes, headers, watermarks, comments, full forms and styles.** After `FootnoteCreate ()`, `HeaderA (Create!)`,
`StyleEditBegin (...)` and the like, commands work inside that part until `SubstructureExit ()` or `StyleEditEnd`. Headers and
watermarks stand at the start of the paragraph.

**Undo.** WP takes back a change together with the text typed after a code. Text that was typed after a move or
at the start needs `Undo` twice; the first one does nothing. wordexact does the same in the seven macros tried. Each document has its own steps: `Undo` behind a
note or a header that the macro has just left takes the whole note back.

**Deleting a block.** When a block of whole words is deleted or cut, WP takes the space in front along, or where
there is none, at the start of a line, the one behind. Text typed over a block does not do that. Played in macros
only; the Delete key of the window was not compared.

**Border spacing** in a border code: `4000` a byte pair for Automatic Spacing (`02 02` on, `02 00` off), `1000` four
values inside, `0800` four values outside, left, right, top and bottom. `BorderInsideSpacing` calls its
parameters bottom, left, right and top, and still fills the places in the order they come.

**Cells.** The packet `61` of a table has the names of cells: size, name, one byte, row, column. So
`PosTableCell ("Calendar.Month")` works.

**The 28 shipped macros.** Played in both programs with the same codes: `capital`, `checkbox`, `edocbeg`, `filestmp`, `fontdn`,
`fontup`, `pagexofy`, `transpos`. Of four more the dialogs were answered in the source, and WP's `draft.wpg` stood for
pictures that are not in our copy: `parabrk` with four of its breaks, `watermrk` with text and with a picture, `reverse` for a paragraph
and for a table cell gave the same codes. Not the same:

- `reverse` with a text box: `BoxContentEdit` with `EditPaste`, `FillColors` inside a box and `BoxEdit` are not there.
  The text comes out wrong.
- `pgborder` writes its box to another anchor (`DF 02`, WP `DF 01`).
- `parabrk` with a picture as wide as the page: WP leaves `E2 00` codes that we do not write.

`endfoot`, `footend` and `linenum` could not be compared: their search string is a code
that is lost when the macro is read as text. `calfill` fills in the title of WP's calendar and then ends, because the table
functions `DateText` and `DateValue` are not built. The others were not compared.

**Blocks.** A change of font, size, color, language or border leaves the block as it is, with the new codes in it: text
typed next takes the place of all of it. `SelectParagraph` takes the hard return along, a mark for contents or a
list leaves it out. Sizes are tenths of a point; the size that is there already writes no code.

**What a macro cannot do here.** `AppExecute` starts no program. `FontDlg` and the like open after the macro
has ended, not in the middle of it. `MatchWithFont`, `MatchWithFontSize` and `MatchWithAttributes` know only their
Off state.

**Exports.** `ExportPdf`, `ExportPostScript` and `Print` lay the document out with the fonts of the program, no
longer with rough widths.

## 7. How to check

- `python3 scripts/test_tools_gui_xvfb.py --display N`: the window, with every dialog of this note.
- `python3 scripts/gate_phase11_unknown.py --only 'definitions|outlines|note_styles|language|_map$'`: live WP
  opens and saves our files without an unknown code.
- `cargo test -p wp-core --test reference_tools --test macro_dialogs --test native_merge`.
