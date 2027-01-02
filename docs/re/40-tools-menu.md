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

**Deleting a definition that is in the text.** WP turns its packet into type `2E`. The code of a list or a section stays,
and nothing is generated for it any more; the code of an outline goes, and its items become items of Paragraph. The
same type `2E` is left of a deleted style (byte 26 is 4 if its codes went too, 5 if they stayed) and of a deleted counter.
wordexact does the same. WP drops the codes of a deleted counter when it opens the file again, also in its own files.

**Build Hypertext Links (Generate > Options).** The page numbers of contents, lists, indexes and cross-references become
links. In front of each mark that a number leads to stands `[Bookmark]` (`D4 25`) with a packet `09` of its own kind:
`00 00 0C k 01 00 nn nn 00 00`. Bit 4 of the third byte says that Generate made it; the name is a 1 and a number, not
text; `k` is `FF` for a mark around text, 8 for a target and 0 for an index mark. The link (`D4 34`) names it with a
packet `17` of the same six bytes. A place in a subdocument is named with the file too. `2-4, 6` are three links. Generating
without the option takes links and bookmarks away again. Two documents (contents, list, index, reference; an index with
ranges) gave the same codes as WP. Captions and authorities are linked in the same way here; WP's were not looked at.

**Subdocuments** count for Generate. WP expands them for it. With Save Subdocuments, which is on at first, or with links
they stay expanded, and condensing later writes what was generated in them; the files themselves are not
touched by Generate. Otherwise they are links again at the end. wordexact does this too.

**Order.** Definitions at one place are written in the order of their codes: a new one goes behind those that are there.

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
Only after `OutlineOn` does the Enter key number it; that mode of WP's window is not there in wordexact.
Without any outline `OutlineParagraphNumber` and `OutlineOn` make an item of Paragraph and write no definition. Insert >
Outline/Bullets does the same now, and choosing one of WP's outlines writes WP's definition at the start of the paragraph
(`OutlineStyleSelect`, seven of seven equal). In Headings the line behind a heading is plain; Demote makes it a heading
one level below the last. The command `insert_outline_define` of `wp-cli json` still writes numbers without styles
if it is given a name.

**Associated Style.** The PID of another paragraph style stands in packet `31` for its level. The item then is a
paragraph of that style, with a number only if the style has one. Changing one of WP's own clears bit 1 of the
flags (`23` becomes `22`), gives a new hash and writes the style PIDs into `D3 0E`. Measured with `Heading 2` and with a
style of the document for level 1. **Reset** gives one of WP's own its first state. **Setup** chooses what the list shows
and where new definitions go. WP has a personal and a shared library file; wordexact has the personal one,
`outlines.wpd` beside the preferences.

**Contents.** The last level, if it wraps (`ToCDefine (Yes!...)`), begins with `[Back Tab][Hd Left Ind]`, and its number
stands behind the text, in brackets where the format would put it at the margin. Entries without a number keep the
two codes around it (`8A`, `8B`); in lists and indexes they do not.

**Number styles of notes.** The number in the text has the system style `90` (footnote) or `91` (endnote), that in
the note `A4` or `A5`. An edited style has bit 0 of byte 27 cleared and a new hash, and WP writes all
notes anew.

**The Styles Editor** has the name, a description, the type, the Enter key, and the codes with Show 'Off Codes'. In packet `30`:
bytes 2-3 the PID of the style the Enter key goes on with, 26 the type, bits `0C` of 27 the Enter key (0 ends the
line, 4 off, `0C` off and on again or on to the linked style), 28-29 a hash, 30-31 the end of the name; the description stands between the
name and the codes. wordexact has Format > Styles as WP's list with Create, Edit and Options; name, description,
type and Enter key are in a dialog of their own (Properties), because the codes are edited in a window here. WP's Setup of
style libraries and Reset are not there. **Use as Default** for the style of the document: wordexact keeps it in
`initialstyle.wpd` beside the preferences. Where WP keeps its own was not looked up.

**What a style ends with (live, 2027-01-02).** A paired style ends with the codes it begins with, in the same order. Attributes are
switched off. A code with a value (font, size, color, language, margins, justification, line and paragraph spacing, tab
set, indents, hyphenation, page numbers) comes again: in packet `30` with the same value, in the text with the value
from in front of the style. The code for the face keeps the size of the style; the one for the size follows. wordexact wrote only
attributes there, so a style with a font or a margin changed all text behind it, in WP too. `document/style_ends.rs` does it
now and writes the values again after each edit of codes. Of 1,179 files of WP none has other values than this rule gives.
Not done: the code for page numbers.

Number 0x80 to 0xFF behind the head of packet `30` is one of WP's own styles; anything else there is a name of one
letter. Some 60 styles of the corpus have such names. They were not read before.

`StyleDelete (..; LeavingCodes!)` leaves no codes between two paragraphs of the same style. WP takes the codes of a deleted style out
paragraph by paragraph when it lays them out; wordexact takes them all out at once.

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
| `SYSTEM(row)`, `(column)`, `(cell)`, `(footnote)`, `(endnote)` | `0` in plain text, the place in a table | equal |
| `SYSTEM(line)` | `1.0` | equal |
| `SYSTEM` with another name or a number | the merge ends there | equal |
| `NESTMACRO` | the macro is played at this place | equal |
| `CHAINMACRO` | played at the end of the result; a macro that was never compiled is passed over | equal |
| `EMBEDMACRO` | fails: WP does not find the macro it has written itself | played like `NESTMACRO` |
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

