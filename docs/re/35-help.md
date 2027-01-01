# The Help menu

What WP 8.1 for Linux does with each command of its Help menu, and what wordexact does. Looked at
on 2027-01-01 in the live program (`xwp` in Docker against `Xvfb`, 1280x960, no window manager).
Nothing of Corel's help text is used: the pages in `docs/user/` are our own. Names of menus,
dialogs, buttons and macro commands are the same as WP's where they name the same thing.

## What WP does

| Command | In WP |
|---|---|
| Contents... (F1) | starts a second program (`hyperhelp`) with a window of 500x600 in the upper right corner of the screen: menus File, Edit, Bookmark, Help; buttons Contents, Search, History, Back, Print, Close; the title of the page; the text with green underlined links |
| Search for Help on... | the same window with a small window "Search" over it: the list Keywords, the field Search for, and the buttons Go To (grey until a word is chosen), Find Topics and Cancel |
| PerfectExpert | a panel of 220x510 without a menu, over the left side of the document. The command again closes it. See below |
| Macros... | the help window with the macro manual; it has two more buttons, `<<Browse` and `Browse>>` |
| Online Help | a submenu: WP Online Manual... (grey in the capture), WWW WP Manual..., WWW WP Knowledge Base..., WWW WP Support.... The first time one is chosen the dialog Browser Preferences... asks for the browser |
| About Corel WordPerfect... | a dialog |

F1 in the Font dialog opened the page about the font in the help window while the dialog stayed
open. The Help buttons of the dialogs are in the captures of [note 34](34-wp-dialogs.md).

## PerfectExpert

A house at the top goes to the first page, a cross closes the panel. Under the buttons stand a tip
and a question mark, which opens the help. A triangle on a button means a list. Every list was
opened, but of the entries only Center was chosen. Buttons marked (*) were read and not pressed.

| Page | Buttons in WP (list entries in parentheses) |
|---|---|
| WordPerfect (first page) | Start (Blank Document, New Window, Open Window), Write a Draft, Set Up the Document, Typing, Formatting, Add Visual Elements, Edit and Proofread, Finish: each opens the page of that name |
| Write a Draft | Create an Outline: turns the paragraph into an outline item and goes to the page Outlining |
| Outlining | Move this List Item (In, Out), Change Outline Style (Change Outline to Headings, Change to a Different Outline Style), Save the Outline (*), Turn Outline Off (*) |
| Set Up the Document | Change Page Size (Envelopes, Labels, Other...), Change Margins (*), Change Document Font (*), Change Justification (Left, Center, Right, Full), Add Page Numbers (*), Add Headers and Footers (*), Guidelines (On, Off), Zoom View (Page Width, Full Page, Other...) |
| Typing | Change Font (*), Insert a Document (*), Change Tab Settings (*), Insert Symbols (*), Add Headings (the Style List), Add Bullet/Number List (Bullets & Numbers), Insert a Foot/Endnote (Footnote, Endnote), Mark Text (Cross-Reference, Table of Contents, List, Index, Table of Authorities) |
| Format | Add a Table (*), Make Columns (*), Change Margins (*), Add Bullet/Number List (Bullets & Numbers), Change Line Spacing (*), Make It Fit (*), Guidelines (On, Off) |
| Visual Elements | Add Graphics (Insert Image), Create Watermarks (*), Add Shapes & Lines (Draw Line, Horizontal Line, Vertical Line, Custom Line, PolyLine, Polygon, Rectangle, Rounded Rectangle, Circle, Ellipse, Arrow), Add Charts (Data Chart, Equation), Add Decorative Text (Add a Drop Cap, Add Reversed Text), Add Borders & Fills (Page, Paragraph, Column), Add Sound Clips (Sound Clips) |
| Editing & Proofreading | Keep Text Together (*), Make It Fit (*), Word Count (*), Endnotes to Footnotes, Footnotes to Endnotes (both play a macro), Proofread (Find & Replace, Check Spelling, Check Grammar), Collaborate |
| Finish | Save (*), Update References (generates), Save as New File (*), Print (Entire Document, This Page, Other...), Publish (nothing was seen to happen), Collaborate |
| Collaborate | Add a Comment (*), Compare Documents (*), Save in Another Format (*), Email this Document (*), Fill Document Summary (*) |

