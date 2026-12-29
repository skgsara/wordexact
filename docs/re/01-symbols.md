# Ghidra Symbol Map — `xwp`

Generated headlessly via `analyzeHeadless` and `scripts/ghidra/ExportSymbolMap.java`.
Clean-room metadata summary only (no decompiled proprietary source or binary dumps).

## Program Summary

| Property | Value |
| --- | --- |
| Executable Name | `xwp` |
| Executable Format | Executable and Linking Format (ELF) |
| Language / Arch | `x86:LE:32:default` |
| Compiler Spec | `gcc` |
| Image Base | `0x08048000` |
| Total Functions | 25887 |
| Named Functions | 426 |
| Auto-named (`FUN_*` / `thunk_FUN_*`) | 25461 |
| External Libraries | 3 |
| External Imported Symbols | 209 |
| Entry Point Symbols | 23 |

## Memory Blocks

| Name | Start | End | Size (bytes) | Perms | Initialized |
| --- | --- | --- | ---: | --- | --- |
| `segment_2.1` | `0x08048000` | `0x080480d3` | 212 | `r--` | yes |
| `.interp` | `0x080480d4` | `0x080480e6` | 19 | `r--` | yes |
| `.hash` | `0x080480e8` | `0x080487bb` | 1748 | `r--` | yes |
| `.dynsym` | `0x080487bc` | `0x0804969b` | 3808 | `r--` | yes |
| `.dynstr` | `0x0804969c` | `0x08049df9` | 1886 | `r--` | yes |
| `.rel.bss` | `0x08049dfc` | `0x08049e4b` | 80 | `r--` | yes |
| `.rel.plt` | `0x08049e4c` | `0x0804a4d3` | 1672 | `r--` | yes |
| `.init` | `0x0804a4e0` | `0x0804a4e7` | 8 | `r-x` | yes |
| `.plt` | `0x0804a4e8` | `0x0804b207` | 3360 | `r-x` | yes |
| `.text` | `0x0804b210` | `0x086dbf7b` | 6884716 | `r-x` | yes |
| `.fini` | `0x086dbf80` | `0x086dbf87` | 8 | `r-x` | yes |
| `.rodata` | `0x086dbf88` | `0x0875a42e` | 517287 | `r--` | yes |
| `.data` | `0x0875b430` | `0x087f946f` | 647232 | `rw-` | yes |
| `.ctors` | `0x087f9470` | `0x087f9477` | 8 | `rw-` | yes |
| `.dtors` | `0x087f9478` | `0x087f947f` | 8 | `rw-` | yes |
| `.got` | `0x087f9480` | `0x087f97cf` | 848 | `r--` | yes |
| `.dynamic` | `0x087f97d0` | `0x087f985f` | 144 | `rw-` | yes |
| `.bss` | `0x087f9860` | `0x08838837` | 258008 | `rw-` | yes |
| `EXTERNAL` | `0x08839000` | `0x08839343` | 836 | `rw-` | no |
| `.comment` | `0x.comment::00000000` | `0x.comment::0000be55` | 48726 | `---` | yes |
| `.note` | `0x.note::0000be56` | `0x.note::00017d95` | 48960 | `---` | yes |
| `.shstrtab` | `0x.shstrtab::00000000` | `0x.shstrtab::0000009f` | 160 | `---` | yes |
| `_elfSectionHeaders` | `0x_elfSectionHeaders::00000000` | `0x_elfSectionHeaders::00000347` | 840 | `---` | yes |

## Entry Point / Exported Symbols

| Address | Symbol |
| --- | --- |
| `0x087f97d0` | `_DYNAMIC` |
| `0x087f9480` | `_GLOBAL_OFFSET_TABLE_` |
| `0x0804a4e0` | `_init` |
| `0x086dbf80` | `_fini` |
| `0x087f9864` | `errno` |
| `0x0875b430` | `environ` |
| `0x087f98c0` | `_IO_stderr_` |
| `0x087f9860` | `__bss_start` |
| `0x087f9918` | `__ctype_toupper` |
| `0x087f9b70` | `__ctype_tolower` |
| `0x087f9868` | `_IO_stdout_` |
| `0x087f9920` | `_IO_stdin_` |
| `0x0869e9d0` | `_Xsetlocale` |
| `0x08545068` | `wmemchr` |
| `0x0854509c` | `wmemcmp` |
| `0x085450d0` | `wmemcpy` |
| `0x08545110` | `wmemset` |
| `0x087f9978` | `sys_errlist` |
| `0x087f9914` | `sys_nerr` |
| `0x087f9974` | `__fpu_control` |
| `0x086dbf7c` | `_etext` |
| `0x08838838` | `_end` |
| `0x0804b210` | `entry` |