**Envelopes** are written after the letters, one for each record. Those of macros equal WP's ([note 24](24-native-merge.md)); the paper
size of the dialog's was not compared.

## 3. Grammatik, Grammar-As-You-Go, Prompt-As-You-Go

WP's Grammatik is a program of its own in a window of its own. Its dialog names a rule class, explains the
problem, and has Replace, Skip, Next Sentence and Close. Check chooses the part of the text, Options > Writing
Style one of ten styles and three degrees of formality, and Edit switches rule classes on and off.

**Our checker** (`crates/wp-core/src/grammar.rs`) has the same frame with its own rules and texts. Nothing was
taken from Corel's rules or messages. It is **not** equal to Grammatik. Most rules look at a few neighbouring words; those in
`grammar/structure.rs` at clauses. It has 34 of WP's classes:

- grammar: articles, verbs that do not fit a pronoun in front of them, wrong forms after `have`, `did` and
  `to`, `could of`, `their is`, `more then`, double negatives, `more better`, `between you and I`;
- mechanics: doubled words, spaces at commas, brackets without a partner, small letters after a full stop,
  days and months, questions with a full stop, `with out`;
- style: wordy, redundant, worn, old and colloquial expressions, long sentences, many passives.

- structure (since 2027-01-02): the subject across a phrase (`The list of names are`), adverbs in between, `there is two`,
  `people who was`; Comma Splice, Run-on Sentence, Incomplete Sentence, Tense Shift and Noun Phrase (`these car`).

The structure rules know about 400 common verbs with their forms, 1,000 nouns and 170 adjectives, a list of our own. A subject or
a clause counts only if all its words are in the list, so a sentence with other words passes in silence. Not there:
number style, trademarks, and agreement in sentences with names and rare words. The dialog lists only the classes that
have rules.

**Two rates of the structure rules** (`cargo test -p wp-core --test grammar_sentences -- --nocapture`; the sentences are our own, in
`crates/wp-core/tests/data/`):

| Sentences | Mistakes found | Wrong marks in right sentences |
|---|---|---|
| The list the rules were made with | 84 of 91 (60 of 91 in the first run, before any change) | 0 in 236 |
| A second list, written afterwards, for which nothing was changed | 36 of 48 | 0 in 101 |

Both lists are short sentences with common words. On other text less is found. On the corpus (335 files, 2.2 million words) the
five new classes, agreement and verb forms mark 102 places. Read one by one, 2 are wrong (`those court of claims cases`,
`a conditions of approval study`), and two more could not be judged from the extract. Most are from spoken
English: `we was`, and two sentences with a comma between them.

**False alarms of the other rules.** Measured before the structure rules were there with `wp-cli json` `check_grammar` on the 335 files of the corpus, 2.2 million words, with the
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
  found; not found were for instance `The dogs is here` (found now), `There house is big` and `I seen him`.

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

**Undo.** One step is what was done at one place: text typed on, or codes and the text behind them. A move of the
cursor or a deletion begins a new one. (An earlier version of this note said that text needs `Undo` twice. That was WP's
QuickCorrect, whose capital at the start of a sentence is a step of its own.) Of 38 macros 35 agree; the others begin
with such a capital. `Redo` and `UndoOff` are there too. Each document has its own steps: `Undo` behind a
note or a header that the macro has just left takes the whole note back.

**Deleting a block.** When a block of whole words is deleted or cut, WP takes the space in front along, or where
there is none, at the start of a line, the one behind. Text typed over a block does not do that. Played in macros
only; the Delete key of the window was not compared.

**Border spacing** in a border code: `4000` a byte pair for Automatic Spacing (`02 02` on, `02 00` off), `1000` four
values inside, `0800` four values outside, left, right, top and bottom. `BorderInsideSpacing` calls its
parameters bottom, left, right and top, and still fills the places in the order they come.

**Cells.** The packet `61` of a table has the names of cells: size, name, one byte, row, column. So
`PosTableCell ("Calendar.Month")` works.

**The 28 shipped macros** are in [note 10](10-macros-and-preferences.md), with what recording does and what is not known.

**Blocks.** A change of font, size, color, language or border leaves the block as it is, with the new codes in it: text
typed next takes the place of all of it. `SelectParagraph` takes the hard return along, a mark for contents or a
list leaves it out. Sizes are tenths of a point; the size that is there already writes no code.

**What a macro cannot do here.** `AppExecute` starts no program. Since 2027-01-02 dialogs such as `FontDlg` open in the middle of the
macro, which goes on when they are closed; `wp-cli` has no dialogs and says so. `MatchWithFont`, `MatchWithFontSize`
and `MatchWithAttributes` work. `SearchWrap` is off at first as in WP, but holds for one macro only, in WP for the session.

**Exports.** `ExportPdf`, `ExportPostScript` and `Print` lay the document out with the fonts of the program, no
longer with rough widths.

## 7. How to check

- `python3 scripts/test_tools_gui_xvfb.py --display N`: the window, with every dialog of this note.
- `python3 scripts/gate_phase11_unknown.py --only 'definitions|outlines|note_styles|language|_map$'`: live WP
  opens and saves our files without an unknown code.
- `cargo test -p wp-core --test reference_tools --test macro_dialogs --test native_merge`.
