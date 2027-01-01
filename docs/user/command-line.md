# Command line
<!-- index: command line; options; batch conversion -->

## Options of the program
<!-- index: start options -->

`wordexact letter.wpd memo.wpd` opens two documents. `wordexact --help` lists the options, such as `--macro file.wcm` to play a macro after the start and `--no-reveal-codes` to start without the codes.

## Without a window
<!-- index: convert many files; wordexact-cli; PDF, from the command line -->

`wordexact-cli` works on documents without opening a window:

- `wordexact-cli convert --in letter.wpd --out letter.rtf`
- `wordexact-cli export-pdf --wpd letter.wpd --out letter.pdf`
- `wordexact-cli print --help`
- `wordexact-cli mail-merge --form form.wpd --data names.csv --out letters.wpd`
- `wordexact-cli compare --original old.wpd --revised new.wpd --out marked.wpd`

`wordexact-cli --help` lists all commands. The names of the programs are `wp-gui` and `wp-cli` if you built them yourself.
