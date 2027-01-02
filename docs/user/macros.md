# Macros
<!-- index: macros; PerfectScript; Play Macro; Record Macro -->

A macro is a list of commands that the program carries out for you. wordexact plays macros written in PerfectScript, WordPerfect's macro language, from `.wcm` files and from plain text files.

## Record and play
<!-- index: record a macro; play a macro -->

1. Press Ctrl+F10 and give the macro a name.
2. Do what it shall do: type, move with the keys, format. Clicks into the text do nothing meanwhile, because a macro could not repeat them.
3. Press Ctrl+F10 again.

Tables, notes, headers, boxes, pictures, equations and charts are written down too. Shapes you draw are not: the macro gets a remark in their place, because the macro language has no command for them.

Press Alt+F10 and choose the file to play it. Ctrl+Z takes back what it did.

## Write a macro
<!-- index: macro language; variables; loops; conditions -->

Choose Tools > Macro > Edit..., give a name, type the commands, and press Save & Compile. That tells you about mistakes. An example:

```
Application (WordPerfect; "WordPerfect"; Default!; "US")
// Number three lines.
For (i; 1; i <= 3; i + 1)
  Type (Text: "Line " + NumStr (i))
  HardReturn ()
EndFor
```

- A command has a name and, in parentheses, its values, separated by semicolons. A value can be given by its name: `Font (Name: "Courier"; Size: 10)`.
- `:=` gives a variable a value: `name := "Smith"`.
- Words that end in `!` are fixed choices: `Justification (Center!)`.
- Names that begin with `?` ask the program something: `?Page` is the page the cursor is on.
- `//` starts a remark.

## Control
<!-- index: If; For; ForNext; While; Repeat; Next; Break; Switch; Call; Label; macro, stop -->

- `If (...) ... Else ... EndIf`
- `For (variable; start; condition; step) ... EndFor`, `ForNext (variable; start; end; step) ... EndFor`, and `ForEach (variable; {list}) ... EndFor`
- `Next` goes on with the following turn of a loop, `Break` leaves the loop.
- `While (...) ... EndWhile`, and `Repeat ... Until (...)`
- `Switch (value) CaseOf 1: ... CaseOf 2: ... Default: ... EndSwitch`
- `Label (Name@) ... Return`, with `Call (Name@)` and `Go (Name@)`
- `Quit` ends the macro.
- `Run ("name")` plays another macro and goes on behind it; `Chain ("name")` plays one when this macro has ended.

## Commands that are not known
<!-- index: unknown commands -->

WordPerfect has many more commands than wordexact. A macro that uses one of those still runs: the command is skipped, and a message names it at the end. The [macro commands](macro-commands.md) wordexact knows are on a page of their own.