The page Set Up the Document says that its buttons put codes at the beginning of the document.
With the cursor at the end of the second paragraph, Change Justification > Center put its code at
the start of that paragraph, and the cursor stayed where it was.

## What wordexact does

- **Pages** (`docs/user/*.md`, 18 files) are built into the program and read on GitHub as well.
  One page for each menu, and pages for first steps, tasks, Reveal Codes, keys, macros, macro
  commands, files, the command line and what is missing. The comment `<!-- index: ... -->` under a
  heading gives the words of the index; they include the titles of the dialogs the part is about.
- **The help window** (`crates/wp-gui/src/help.rs`) is in the upper right corner as in WP, with
  Contents, Search, History, Back and Close. It has no menus, no Print and no bookmarks. The
  document can be edited while it is open.
- **Search** is WP's window. Typing goes to the first word that starts so; Find Topics lists the
  parts of the pages that hold all the words typed.
- **F1 in a dialog** and the **Help buttons** open the part that has the
  dialog's title in its index, and the contents if there is none. The help window then has to be
  closed before the dialog goes on, because FLTK keeps the mouse for one window at a time; in WP
  both can be used.
- **PerfectExpert** (`expert.rs`) has WP's pages and WP's order. Left out, because wordexact has
  no such command: New Window, Turn Outline Off, Change Outline to Headings, Change Document Font,
  Page Width, the nine shapes, drop cap and reversed text, page and column borders, sound clips,
  the two note conversions, Check Grammar, Publish and Email. Guidelines switches on and off with
  one button. Print opens the Print dialog. The tips are ours. The panel opens beside the
  program's window if there is room, else over its left side.
- **Online Help...** asks, and then opens https://github.com/skgsara/wordexact in the browser of the
  desktop (`xdg-open`, or the system's own way on Windows and the Mac).

## Checked

- `cargo test -p wp-gui help expert`: every link leads to a page and a heading; **every menu
  command has a line in the page of its menu** (a new command needs one: `**Submenu > Command...**`);
  the macro page lists only commands the interpreter knows, and its example gives three lines.
- `scripts/test_help_xvfb.py`: links, Back, typing beside the window, Search, F1 in five dialogs, a
  Help button, PerfectExpert with a list and a dialog, that no browser starts without a yes, and the
  end of the program with these windows open.
- Not checked: Online Help with a real browser; the help window with a screen reader.

## Found on the way

- `For (i; 1; i <= 3; i + 1)` ran once, because the macro engine took the condition for an end
  value. WP's own macros use this form.
- The loops were then played in live WP 8.1 (`xwp -macro`, two dozen loops; what they typed was read
  from the saved file). wordexact now types the same text (`crates/wp-core/tests/macro_for.rs`):

  | In WP 8.1 | wordexact before |
  |---|---|
  | The condition of `For` may be anything that is true or false: `(i <= 3) And (i <> 3)`, `Not (i > 2)`, a variable | the loop ended at once, or after one turn |
  | After `ForNext (i; 1; 3)` the variable is 4 | 3 |
  | The body may change the variable, the end and the step of `ForNext`; each turn works them out anew | changes were ignored |
  | `ForNext (i; 5; 1)` without a step counts down; `(i; 3; 3)` runs once and leaves 2 | no turn |
  | A step in the wrong direction: no turn, and the variable has the start value | the variable was not set |
  | `Next` goes on with the following turn | it was skipped as an unknown command |
  | `NumStr (x; n)` writes n decimals, 6 if n is missing; a whole number has none | the second value was ignored |
  | `StrNum ("5") + 1` is 6 | 51 |

  `For (i; 1; 3; 1)`, with a number where the condition belongs, never ends in WP. wordexact still counts
  to 3 there.
- `DateString` and `TimeString` are functions of wordexact only: WP's compiler stops at `DateString ()`. They gave
  a fixed date and now give the present one.
- `fltk::app::add_handler` in fltk-rs 1.5.24 passes FLTK a function with the wrong return type, so
  that every unused key counts as taken (Escape closed no dialog any more). `help.rs` calls cfltk's
  function directly.
- F1 in the help's own Search window put a new help window in the place of the one whose button had
  opened Search, and the topic chosen afterwards was not shown. The key does nothing there now.
