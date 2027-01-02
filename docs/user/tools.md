# Tools menu
<!-- index: Tools menu -->

## Spelling and words
<!-- index: Spell Checker; spelling; dictionary; Thesaurus; synonyms; QuickCorrect; QuickBullets; smart quotes; Spell-As-You-Go; Line Hyphenation; hyphenation; Language; Document Character Map -->

- **Spell Check...** goes through the document and stops at every word it does not know (Ctrl+F1). Add keeps a word, Skip All passes it. Load Dict... adds a word list or a Hunspell dictionary.
- **Thesaurus...** shows words of similar and opposite meaning (Alt+F1).
- **Grammatik...** checks grammar, punctuation and style in English (Alt+Shift+F1). See [Grammatik](tools.md#grammatik).
- **QuickCorrect...** corrects usual slips while you type, and expands abbreviations of your own. Its pages also switch curly quotation marks, capitals at the start of a sentence, links from addresses, and what the line below tells. Under QuickLinks you can give a word an address: `@` and the word become a link. **Exceptions...** lists abbreviations; after one of these the next word gets no capital.
  Type `*` or `1.` and press Tab to begin a list; Return makes the next item and Backspace ends the list. `----` and Return draws a line, `--` becomes a dash, and `1st` gets raised letters.
- **Proofread > Spell-As-You-Go** puts a red line under unknown words while you type. **Proofread > Grammar-As-You-Go** also puts a blue line under mistakes in grammar. Click on a mark with the right button for suggestions. **Proofread > Off** ends both. They are on until you switch them off.
- **Proofread > Prompt-As-You-Go** shows other words for the one at the cursor in a field on the property bar: corrections in red and blue, or words of a similar meaning in black. Choose one and it takes the place of the word.
- **Language > Settings...** says in which language the text from here on, or the selected text, is written. Spelling, grammar and hyphenation are for English. For other languages wordexact checks the spelling when a free word list of the hunspell kind is installed, and otherwise checks nothing there. You can also switch the writing tools off for a part of the text.
- **Language > Hyphenation...** divides words at the ends of lines.
- **Language > Character Mapping...** makes files with much Greek or Cyrillic text smaller. The text stays the same.

The built-in word list is American English.

## Macro
<!-- index: Macro Toolbar; Macro Command Inserter; macro, play; macro, record; macro, edit; Play Macro; Record Macro; Edit Macro -->

- **Macro > Play...** asks for the name of a macro and plays it (Alt+F10). A name alone means a file of the macro folder (File > Preferences > Files); `.wcm` need not be typed.
- **Macro > Record...** writes down what you do until you choose it again (Ctrl+F10). **Macro > Pause** interrupts the recording.
- **Macro > Edit...** opens the text of a macro in a window of its own. A name that does not exist begins a new macro.
- **Macro > Macro Toolbar** shows the bar for macros: Play, Command Inserter, Save & Compile and Save As. It is there by itself in the window of a macro. Play works in the document you used before. The Command Inserter lists the commands with their parameters.

See [Macros](macros.md).

## Grammatik
<!-- index: Grammatik; grammar; writing style; Prompt-As-You-Go; Grammar-As-You-Go -->

Grammatik goes through the document and stops at each problem. It names the kind of problem, says what is wrong, and offers what could stand there.

- **Replace** puts the chosen offer into the text. **Undo** takes the last replacement back.
- **Skip** goes to the next problem. **Next Sentence** leaves out the rest of the sentence.
- Clear the box beside **Rule Class** to hide this kind of problem until you close the dialog.
- **Check** chooses what is checked: the sentence, the paragraph, the document, the rest of it, or the selected text.
- **Options > Writing Style...** chooses a style and how formal the text is. **Edit...** switches single kinds of rules on and off.

The rules are wordexact's own. They look at articles, verbs that do not fit their subject, wrong verb forms, words that sound alike, doubled words, commas and brackets, and wordy or worn expressions. Some look at the whole sentence: two sentences joined by a comma, sentences without a main verb, very long chains, and a change of tense. These know only common words, so many mistakes stay unmarked, and now and then a right sentence is marked.

## Address Book
<!-- index: Address Book; addresses; vCard; CSV; contacts -->

**Address Book...** keeps names and addresses.

- **New...**, **Edit...** and **Delete** change the entries. A double click on an entry opens it.
- Type into **Find** to see only the entries that have these words. **Group** shows one group. The **Groups** button makes groups and puts the chosen entries into them.
- **Import...** takes entries from a vCard file (`.vcf`) or from a CSV file whose first line names the fields. **Export...** writes the chosen entries, or all that are listed, as a vCard or, with the ending `.csv`, as a table.
- **Insert** puts the addresses of the chosen entries into the text.

The dialogs of Envelope and Labels have a button for the address book. In Perform Merge choose **Address Book** as the data file; the fields have the names of the dialog, and `Address` is the whole address.

The book is the file `addresses.json` beside your preferences (the folder `.wprc` in your home folder). Only you can read it. It is not encrypted.

## Merge
<!-- index: Merge; mail merge; form letter; data file; labels, print addresses on -->

**Merge...** joins a letter with a list of addresses (Shift+F9). The dialog has three steps.

1. **Data...** makes the list. Name the fields, such as `Name` and `City`, and press Add after each. Quick Data Entry then asks for one record after another. With **Place Records in a Table** the list becomes a table.
2. **Form...** makes the document in the window, or a new one, the letter. Say which data file goes with it.
3. **Merge...** joins both. The result is a new document with one letter for every record. It can also go into the current document, a file or the printer.

The data file can also be a table with the field names in its first row, or a text file with commas or tabs between the fields.

A form file and a data file have a bar above the text:

- **Insert Field...** lists the fields of the data file and puts the chosen one into the letter.
- **Date** and **Keyboard...** put in the day of the merge, and a question that is asked for each record.
- **Merge Codes...** lists all merge commands, such as IF, ELSE and ENDIF, which decide what goes into a letter. **End Field** and **End Record** end a field and a record in a data file.
- **Quick Entry...** shows the records one at a time, to change, add, delete and find them.
- **Go to Data** and **Go to Form** show the other file.
- **Options** sorts the records, shows the codes, shows them as marks or hides them, and removes the bar.

In **Perform Merge**, **Options...** sets the page breaks, the copies of each record, and what happens to a line whose field is empty. **Select Records...** takes some of the records: those that meet conditions, those with certain numbers, or those you mark. **Envelopes...** writes an envelope for each record after the letters.

A form can play macros and print. wordexact asks before it does either. Files that a form names are looked for only in the folder of the form.

## Sort
<!-- index: Sort Document; sort -->

**Sort...** puts lines, paragraphs, records or the rows of a table in order, by up to several keys (Alt+F9).

## Outline
<!-- index: Outline Define; Edit Outline Definition; Copy Outline Definition; outline, levels; outline, own numbers; Outline Define Setup; personal library -->

- **Define Outline...** starts a numbered outline at the cursor. Choose the kind of numbers; Start New Outline begins at 1 again.
  - Create... makes a kind of your own. Choose a level, then type its number as it looks for the first item: `1`, `a`, `A`, `i`, `I` and `0` (two digits) stand for the number, all else is printed as typed, such as `(a)` or `1.1`.
  - Numbers and Styles gives every item an indented style: Enter makes the next item, Tab at its start moves it one level down. Numbers Only puts just the number. Under Associated Style a level can have a heading or a paragraph style of the document instead.
  - Edit... changes a kind, and the numbers in the text with it. Options copies, deletes, retrieves from another document or saves. Reset gives a changed kind of wordexact's own its first state. Setup... chooses which kinds are listed and whether new ones go into your personal library, which every document can use.
- **Outline Promote** and **Outline Demote** move the item one level up or down.
- The bar **Outline Tools** (View > Toolbars) moves an item with all below it up or down, hides and shows what is below an item, the text between the items, or all but the first levels. Hidden items are kept in the file, and WordPerfect shows them again too.

## Highlight
<!-- index: Highlight Color; highlight -->

- **Highlight > On** colors the selected text as with a marker pen, **Highlight > Remove** takes that away.
- **Highlight > Color...** chooses the color.
- **Highlight > Print/Show** shows and prints the color, or leaves it out.

## Links and bookmarks
<!-- index: Hyperlink; hyperlink; web address; Bookmark; bookmark; QuickMark; Create Hypertext Link -->

- **Hyperlink...** makes the selected text a link to a web address, a document, a bookmark or a macro. A click follows it; with *Activate hyperlinks* off, Ctrl and a click does. A macro is played only after a question.
- **Bookmark...** gives a place or a piece of text a name to go to.
- **Set QuickMark** marks this place (Shift+Ctrl+Q), and **Find QuickMark** comes back to it (Ctrl+Q).

## Reference
<!-- index: Reference; list; index; cross-reference; table of contents; table of authorities; Generate; Define List; Define Index; Define Table of Contents; Define Table of Authorities; Create List; Edit List; Create Table of Authorities; Edit Table of Authorities; Generate Options; Create Full Form; Edit Full Form; Counter; Page Number Format; List Style; Index Styles; Table of Contents Styles; concordance; captions, list of -->

Each of these commands shows a bar above the page. Mark the places with it first, then put the list where it belongs with Define..., and write it with Generate....

- **Reference > Table of Contents**: select a heading and press Mark 1 to Mark 5 for its level.
- **Reference > List**: type the name of the list, select the text, press Mark. In Define..., Create... makes a list. Auto Reference Box Captions lists the captions of all figures (or other boxes) without any marks.
- **Reference > Index**: type a heading, or select the word, and press Mark. In Define... you can name a concordance: a document with one word or phrase in each paragraph. All its words go into the index by themselves, and words that only begin alike do not. An index mark beside a word in the concordance gives it another heading.
- **Reference > Cross-Reference**: give a place a name with Mark Target, and refer to it elsewhere with Mark Reference. The button Reference says what is shown: the page, the number of a note, a caption or an item.
- **Reference > Table of Authorities**: select an authority where it is named in full and press Create Full Form.... Mark later places with its short form. Every section has a name and a table of its own.
- **Reference > Generate...** writes all tables, lists and references (Ctrl+F9). Do it again when the text has changed. Subdocuments are read for it. Under Options..., Build Hypertext Links makes every page number a link to its place, and Save Subdocuments leaves the subdocuments expanded, so that condensing saves what was written in them.

Page Numbering... in the dialogs gives the numbers a form of their own, such as `Page [Pg #]`.
