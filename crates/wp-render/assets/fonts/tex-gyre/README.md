# Bundled fallback fonts: TeX Gyre Termes, Heros and Cursor

wordexact embeds these twelve Type 1 faces in its binaries so that text stays
readable on a machine with no Type 1 fonts. They are used only when no paired
`.pfb`/`.afm` font is found in the configured or default font directories (see
`crates/wp-render/src/bundled_fonts.rs`). None of them comes from Corel.

| Files    | Family          | Used for                               |
|----------|-----------------|----------------------------------------|
| `qtm*`   | TeX Gyre Termes | serif (Times metrics)                  |
| `qhv*`   | TeX Gyre Heros  | sans, Reveal Codes (Helvetica metrics) |
| `qcr*`   | TeX Gyre Cursor | monospaced (Courier metrics)           |

Suffixes: `r` regular, `ri` italic, `b` bold, `bi` bold italic.

## Licence

Copyright 2006-2009 for TeX Gyre extensions by B. Jackowski and J.M. Nowacki
(on behalf of TeX Users Groups). Vietnamese characters were added by
Han The Thanh. Based on the URW Nimbus fonts, which URW++ also released under
the GUST Font License (see the TeX Gyre READMEs on CTAN).

The fonts are under the GUST Font License (`GUST-FONT-LICENSE.txt`), an
instance of the LaTeX Project Public License 1.3c or later (`LPPL-1.3c.txt`).
They are not covered by wordexact's own MIT OR Apache-2.0 licence. The authors
give no support for this subset; report wordexact problems to wordexact.

## Changes from the original work

Distributing part of an LPPL work counts as modifying it, so for clause 6:

- Only the Type 1 outlines (`.pfb`) and metrics (`.afm`) of these twelve faces
  are included. All other files in the `MANIFEST-*.txt` lists are left out.
- The `.pfb` files are unchanged. Each `.afm` file is unchanged apart from being
  stored gzip-compressed (`gzip -9n`); it decompresses to the original bytes.
- `LPPL-1.3c.txt` is `lppl.txt` from the LaTeX base distribution, renamed.

The complete, unmodified work is at <https://ctan.org/pkg/tex-gyre>
(<https://mirrors.ctan.org/fonts/tex-gyre.zip>) and
<http://www.gust.org.pl/projects/e-foundry/tex-gyre>.

## Provenance

Taken from the Debian/Ubuntu package `tex-gyre` 20180621-6 and compared on
2026-12-30 with the CTAN archive above: all 24 files were byte-identical.
SHA-256 of the original files (the `.afm` hashes are of the decompressed data;
`bundled_fonts.rs` tests check them all):

```
4b8bce94bf51f6ae44bed92bb220c6efaf247c9090765e7f6c6396683110dd36  qtmr.pfb
27453772fec4bfcd55987bbbb4efb2c4f08745fa26797d9a89f2d1ba236ff7ac  qtmr.afm
45b401e4dcdbe0a77313217e0d1f617a36326149a6c7c296e9a308d0d402d260  qtmri.pfb
d5202f5efe990c5e0091bcfba4bdc38df6df5d6ac0ff27ff8ad0634ac5108447  qtmri.afm
b138931e97810011eab262a551a46d001439628a571d0f3698e16cc9d897e913  qtmb.pfb
c19137d3cb85800dd37a9c350fe6a5af66809a04f06217ec6f7feb43dc6eb544  qtmb.afm
3d392976f955af339a63e49301d95a7729711a68be961ba56df76fe7ff165cb8  qtmbi.pfb
48c50688cf452db4e71302bb65c6a1d5dc84524d901de1144dd7056f9a742ee0  qtmbi.afm
df26dfd6987c9b6a1df471179bc8db08c90acf7d515045c8bd23e0980d2ab9a3  qhvr.pfb
5b1eaa44977c787f7c581d462af4465077b8f251611b063b5702504cb7105195  qhvr.afm
9f1f03e46ca8b1d2cd8b0b5c3ccb2122edd8d9b4b3cced0f45d14d919aad3894  qhvri.pfb
e63465db007b8738725fb62ae91c9e203bf648ebb7a69b5cf673273ad7dcf12a  qhvri.afm
e8d7275b00201004f15a5e8303ea755504cad55a7d12cfe23dc9f3753c6c2ced  qhvb.pfb
90498aa052b2d251d7ab6f541491a580aefc10f48f0a2c5b065e84acf887e70e  qhvb.afm
70b8979840ef8af37c8c20cc9ed4982239907be9df268ea1cd66f5a7648d5349  qhvbi.pfb
e452dbdbac67a0662cd9cbea38dcf6acfb6914aef3b0acf9d8fc13fc0f625d1b  qhvbi.afm
ce1a0610a066ed148b175709cda501eca01968f8a2a7cccd2136372b6df65df8  qcrr.pfb
138372ae96586e351333b618e0495145a36e9a684efc4283ccdf906aec3db8a7  qcrr.afm
6760c890aa5f6f9b18b0044854bbd2eb3c96058dcd33f439b7cc85e5c5150601  qcrri.pfb
492a25ebd1ed1e8ce0219925e0113dc7cf6923235c87e9f6afdf67317d126358  qcrri.afm
fbf67da3a707b9e1581c638d723a0703ccbc8e4dc6e8d18773582c16a0de0179  qcrb.pfb
fd5e01e233765b59fb16631fc29f326af08b7b87e4a2fd92c527e6882a630e43  qcrb.afm
294ee49abe46d90def4bfc01850be6959b117c868354798866d5d27c50ba7c0d  qcrbi.pfb
d2bbad9bfaf46b1fb33358629ccb090aebcb5890507be6bc7c47ae242deb8550  qcrbi.afm
```
