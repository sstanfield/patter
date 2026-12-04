# Fonts to try

Popular open-licensed fonts for terminals, the Regular and Bold faces of
each, unmodified, each with its licence beside it. They are here so that
anyone can try patter with them without installing anything, and so that
the ligature tests (`crates/patter-font/tests/ligatures.rs`, D-149) have
real fonts to check against. patter does not ship them in its bundle.

To use one, name its files in `patter.conf` (paths may start with `~/`),
then reload (`pkill -USR1 patter`, or the menu):

```toml
font = "/path/to/patter/fonts/FiraCode/FiraCode-Regular.ttf"
bold_font = "/path/to/patter/fonts/FiraCode/FiraCode-Bold.ttf"
font_ligatures = true
```

Italic is synthesized (slanted) unless you give `italic_font`; none is
included, to keep the folder small. To have one for every program, copy its
files to `~/Library/Fonts` (macOS) or `~/.local/share/fonts` (Linux) and
name it by family (`font = "Fira Code"`).

| Folder | Family | Version | Ligatures | Licence | From |
|---|---|---|---|---|---|
| `FiraCode` | Fira Code | 6.2 | yes (`calt`) | SIL OFL 1.1 (`OFL.txt`) | https://github.com/tonsky/FiraCode/releases/tag/6.2 |
| `JetBrainsMono` | JetBrains Mono | 2.304 | yes (`calt`) | SIL OFL 1.1 (`OFL.txt`) | https://github.com/JetBrains/JetBrainsMono/releases/tag/v2.304 |
| `CascadiaCode` | Cascadia Code | 2407.24 | yes (`calt`) | SIL OFL 1.1, Reserved Font Name "Cascadia Code" (`LICENSE.txt`) | https://github.com/microsoft/cascadia-code/releases/tag/v2407.24 (`ttf/static`) |
| `VictorMono` | Victor Mono | 1.5.6 | yes (`calt`) | SIL OFL 1.1 (`LICENSE.txt`) | https://github.com/rubjo/victor-mono/tree/v1.5.6/public (`VictorMonoAll.zip`, `TTF`) |
| `MonaspaceNeon` | Monaspace Neon | 1.400 | yes (`calt`, `liga`; also "texture healing": letters a little wider or narrower by their neighbours) | SIL OFL 1.1, Reserved Font Name "Monaspace" (`LICENSE.txt`) | https://github.com/githubnext/monaspace/releases/tag/v1.400 (`monaspace-static`, CFF outlines) |
| `Hack` | Hack | 3.003 | no | MIT, and the Bitstream Vera licence it derives from (`LICENSE.md`) | https://github.com/source-foundry/Hack/releases/tag/v3.003 |
| `SourceCodePro` | Source Code Pro | 2.042R-u | no | SIL OFL 1.1, Reserved Font Name "Source" (`LICENSE.md`) | https://github.com/adobe-fonts/source-code-pro/releases/tag/2.042R-u%2F1.062R-i%2F1.026R-vf |
| `IBMPlexMono` | IBM Plex Mono | 2.5.0 | no | SIL OFL 1.1, Reserved Font Name "Plex" (`LICENSE.txt`) | https://github.com/IBM/plex/releases/tag/%40ibm%2Fplex-mono%402.5.0 (`fonts/complete/ttf`) |
| `Inconsolata` | Inconsolata | 3.000 | no (its sibling Ligconsolata has some; not included) | SIL OFL 1.1 (`OFL.txt`) | https://github.com/googlefonts/Inconsolata/releases/tag/v3.000 |

5.0 MB in all, Cascadia Code the largest (1.2 MB). The licences of the
fonts that have none in their release archive were taken from the project
at the same tag.

The fonts are as released: the reserved names of some licences matter only
to modified versions, which would need a name of their own (as the test
subsets in `tests/fonts` have).