## Imported External Libraries

### `<EXTERNAL>` (209 symbols)

`__bsd_signal`, `__libc_init`, `__overflow`, `__setfpucw`, `__setjmp`, `__sigjmp_save`, `__strtod_internal`, `__strtol_internal`, `__uflow`, `_exit`, `_fxstat`, `_lxstat`, `_xmknod`, `_xstat`, `accept`, `access`, `acos`, `alarm`, `asin`, `atan`, `atan2`, `atexit`, `atof`, `atoi`, `atol`, `bcopy`, `bind`, `bsearch`, `bzero`, `calloc`, `ceil`, `chdir`, `chmod`, `chown`, `clearerr`, `close`, `closedir`, `connect`, `cos`, `creat`

_...and 169 more._

### `libc.so.5` (0 symbols)

### `libm.so.5` (0 symbols)

## Named Functions by Domain Keyword

### Document / `.wpd` / File I/O (30 matches)

| Address | Name | Size (bytes) | Calling Conv |
| --- | --- | ---: | --- |
| `0x0804a568` | `writev` | 6 | unknown |
| `0x0804a788` | `readlink` | 6 | unknown |
| `0x0804a898` | `readdir` | 6 | unknown |
| `0x0804a968` | `__sigjmp_save` | 6 | unknown |
| `0x0804aa48` | `write` | 6 | unknown |
| `0x0804aab8` | `readv` | 6 | unknown |
| `0x0804abc8` | `read` | 6 | unknown |
| `0x0804ac98` | `fdopen` | 6 | unknown |
| `0x0804ad38` | `fread` | 6 | unknown |
| `0x0804ad88` | `fopen` | 6 | unknown |
| `0x0804ae38` | `opendir` | 6 | unknown |
| `0x0804afe8` | `fwrite` | 6 | unknown |
| `0x0804b038` | `freopen` | 6 | unknown |
| `0x0804b088` | `fileno` | 6 | unknown |
| `0x0804b0d8` | `open` | 6 | unknown |
| `0x08839068` | `readlink` | 1 | unknown |
| `0x088390bc` | `fopen` | 1 | unknown |
| `0x088390e4` | `open` | 1 | unknown |
| `0x088390ec` | `fdopen` | 1 | unknown |
| `0x0883913c` | `write` | 1 | unknown |
| `0x08839148` | `read` | 1 | unknown |
| `0x08839154` | `fileno` | 1 | unknown |
| `0x08839168` | `writev` | 1 | unknown |
| `0x0883918c` | `fread` | 1 | unknown |
| `0x088391a4` | `fwrite` | 1 | unknown |
| `0x088391d4` | `freopen` | 1 | unknown |
| `0x08839258` | `__sigjmp_save` | 1 | unknown |
| `0x088392c8` | `opendir` | 1 | unknown |
| `0x088392cc` | `readdir` | 1 | unknown |
| `0x088392d0` | `readv` | 1 | unknown |

### Reveal Codes / Token Stream (0 matches)

_No named function matches (binary may be stripped or rely on shared libraries)._

### Fonts / Metrics / Glyphs (0 matches)

_No named function matches (binary may be stripped or rely on shared libraries)._

### Layout / Pagination / WPU (0 matches)

_No named function matches (binary may be stripped or rely on shared libraries)._

### Printing / PostScript (8 matches)

| Address | Name | Size (bytes) | Calling Conv |
| --- | --- | ---: | --- |
| `0x0804a588` | `printf` | 6 | unknown |
| `0x0804a638` | `snprintf` | 6 | unknown |
| `0x0804aa68` | `fprintf` | 6 | unknown |
| `0x0804af58` | `sprintf` | 6 | unknown |
| `0x08839044` | `fprintf` | 1 | unknown |
| `0x0883905c` | `sprintf` | 1 | unknown |
| `0x088390fc` | `printf` | 1 | unknown |
| `0x0883911c` | `snprintf` | 1 | unknown |

### UI / Motif / Xt / X11 (2 matches)

| Address | Name | Size (bytes) | Calling Conv |
| --- | --- | ---: | --- |
| `0x0804a5d8` | `_xmknod` | 6 | unknown |
| `0x0883929c` | `_xmknod` | 1 | unknown |

## Top 50 Largest Functions

| Rank | Address | Name | Size (bytes) | Params | Calling Conv |
| ---: | --- | --- | ---: | ---: | --- |
| 1 | `0x0808ef80` | `FUN_0808ef80` | 28211 | 0 | unknown |
| 2 | `0x08400b84` | `FUN_08400b84` | 18349 | 0 | unknown |
| 3 | `0x08337f6c` | `FUN_08337f6c` | 13641 | 0 | unknown |
| 4 | `0x083ed724` | `FUN_083ed724` | 11624 | 0 | unknown |
| 5 | `0x080dba8c` | `FUN_080dba8c` | 10310 | 0 | unknown |
| 6 | `0x080e4a00` | `FUN_080e4a00` | 10053 | 0 | unknown |
| 7 | `0x08189e44` | `FUN_08189e44` | 9392 | 0 | unknown |
| 8 | `0x081c841c` | `FUN_081c841c` | 9089 | 0 | unknown |
| 9 | `0x08151a68` | `FUN_08151a68` | 8945 | 0 | unknown |
| 10 | `0x08586638` | `FUN_08586638` | 8727 | 0 | unknown |
| 11 | `0x08130de4` | `FUN_08130de4` | 8429 | 0 | unknown |
| 12 | `0x084880d4` | `FUN_084880d4` | 8309 | 0 | unknown |
| 13 | `0x086c2070` | `FUN_086c2070` | 8136 | 0 | unknown |
| 14 | `0x0805db18` | `FUN_0805db18` | 7974 | 0 | unknown |
| 15 | `0x0844d418` | `FUN_0844d418` | 7788 | 0 | unknown |
| 16 | `0x080c82a4` | `FUN_080c82a4` | 7734 | 0 | unknown |
| 17 | `0x084129e8` | `FUN_084129e8` | 7672 | 0 | unknown |
| 18 | `0x082cf274` | `FUN_082cf274` | 7019 | 0 | unknown |
| 19 | `0x0805fe44` | `FUN_0805fe44` | 6983 | 0 | unknown |
| 20 | `0x086bff60` | `FUN_086bff60` | 6599 | 0 | unknown |
| 21 | `0x0833befc` | `FUN_0833befc` | 6590 | 0 | unknown |
| 22 | `0x082e1924` | `FUN_082e1924` | 6559 | 0 | unknown |
| 23 | `0x081f7bec` | `FUN_081f7bec` | 6408 | 0 | unknown |
| 24 | `0x0819007c` | `FUN_0819007c` | 6275 | 0 | unknown |
| 25 | `0x084f89c4` | `FUN_084f89c4` | 6198 | 0 | unknown |
| 26 | `0x0817ba5c` | `FUN_0817ba5c` | 6075 | 0 | unknown |
| 27 | `0x08076f74` | `FUN_08076f74` | 5956 | 0 | unknown |
| 28 | `0x0816f858` | `FUN_0816f858` | 5942 | 0 | unknown |
| 29 | `0x0807c16c` | `FUN_0807c16c` | 5941 | 0 | unknown |
| 30 | `0x0807279c` | `FUN_0807279c` | 5939 | 0 | unknown |
| 31 | `0x08551320` | `FUN_08551320` | 5734 | 0 | unknown |
| 32 | `0x08324438` | `FUN_08324438` | 5502 | 0 | unknown |
| 33 | `0x08111ac8` | `FUN_08111ac8` | 5486 | 0 | unknown |
| 34 | `0x0812238c` | `FUN_0812238c` | 5339 | 0 | unknown |
| 35 | `0x0849a528` | `FUN_0849a528` | 5228 | 0 | unknown |
| 36 | `0x08218110` | `FUN_08218110` | 5213 | 0 | unknown |
| 37 | `0x080ae018` | `FUN_080ae018` | 5196 | 0 | unknown |
| 38 | `0x0831a108` | `FUN_0831a108` | 5113 | 0 | unknown |
| 39 | `0x081ee19c` | `FUN_081ee19c` | 5112 | 0 | unknown |
| 40 | `0x082a1d10` | `FUN_082a1d10` | 5101 | 0 | unknown |
| 41 | `0x08455afc` | `FUN_08455afc` | 5059 | 0 | unknown |
| 42 | `0x08185538` | `FUN_08185538` | 5035 | 0 | unknown |
| 43 | `0x08142d24` | `FUN_08142d24` | 5031 | 0 | unknown |
| 44 | `0x081c58f4` | `FUN_081c58f4` | 5023 | 0 | unknown |
| 45 | `0x0831ee34` | `FUN_0831ee34` | 5021 | 0 | unknown |
| 46 | `0x0851bdc4` | `FUN_0851bdc4` | 4989 | 0 | unknown |
| 47 | `0x080d71a8` | `FUN_080d71a8` | 4948 | 0 | unknown |
| 48 | `0x081a2234` | `FUN_081a2234` | 4911 | 0 | unknown |
| 49 | `0x0810c680` | `FUN_0810c680` | 4887 | 0 | unknown |
| 50 | `0x080e2628` | `FUN_080e2628` | 4874 | 0 | unknown |

