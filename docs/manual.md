# patter user manual

patter is a small, fast terminal emulator that draws with the GPU: Metal on
macOS, OpenGL on Linux (X11, and Wayland best effort). This manual describes
what it does today. Work in progress is marked as such; the plan for the
rest is [PLAN.md](../PLAN.md).

## Contents

1. [Building and installing](#1-building-and-installing)
2. [Running patter](#2-running-patter)
3. [Configuration](#3-configuration)
4. [The keyboard](#4-the-keyboard)
5. [The mouse, selection and the clipboard](#5-the-mouse-selection-and-the-clipboard)
6. [Fonts](#6-fonts)
7. [What programs can use](#7-what-programs-can-use)
8. [Platforms and environment variables](#8-platforms-and-environment-variables)
9. [Not yet](#9-not-yet)
10. [Troubleshooting](#10-troubleshooting)
11. [pitter, the multiplexer](#11-pitter-the-multiplexer)

## 1. Building and installing

patter is built with Cargo (the Rust toolchain version is pinned in
`rust-toolchain.toml`):

```sh
cargo build --release -p patter
./target/release/patter
```

Copy `target/release/patter` anywhere on your `PATH`.

**macOS app.** `packaging/macos/make-app.sh` builds
`target/release/Patter.app` (patter and pitter, the man pages, the icon
and Info.plist, signed for this machine). Install it by replacing the old
one, not by copying over it:

```sh
rm -rf /Applications/Patter.app && cp -R target/release/Patter.app /Applications/
```

(the script prints the command), or drag it to Applications in the Finder
and choose Replace. A `cp -R` over a bundle that has been run writes into
the old files, and macOS then ends the new patter as it starts. Start it
from the Dock, Spotlight or the Finder; started that way, the shell starts
in your home directory.

Programs you run in `Patter.app` can ask for what macOS guards: the
camera, the microphone, controlling other applications (`osascript`), your
contacts and calendars, the Desktop, Documents and Downloads folders. The
question macOS shows names patter, since the program asks through it.

**Linux desktop entry and icon.** `packaging/linux/install.sh` installs
the desktop entry and patter's icon (16 to 512 pixels) for you, in
`~/.local/share` (`$XDG_DATA_HOME`); `sudo packaging/linux/install.sh
/usr/local/share` installs them for everyone. With `patter` on your
`PATH`, the launcher then starts patter and shows its icon for its
windows (on Wayland it finds it through the entry: the window's app id is
`patter`; on X11 the window carries the icon too). With `-c` the class
or app id changes and the desktop no longer matches the window to the
entry. The entry's menu also has **New pitter Session** (`patter -e
pitter`; pitter must be on your `PATH`).

**pitter**, the multiplexer (section 11): `cargo build --release -p
pitter`, then copy `target/release/pitter` onto your `PATH`. `Patter.app`
carries it.

**Man pages.** `docs/patter.1` and `docs/pitter.1`: `man
./docs/pitter.1`, or copy them to a `man1` directory
(`/usr/local/share/man/man1`). `Patter.app` has them in
`Contents/Resources/man`: `man -M
/Applications/Patter.app/Contents/Resources/man pitter`.

Linux needs the X11 (or Wayland) and OpenGL libraries every desktop has.
patter loads them at run time, so the binary itself has no link-time
dependency on them.

**Terminfo.** Programs learn what the terminal can do from its terminfo
entry. Install patter's once:

```sh
patter --install-terminfo        # compiles it into ~/.terminfo with tic
```

From then on patter sets `TERM=patter`. Until it's installed patter uses
`TERM=xterm-256color`, which works, but programs then don't know about
styled underlines, synchronized output and the other extras. For `ssh` to
another machine, copy the entry there:

```sh
infocmp -x patter | ssh host 'tic -x -'
```

or set `term = "xterm-256color"` in the configuration.

## 2. Running patter

```
patter [options] [-e command [args...]]
```

| Option | Meaning |
|---|---|
| `-e command [args...]` | Run `command` instead of your shell (must come last) |
| `-t title` (also `-T`, `--title`) | The window title (programs can still change it) |
| `-d dir` (also `--dir`) | Start in `dir` |
| `-f font` (also `--font`) | Font: a family name or a file path |
| `-s size` (also `--font-size`) | Font size in points |
| `-g COLSxROWS` (also `--geometry`) | Window size in cells (default 80x24) |
| `--config path` | Use this configuration file |
| `--hold` | Keep the window after the command exits; the title shows the exit status |
| `--stats` | Print frame timings and throughput to stderr every second |
| `--install-terminfo` | Install the `patter` terminfo entry into `~/.terminfo` |
| `--print-default-config` | Print a configuration file with every setting at its default |
| `--list-fonts` | List the fonts patter can find |
| `-c class` (also `--class`) | The window class on X11, the app id on Wayland (default `patter`, which the desktop entry expects); ignored on macOS |
| `-v`, `--version` | The version and what it was built from: `patter 0.8.10 (main b000e5a, release, aarch64-apple-darwin, 2026-12-04 18:05 UTC, rustc 1.100.1)`. A `+` after the commit means the sources had changes that were not committed. The branch and commit are left out when the sources were not a git repository of their own (unpacked from an archive, or inside some other repository) |
| `-h`, `--help` | Help |

The command runs in a pseudo-terminal with these in its environment:

- `TERM` (see above)
- `COLORTERM=truecolor`
- `TERM_PROGRAM=patter`
- `TERM_PROGRAM_VERSION` (patter's version, as `--version` prints it)

What described the terminal patter itself was started from is removed, as
it is wrong for a program in a new terminal: `LINES` and `COLUMNS` (so
programs ask the terminal for its size), `TMUX`, `TMUX_PANE` and `STY`
(patter started from a tmux pane is not in that pane), `PITTER` (nor in
a pitter pane), `WINDOWID`,
`TERMCAP`, and other terminals' own variables (`ITERM_*`, `KITTY_*`,
`LC_TERMINAL`, `VTE_VERSION` and the like).

If patter was started with no locale in its environment (from the Finder,
the Dock or a desktop launcher: none of `LC_ALL`, `LC_CTYPE`, `LANG`),
it sets `LANG` for the command: your system's language and region in
UTF-8 (macOS), else `en_US.UTF-8`, else `C.UTF-8`. A locale you set
yourself is left alone.

When the command exits, the window closes, unless you used `--hold`, even
if a job it started in the background still runs. Closing the window (the
close button, or Cmd+Q on macOS) ends the command.

## 3. Configuration

patter reads the first of these that exists:

1. the file given with `--config`
2. `$XDG_CONFIG_HOME/patter/patter.conf` (usually
   `~/.config/patter/patter.conf`)
3. on macOS, `~/Library/Application Support/patter/patter.conf`

The format is a subset of TOML: `key = value` lines, `[colors]` and
`[keybindings]` sections, and `#` comments. Strings are in double quotes
and understand `\"`, `\\`, `\n`, `\t` and `\uXXXX`; a control character
other than a tab is written as an escape (`\u001b`), never as itself, in a
string or in a comment. Numbers are written as TOML writes them (`13`,
`1.5`, `1_000`); `1.`, `.5`, `01` and an integer past 64 bits are
mistakes. A section appears once in a file (a second `[colors]` is
reported; its keys still apply), and no key above the sections has a
section's name. The file is a regular file of at most 1 MiB (a pipe or a
device is not read). `XDG_CONFIG_HOME` is used only if it is an absolute
path, as the XDG specification says.

Start from the full default file:

```sh
mkdir -p ~/.config/patter
patter --print-default-config > ~/.config/patter/patter.conf
```

A mistake in the file never stops patter. Each problem is shown in a
window when patter starts, and printed on stderr as
`file:line:column: message`, and that setting keeps its default. Changes take effect when you reload the
configuration (section 5: the context menu, the `reload_config` action or
`SIGUSR1`), or the next time patter starts.

### Settings

| Key | Default | Meaning |
|---|---|---|
| `font` | Menlo (macOS), DejaVu Sans Mono or the first monospaced family found (Linux) | Family name or file path |
| `bold_font`, `italic_font`, `bold_italic_font` | from the font's family, else synthesized | Family name or file path |
| `fallback_fonts` | `[]` | Tried in order for characters the font lacks, before patter's built-in list |
| `font_size` | 13 (macOS), 11 (elsewhere) | Points |
| `font_gamma` | 1.0 | Above 1 makes text heavier, below 1 lighter |
| `font_ligatures` | false | Draw the font's ligatures for code (`->`, `!=`, `===`) where it has them; the word under the cursor stays plain |
| `line_height` | 1.0 | Multiplies the cell height |
| `cell_width_adjust` | 0 | Pixels added to (or taken from) the cell width |
| `padding` | 2 | Space around the text, in logical pixels |
| `bold_is_bright` | false | Bold text in colours 0–7 uses 8–15 |
| `cursor_shape` | `"block"` | `"block"`, `"underline"` or `"bar"` (programs can change it) |
| `cursor_blink` | false | Blink when a program asks for a blinking cursor |
| `scrollback_lines` | 10000 | Lines kept above the screen |
| `shell` | `$SHELL` | The program to run |
| `term` | `"patter"` if installed, else `"xterm-256color"` | `TERM` for the program |
| `ambiguous_width` | 1 | Width of East Asian Ambiguous characters: 1 or 2 |
| `macos_option_as_alt` | `"none"` | Which Option keys act as Alt (section 4) |
| `backend` | `"x11"` | Linux: `"x11"` or `"wayland"`; each falls back to the other |
| `bell` | `"visual"` | `"visual"` (a short flash) or `"none"` |
| `osc52` | `"copy"` | Clipboard access for programs: `"off"`, `"copy"` (set it), `"copy-paste"` (also read it) |
| `paste_sanitize` | true | Remove control characters from pastes (when the program doesn't use bracketed paste) |
| `copy_on_select` | false | Selecting also copies to the clipboard (it always sets the primary selection) |
| `wheel_lines` | 3 | Lines the wheel scrolls per notch, 0.1 to 100 (a trackpad's fractions of a notch add up); also the arrows it sends to a full-screen program. A program that takes the mouse gets one wheel event per notch whatever this is |
| `key_passthrough` | true | A program may ask for the session's keys (copy, find, select all, scrolling, prompt jumps) and Cmd chords (mode 7288; pitter asks): section 7. false: patter keeps them |
| `confirm_close` | true | Ask before closing while a program other than the shell runs (also the program given with `-e`, unless it is a shell) |
| `confirm_multiline_paste` | false | Ask before pasting several lines into a program that does not use bracketed paste |
| `word_separators` | ``" \t`'\"()[]{}<>\|,;│"`` | Characters that end a word for double-click selection |

### Colours: `[colors]`

```toml
[colors]
foreground = "#e5e5e5"
background = "#000000"
cursor = "#e5e5e5"         # default: the foreground
selection = "#445a80"
red = "#cd0000"            # the 16 ANSI colours by name or as color0 ... color15
bright_blue = "#5c5cff"
```

The names are `black`, `red`, `green`, `yellow`, `blue`, `magenta`, `cyan`,
`white` and the same with `bright_`. Programs can change colours while they
run (OSC 4/10/11/12). Shell themes that do this override the file, which is
how a theme set by your shell in another terminal shows up in patter too.

### Key bindings: `[keybindings]`

```toml
[keybindings]
"cmd+k" = "scroll_top"
"ctrl+shift+v" = "paste"
"shift+insert" = "none"     # remove a default: the key goes to the program
```

A chord is made of modifiers and a key, joined with `+`:

- **Modifiers:** `ctrl`, `shift`, `alt` (also `option`), `cmd` (also
  `super`, `logo`).
- **Keys:**
  - a single character (a capital letter by itself is Shift and the
    letter: `"D"` is `"shift+d"`; with `ctrl`, `alt` or `cmd` its case says
    nothing)
  - `enter` (or `return`), `tab`, `backspace`, `escape` (or `esc`), `space`
  - `begin` (the keypad's 5 without Num Lock)
  - `up`, `down`, `left`, `right`
  - `home`, `end`, `pageup`, `pagedown`, `insert`, `delete`
  - `f1` to `f25`
  - `plus`, `minus`, `equal`

`ctrl++` also works. A binding written with a shifted character means
Shift plus its key on a US layout (`ctrl++` is Ctrl+Shift+=).

Actions:

The Linux keys work on macOS too, so the same fingers work on both;
macOS adds its usual Cmd keys.

| Action | Every platform | Also on macOS |
|---|---|---|
| `copy` | Ctrl+Shift+C | Cmd+C |
| `paste` | Ctrl+Shift+V, Shift+Insert | Cmd+V |
| `paste_primary` | (middle click) | |
| `select_all` | Ctrl+Shift+A | Cmd+A |
| `find` | Ctrl+Shift+F | Cmd+F |
| `font_bigger` | Ctrl+Shift+= | Cmd+=, Cmd+Shift+= |
| `font_smaller` | Ctrl+Shift+- | Cmd+- |
| `font_reset` | Ctrl+Shift+0 | Cmd+0 |
| `scroll_page_up` / `scroll_page_down` | Shift+PageUp / PageDown | |
| `scroll_line_up` / `scroll_line_down` | Ctrl+Shift+Up / Down | Cmd+Up / Down |
| `scroll_top` / `scroll_bottom` | Shift+Home / End | |
| `new_window` | Ctrl+Shift+N | Cmd+N |
| `reload_config`, `help`, `about` | Not bound (they are in the context menu) | |
| `previous_prompt` / `next_prompt` | Ctrl+Shift+Z / X | Cmd+Shift+Up / Down |
| `none` | Removes a default binding | |

A new window is a new patter process, started in the current program's
working directory.

**Jumping between prompts.** `previous_prompt` scrolls back to the shell
prompt before the top of the view, `next_prompt` forward (past the last
one, back to the live screen). The shell has to mark its prompts with
OSC 133. fish 4 does it on its own. For zsh, put this in `~/.zshrc`:

```zsh
autoload -Uz add-zsh-hook
_patter_prompt() { print -n '\e]133;A\a' }
_patter_output() { print -n '\e]133;C\a' }
add-zsh-hook precmd _patter_prompt
add-zsh-hook preexec _patter_output
```

For bash, in `~/.bashrc`:

```bash
PS1='\[\e]133;A\a\]'"$PS1"
PS0='\e]133;C\a'
```

## 4. The keyboard

Everything not bound to an action goes to the program, encoded as xterm
does:

- **Ctrl chords:** Ctrl+letter, Ctrl+Space, Ctrl+[ and the rest.
- **Special keys:** arrows, Home/End, PageUp/PageDown, Insert/Delete,
  F1–F12, with modifiers in the standard `CSI 1;m` form.
- **Keypad:** in both numeric and application mode. On X11 and Wayland
  it follows Num Lock: on, the keys type digits; off, they are Home,
  End, the arrows, PageUp and PageDown, Insert and Delete, and the middle
  key, 5, sends `CSI E` as in xterm. A Mac's keypad always types. With the kitty
  keyboard protocol on (fish, neovim and helix turn it on), a keypad key
  that types a character still sends that character, unless the program
  asked for every key as an escape code.
- **Dead keys and the Compose key** work on X11 and Wayland as in other
  programs: an accent key, then e, types é; Compose, o, c types ©. The
  sequences are your locale's (`LC_ALL`, `LC_CTYPE` or `LANG`), from the
  system's Compose files and your `~/.XCompose`. macOS has its own (Option+e,
  then e). Input methods for languages that need one work on macOS and
  Wayland, not on X11 (below).
- **Cursor keys:** in application cursor mode.

On Linux, Alt+key sends ESC followed by the key.

**macOS Option key.** By default Option types characters, as in every Mac
app: Option+a gives å, and Option+e then e gives é. Terminal users often
want Option to work as Alt instead, sending ESC prefixes (Option+b and
Option+f move by word in the shell):

| `macos_option_as_alt` | Effect |
|---|---|
| `"none"` (default) | Both Option keys type characters |
| `"both"` | Both Option keys are Alt |
| `"left"` | Left Option is Alt, right Option types characters |
| `"right"` | Right Option is Alt, left Option types characters |

**Cmd** never reaches the program, with one exception. Cmd+Q quits,
Cmd+H hides, Cmd+Opt+H hides other apps, Cmd+M minimizes, and the rest
are the key bindings above.

**The exception: programs that ask for patter's keys.** A program can ask
(mode 7288; pitter does, section 11.8) for the keys patter would use on
the session itself: copy (while patter has no selection of its own),
find, select all, the six scroll actions and the prompt jumps, in both
columns of the table above. While it asks, those keys go to the program
instead, and so do Cmd chords patter binds to nothing (Cmd+D, Cmd+T ...).
The window's keys stay patter's: paste, new window, the font sizes,
reload, Help, About, and the menu's. The mode ends with the program: in a
window kept open with `--hold`, the keys are patter's again once the
program has exited. `key_passthrough = false` keeps every key patter's.

**Input methods (macOS and Wayland).** Input sources for Japanese, Chinese,
Korean and other languages work on macOS, and on Wayland input methods
such as fcitx5 and IBus do, where the compositor supports text-input v3
(sway, GNOME, KDE):

- What you're composing shows at the cursor, underlined.
- The candidate window opens next to the cursor.
- Enter commits the composition (it doesn't also run the command), and
  Escape cancels it.

Dead keys and the emoji and symbol viewer (Ctrl+Cmd+Space) work too on
macOS. On X11 there is no input method (XIM isn't supported); dead keys
and the Compose key work there.

## 5. The mouse, selection and the clipboard

**Selecting text:**

| Gesture | Selects |
|---|---|
| Drag | Characters |
| Double click (then drag) | Words (then word by word) |
| Triple click (then drag) | Lines, including their soft-wrapped continuation |
| Shift+click | Extends the selection to the click |
| Option+drag (macOS), Alt+drag (Linux) | A rectangle |
| Drag past the top or bottom | Scrolls through the scrollback while selecting |

Double click keeps paths and URLs whole. `word_separators` sets which
characters end a word.

A selection stays put while output appears below it or you scroll. It goes
away when a line inside it changes (typing on it, `clear`), or when it
scrolls out of the scrollback.

**Copying.** Copy (Cmd+C, Ctrl+Shift+C) puts the selection on the
clipboard:

- Lines are separated by one newline.
- Spaces at the end of lines are dropped.
- A long line that wrapped onto several rows is copied as one line.
- Wide characters, accents and emoji are copied whole.
- A rectangle is copied one row per line.
- Invisible tag characters (U+E0020 to U+E007F) that a program printed
  after other text are not kept, so a copy holds nothing you could not
  see. A flag made of them (🏴󠁧󠁢󠁥󠁮󠁧󠁿) is copied whole.

**The primary selection.** Selecting always sets the *primary* selection,
and a middle click pastes it. On Linux with X11 this is the system's
PRIMARY selection, shared with every other X11 program: select in patter,
middle-click in a browser, and the other way round. On macOS and Wayland
it's patter's own. `copy_on_select = true` also puts every selection on the
clipboard.

On Linux a paste waits at most a second for the program that owns the
clipboard to start or go on sending (five seconds in all on Wayland); if
that program gives no text (it holds a picture, or does not answer),
nothing is pasted. patter does not take files or text dropped onto its
window.

**Pasting.** Paste (Cmd+V, Ctrl+Shift+V, Shift+Insert, or the middle click
for the primary selection) sends the text to the program:

- Newlines become carriage returns, as a typed Enter would.
- If the program uses bracketed paste (modern shells, vim), the text is
  marked as pasted. Control characters inside it other than tab and
  newline are removed (always), so pasted text can't end the bracket
  early and run commands: neither with an ESC nor with a Ctrl+C, which
  would interrupt the shell in the middle of the paste.
- Without bracketed paste, `paste_sanitize` removes control characters
  other than tab and newline.

**Programs that use the mouse.** Some programs ask for the mouse: vim with
`set mouse=a`, htop, tmux with `set -g mouse on`, midnight commander. They
get clicks, drags, motion and the wheel, including Ctrl and Alt, in the
X10, SGR and SGR-pixel formats (modes 1000, 1002, 1003, 1006, 1016).

- **Hold Shift to take the mouse back:** with Shift, dragging selects in
  patter and the wheel scrolls patter's scrollback. A program can keep
  Shift for itself (`CSI > 1 s`, XTSHIFTESCAPE, as in xterm; pitter does):
  then Shift+drag reaches it with Shift held.
- **The pointer shows who has the mouse:** an arrow over a program that
  has it, the I-beam where a drag selects.

**The wheel and the trackpad:**

- In a program that uses the mouse, the wheel goes to it.
- In full-screen programs that don't (less, man), it sends arrow keys.
- Otherwise it scrolls the scrollback.
- `wheel_lines` sets how many lines (or arrows) a notch is: 3 unless set.

**Programs setting the clipboard (OSC 52).** Programs can put text on your
clipboard. This is how tmux (`set -g set-clipboard on`) and vim plugins
copy, even over ssh. Reading the clipboard is off by default, because a
remote machine could read what you copied. With `osc52 = "copy-paste"`,
the first time a program asks, patter asks you whether to allow it for this
window. The question takes no click for half a second after it appears:
a program chooses the moment, and a click you were already making must
not answer it. `osc52 = "off"` blocks both.

**Links.** Hold Cmd (macOS) or Ctrl (Linux) and point at a link: it is
underlined and the pointer becomes a hand; click to open it in your
browser (or what your system opens such links with). A link is a hyperlink
a program printed (OSC 8: `ls --hyperlink`, `gcc`, `delta`), or a URL in
the text starting with `http://`, `https://` or `file://`, also when it
wraps onto the next row. Punctuation after a URL (a full stop, a closing
bracket with no opening one) is not part of it. Only `http`, `https`,
`mailto` and `file` links open, and a `mailto` link that asks for a file
to be attached (`?attach=`, `?attachment=`) does not.

A hyperlink's text can say anything, whatever it points to (`bank.example`
over another address). So while you point at a link with Cmd or Ctrl held,
and while the context menu is open on one, a line in inverse colours over
the top or bottom row (the one away from the pointer) shows where it
really leads: the full address, or for a file its path and what its name
says will happen (opened, or only shown). Characters that would be
invisible there (zero-width ones, direction overrides) show as `�`. Read
it before you click.

Pointing at a link never touches the file: the status line goes by the
link's text alone, so a link into a network folder that has stopped
answering cannot hold up the window. The file itself is looked at when
you click, away from the window: if it turns out to be a program, an
alias or a file with its own "Open with" (below), it is only shown,
whatever the status line said, and if it is not there nothing opens.

File links are opened with care:

- A link opens a folder, or a document of a type whose applications only
  show or edit it: text and data (`.txt`, `.md`, `.json`, `.toml`,
  `.yaml`, `.csv`, `.log`, `.diff` and the like), source code of
  languages no system runs on opening (`.rs`, `.c`, `.h`, `.cpp`, `.go`,
  `.java`, `.swift` and others), images, PDF, audio and video. A file
  that is executable is never opened.
- Everything else is shown in the Finder (on Linux: its folder is
  opened) instead, and the status line says so: `(shown, not opened)` on
  macOS, or `(a folder is opened, a file shown)` for a name with no
  extension, and on Linux:
  programs and scripts (`.sh`, `.py`, `.command`), applications and other
  bundles (macOS), launcher files (`.terminal`, `.webloc`, `.desktop`),
  installers, disk images, web pages, archives, files with no extension
  (`Makefile`, `README`) and any type not listed. This is an allow-list:
  a type nobody thought of is shown, not opened. Open it from there if
  you meant to.
- A Finder alias (macOS) stands for another file, whatever its own name
  says: `notes.txt` may be an alias of a script. It is shown in the
  Finder, not opened.
- A file with an "Open with" of its own (macOS: set in the Finder's Get
  Info, and kept by tar and zip) opens in that application, whatever its
  name: it is shown, not opened.
- On Linux, `xdg-open` may decide by a file's content rather than its
  name (outside GNOME and KDE it always does): a `notes.txt` that holds a
  web page would go to the browser. So when you click, patter asks the
  system for the file's type as `xdg-open` will (`xdg-mime query
  filetype`) and opens it only if that is the kind its name says (text
  that is not a page, markup or a script; an image that is not SVG; a
  PDF; sound or video); otherwise its folder is opened.
- A link to a file on another computer (`ls --hyperlink` over ssh) is not
  opened: patter says which computer and path it names.

**The context menu.** Right click (Ctrl+click on macOS; Shift+right click
when a program has the mouse) opens a menu:

- **Clipboard and selection:** Copy (dimmed while nothing is selected),
  Paste, Paste Selection (Linux), Select All.
- **Find…:** opens the search bar.
- **Open Link:** on a link (see above).
- **Terminal:** Clear Scrollback, Reset Terminal. Reset Terminal asks
  first: it clears the screen and sets every mode back as at start (the
  scrollback stays), which can leave a program running in the terminal,
  such as pitter or vim, confused.
- **Font size:** Bigger Font, Smaller Font, Reset Font Size.
- **New Window:** another patter in the shell's directory, with the same
  `--config`, `-f`, `-s`, `-c` and `-g`.
- **Reload Configuration** (see below).
- **Help** and **About patter** (see below).

Each entry shows, at its right, the key that does the same: the one you
bound if you changed it, none if the action has no key. On macOS that is
the Cmd key (Cmd+C); the Ctrl+Shift one works there too.

Arrow keys and Enter choose; Escape or a click elsewhere closes it. The
menu opens below the pointer, or above it or moved up where the window
ends too soon: all of it shows unless the window is smaller than the menu
(then it scrolls).

**Help and About.** *Help* in the menu lists, in a window, the keys as
they are bound now, the search bar's keys and what the mouse does: this
section in short. *About patter* shows what you are running:

- the version, the commit it was built from (and whether the sources had
  uncommitted changes), the build profile and target, when it was built
  and with which compiler; the Unicode version of its tables and the
  Turbo Ferret commit; on Linux also the version of miniquad that
  patter's copy began as (`miniquad 0.4.11 (patter's copy)`);
- this window: the renderer and the graphics device, the window system,
  the size in pixels and the scale, the grid and the cell size, the font
  and its size, how much scrollback is in use, the program running in it
  and its process id, `TERM`, and the configuration file in use.

*Copy* in the About window puts all of that on the clipboard, for a bug
report. Enter or Escape closes either window. If the terminal's window is
too small for the text, the title says "(scroll for more)": the wheel, the
arrow keys, Page Up and Page Down, Space, Home and End scroll it. Both
have actions (`help`, `about`) you can bind to a key.

**Searching the scrollback.** Find (Cmd+F, Ctrl+Shift+F, or the menu) opens
a search bar at the bottom right:

- Matches are highlighted as you type, and the current one is shown in its
  own colour.
- Left of the field, which match is shown of how many (`3/7`, or
  `no matches`).
- Enter goes to the next older match, Shift+Enter to the next newer one.
- Escape closes the bar.
- A click on the terminal gives it the keyboard again and leaves the bar
  open with its matches (select, copy, type); a click on the bar, or Find,
  goes back to it.
- Upper-case letters make the search case-sensitive; otherwise case is
  ignored.
- A match can cross a line that wrapped.

**Confirmations.** patter asks before:

- closing the window while a program other than the shell runs
  (`confirm_close`): a job in the shell, or the program you started with
  `-e` (unless that is a shell);
- pasting several lines into a program that doesn't use bracketed paste,
  showing the first lines (`confirm_multiline_paste`, off by default). A
  line too long to show ends with `…`, and control characters are shown
  as signs (`␛`), so nothing is pasted unseen;
- resetting the terminal from the context menu (Reset Terminal): Reset
  or Cancel, and Escape cancels;
- letting a program read the clipboard (`osc52 = "copy-paste"`). This
  one only the mouse answers (or Escape, for no), and not in its first
  half second: a program makes it appear when it likes, and a key you
  were about to type or a click under way must not allow it.

Problems in the configuration file are shown in a window when patter
starts, and when it reloads it.

**Reloading the configuration.** Reload Configuration in the context
menu, the `reload_config` action (not bound by default), or
`kill -USR1 <pid>` (`pkill -USR1 patter` reloads every window) read the
file again. Fonts, font size, colours, padding, key bindings, the cursor
shape and the other settings apply at once, to the menu, the search bar
and the windows too (one open at that moment takes them when it closes). Colours or a cursor shape a
program set (your shell's theme through OSC 4, say) stay as the program
set them. `scrollback_lines`, `shell`, `term` and `backend` take effect in a new window.
A line with a mistake keeps the value its setting had (the message ends
"the value in use stays"), not the default.
`-f` and `-s` on the command line keep overriding the file.

## 6. Fonts

patter draws text from TrueType and OpenType fonts (`.ttf`, `.otf`, and
every face of a `.ttc` collection):

- **Faces:** bold and italic come from the family's own faces, and are
  synthesized when the family has none. When `font` is the path of a
  collection (such as `/System/Library/Fonts/Menlo.ttc`, the macOS default),
  bold and italic come from the other faces in that file. A path means the
  collection's first face; to pick another, use its family name.
- **Missing characters:** a character the font lacks is taken from the
  fallback fonts:
  1. `fallback_fonts`, in order;
  2. then patter's built-in list, whichever are installed: on macOS Apple
     Symbols, STIX Two Math, Symbols Nerd Font (Mono or not, if you installed one),
     Hiragino Sans GB, Hiragino Sans, Apple SD Gothic Neo (Korean) and Arial
     Unicode; on Linux DejaVu Sans, Noto Sans Symbols, Noto Sans
     Symbols 2, STIX Two Math, Symbols Nerd Font, Noto Sans CJK SC, Source Han Sans SC,
     Droid Sans Fallback, WenQuanYi Zen Hei and Unifont. These are read from
     disk only when a character first needs them.

  A font in `fallback_fonts` wins over the built-in list for every
  character it has. For example, on macOS Apple Symbols draws ⎿ (and the
  other bracket pieces, ⎾ ⏋ ⏌) as a small corner; with
  `fallback_fonts = ["STIX Two Math"]` they are drawn full height.
- **Popups** use the same font, and take characters it lacks from the same
  fallback fonts.
- **Emoji** are drawn in colour from a colour emoji font (Apple Color
  Emoji on macOS; on Linux the first of Noto Color Emoji, Twemoji or
  JoyPixels that is installed), which is read from disk when the first emoji
  appears. Characters that are text by default (such as ❤ or ☺) stay text,
  in the text colour, unless followed by U+FE0F (❤️); U+FE0E keeps an emoji
  as text where a text font has it. Emoji fonts listed in `fallback_fonts`
  are used the same way.
- **Emoji sequences** (flags 🇺🇸, skin tones 👍🏽, ZWJ sequences 👨‍⚕️ ❤️‍🔥,
  keycaps 1️⃣, tag flags 🏴󠁧󠁢󠁥󠁮󠁧󠁿) are each one emoji, two cells wide, as
  in most terminals. Shells that count with `wcwidth` (zsh, bash) think
  👍🏽 is four cells and a family six, so editing a command line holding
  one can put the cursor two cells off. Other clusters (accents, Indic
  scripts) take the cells `wcwidth` gives them unless a program turns on
  mode 2027 (`printf '\e[?2027h'`), which makes each cluster one
  character.
- **Box drawing, block elements, Braille and Powerline separators** are
  drawn by patter itself, so they line up exactly, whatever the font.
- **Font names:** `patter --list-fonts` shows the families patter found,
  each face with its file (and its place in a collection), marking
  monospaced and colour fonts. `font` takes a family name from that list or
  a file path. A font of colour bitmaps only (an emoji font) can't be the
  main font.
- **Size:** `font_size` is in points; on Retina displays the pixel size
  follows the scale.
- **Look:** text weight is adjustable with `font_gamma`, and spacing with
  `line_height` and `cell_width_adjust`.
- **Ligatures:** with `font_ligatures = true`, a font made for code that
  has ligatures (Fira Code, JetBrains Mono, Cascadia Code, Victor Mono,
  Monaspace) draws `->`, `=>`, `!=`, `===`, `<=` and the like as one shape.
  They are off unless set. Each character keeps its cell: the cursor,
  selection and copying work on the characters as before, and copying `!=`
  gives `!=`. The word under the cursor is drawn plain, so what you are
  typing stays readable. A font without ligatures is unchanged (and so is
  everything when the setting is off). `font_ligatures` follows a reload,
  so you can try a font and the setting without restarting. Not there:
  a font's optional variants (stylistic sets such as Fira Code's `ss01`),
  and Apple's own ligature format (no macOS monospaced font has code
  ligatures in it). A screen of long words never seen before, such as
  minified code scrolling by, draws a little slower with ligatures on.
- **Fonts to try:** the source tree's `fonts/` folder has the Regular and
  Bold faces of popular open-licensed fonts for terminals: Fira Code,
  JetBrains Mono, Cascadia Code, Victor Mono and Monaspace Neon (all with
  ligatures), Hack, Source Code Pro, IBM Plex Mono and Inconsolata. Use one
  without installing it by naming its files:

  ```toml
  font = "~/src/patter/fonts/FiraCode/FiraCode-Regular.ttf"
  bold_font = "~/src/patter/fonts/FiraCode/FiraCode-Bold.ttf"
  font_ligatures = true
  ```

  (`fonts/README.md` lists them with their versions and licences.)

Not yet:

- Families of several people with Apple Color Emoji are drawn as their
  first person (the font builds them from parts patter doesn't place).
- Scripts that need shaping (Devanagari, Bengali, Arabic and others):
  letters and marks are placed one after another, so most text is readable,
  but vowel signs that go before their consonant (such as ि) appear after
  it, and conjuncts are shown as their parts. In mode 2027 such a cluster
  is squeezed into one cell.

## 7. What programs can use

patter implements st's escape sequences and what current software relies
on. The complete list, each sequence with its test, is
[design/escape-sequences.md](../design/escape-sequences.md). Highlights:

- **Colour and text styles:**
  - 24-bit colour and 256 colours;
  - bold, dim, italic, strikethrough, overline, inverse, hidden;
  - underline styles (single, double, curly, dotted, dashed) with their own
    colour (`CSI 4:3 m`, `CSI 58:2::r:g:b m`).
- **Screens:** the alternate screen with the primary screen's scrollback
  kept; scroll regions (lines scrolled off the top go to the scrollback,
  also when a program keeps a status line at the bottom, as apt's
  progress bar does); insert and delete of characters and lines.
- **Resizing:** when the window changes size, long lines are wrapped
  again to the new width, the scrollback's too. A screen you cleared
  stays cleared: lines come back from the scrollback only when the
  window grows taller, or when the cursor is on the bottom row and lines
  above it join again. A window made shorter keeps the cursor's row and
  what is above it.
- **Cursor:** the cursor shape (`DECSCUSR`) and blinking.
- **Input modes:**
  - the kitty keyboard protocol, which neovim, helix, fish and others turn
    on: Ctrl+I and Tab, Ctrl+[ and Escape and the like are told apart, and
    programs can ask for key releases;
  - bracketed paste (2004) and focus reporting (1004);
  - patter's keys for the session and Cmd chords (mode 7288, section 4),
    and Shift with the mouse (XTSHIFTESCAPE, section 5), which pitter
    uses;
  - mouse reporting, as in section 5;
  - application cursor keys and keypad.
- **Synchronized output (2026):** programs can draw a frame at a time
  without flicker. patter holds the screen at most 150 ms per update, and
  500 ms for updates that follow each other with no frame in between.
- **Unicode:**
  - grapheme clusters, combining marks, wide CJK characters, emoji with
    variation selectors (Unicode 17);
  - mode 2027 for cluster-aware programs;
  - `ambiguous_width` for CJK setups.
- **Title and directory:** window title (OSC 0/2) and the working directory
  (OSC 7), which a new window starts in.
- **Hyperlinks:** OSC 8 hyperlinks are kept with the text and open with
  Cmd/Ctrl+click (section 5).
- **Clipboard:** OSC 52, as in section 5.
- **Queries:** DA, DSR, DECRQM, XTVERSION and colour queries (OSC 10/11
  and others), so programs can detect features and the background colour.

## 8. Platforms and environment variables

- **macOS 11 or later** (tested on macOS 15, Apple silicon): a native
  window drawn with Metal. `Patter.app` will not open on anything older,
  and patter and pitter are not meant for it either: they wait on their
  terminals with `kqueue`, which very old releases of macOS did not
  support for terminals (it does from 10.7 on, by reports; patter does
  not try anything older than 11).
  - Frames are paced to the display (macOS 14 or later), and the window
    sleeps when idle (0% CPU).
  - The window stops drawing while hidden or minimized, but keeps up with
    the program.
  - Colours are treated as sRGB.
- **Other Unix systems:** pitter builds on FreeBSD, NetBSD and illumos
  (checked with every change, not yet run there: reports welcome).
  patter's window is macOS's and Linux's only.
- **Linux, X11:** a window drawn with OpenGL 3.3. The window code is
  patter's own copy of miniquad. The window sleeps when idle (0% CPU).
  Clipboard and PRIMARY selection are as in section 5.
- **Linux, Wayland:** set `backend = "wayland"` (or
  `PATTER_BACKEND=wayland`), or patter uses it by itself where there is no
  X server. The same window code (patter's copy of miniquad), with OpenGL
  through EGL; the window sleeps when idle (0% CPU) and draws only when
  the compositor wants a frame, so it uses nothing while hidden. There's
  no primary selection between programs. The window's title bar and
  borders are the compositor's, or libdecor's where the compositor draws
  none (GNOME, weston); with neither, the window has none. It has had
  less use than X11: tried under sway and weston.

Environment variables patter reads:

| Variable | Effect |
|---|---|
| `PATTER_BACKEND` | `x11` / `wayland`: the window system on Linux. Not read on macOS |
| `PATTER_BLOCKING` | The event loop on X11 and Wayland. `1`: it waits for events and output, and sleeps when idle. `0`: it redraws at the display's rate, idle or not. Not set: `1`. No effect on macOS |
| `PATTER_SCREENSHOT` | `file.ppm`: when the program exits, write the final screen as an image (for bug reports and tests) |
| `PATTER_SHOW` | `about` / `help`: open that window at start (with `PATTER_SCREENSHOT`, for tests) |
| `XDG_CONFIG_HOME`, `HOME` | Where the configuration is looked for |
| `XDG_CACHE_HOME` | Where the list of fonts found is kept (`patter/fonts.idx`; default `~/.cache`) |
| `XDG_DATA_HOME` | Linux: fonts are also looked for in its `fonts` directory (default `~/.local/share`) |
| `TERMINFO`, `TERMINFO_DIRS` | Where, besides `~/.terminfo` and the system's directories, the `patter` terminfo entry is looked for |
| `SHELL` | The default program |
| `PATH` | Where the program is looked for. From `Patter.app`, the app's own directory is added at its end for the shell, so `pitter` is found; with no `PATH` at all, after `/usr/bin:/bin` |
| `DISPLAY`, `WAYLAND_DISPLAY` | Which window system is used on Linux |

`PATTER_SCREENSHOT` and `PATTER_SHOW` are for the patter they are given
to: an empty value is the same as not set, and they are not handed on to
a new window or to the programs in the window (those see them empty).

## 9. Not yet

Not there yet (see PLAN.md section 15, "Later"):

- Input methods on X11 (XIM); they work on macOS and Wayland.
- Shaping for scripts that need it (Devanagari and others).
- Windows.
- Wayland has had less use than X11.

Not supported, by design:

- Images in the terminal (sixel, the kitty graphics protocol). Their
  sequences are read and ignored; programs that ask whether the terminal
  shows images are told nothing and fall back to text.

## 10. Troubleshooting

- **Colours or styles look wrong in a program:** check `echo $TERM`.
  `xterm-256color` means the terminfo entry isn't installed
  (`patter --install-terminfo`). Over ssh, see section 1.
- **A font isn't found:** `patter --list-fonts` lists what patter sees.
- **Accented or Asian file names show as `?`:** the program runs in a
  locale that is not UTF-8. `locale` shows it; patter only sets one when
  none was inherited (section 2).
- **A configuration line is ignored:** patter shows why in a window when
  it starts and when it reloads the file, and prints it on stderr
  (`file:line:column: message`).
- **It feels slow:** `patter --stats` prints frame times and throughput
  every second. Include its output in a report.
- **Report a rendering problem with a picture:**
  `PATTER_SCREENSHOT=/tmp/s.ppm patter -e your-command` writes the final
  screen.

## 11. pitter, the multiplexer

`pitter` is a separate program built from the same workspace
(`cargo build --release -p pitter`; `target/release/pitter`). It keeps
programs running in sessions while no terminal shows them, and draws
them into any terminal that attaches, as tmux does: patter, xterm, a
terminal over ssh. Its terminal core is patter's: programs in a pane see
the same terminal as in patter's window. It has sessions of windows of
split panes, a status row, the mouse, commands, `pitter.conf`, patter's
interface in each pane (selecting, copying, searching, links), and in
patter, patter's own keys act on the pane, also in a pitter inside a
pitter (11.8). Its man page is `docs/pitter.1`; how it was planned,
[design/multiplexer-plan.md](../design/multiplexer-plan.md).

**Installing.** `Patter.app` (section 1) carries pitter next to patter,
and patter's shells find it there (the app's directory is at the end of
their `PATH`); for other terminals, link it onto your `PATH`:
`ln -s /Applications/Patter.app/Contents/MacOS/pitter /usr/local/bin/`.
Elsewhere copy `target/release/pitter` onto your `PATH`, on every machine
you use it on (over ssh too).

### 11.1 Commands

| Command | What it does |
|---|---|
| `pitter` or `pitter new [-s name] [-- program args]` | A new session running the program (default: your shell), attached to this terminal. The first one starts the server |
| `pitter new -d [-s name] [-- program args]` | The same, without attaching (prints the session's name) |
| `pitter attach [-t name]` (also `a`) | Attach to a session (default: the one used last) |
| `pitter ls` | The sessions: windows, size, whether a terminal shows them |
| `pitter has-session [-t target]` | Says nothing and succeeds if the session is there; fails with a message if not (for scripts) |
| `pitter list-windows [-t target]` | A session's windows: number, name (`*` current, `-` the one before, `Z` zoomed), panes |
| `pitter list-panes [-t target]` | A window's panes: `%id`, size, place, which is active |
| `pitter kill [-t name]` | End a session (its programs are hung up) |
| `pitter kill-server` | End every session and the server |
| `pitter reload-config` | Read `pitter.conf` again (also: the server gets `SIGUSR1`) |
| `pitter <command> [-t target] [argument]` | Any command of 11.3: `pitter split-right`, `pitter select-window 2`, `pitter rename-window logs` |
| `pitter --commands` | The commands of 11.3 |
| `pitter -L name ...` | Use the server called `name` (default `default`) |
| `pitter -S path ...` | Use the server at this socket |
| `pitter -f file ...` | The configuration file for a server this starts |
| `pitter --print-default-config` | `pitter.conf` with every setting at its default |
| `pitter --install-terminfo` | Install the `patter` terminfo entry; panes then get `TERM=patter` |
| `pitter --version` (also `-V`), `pitter --help` (also `-h`) | pitter's version; the commands and options in short |

tmux's longer names work too: `new-session`, `attach-session`,
`list-sessions`, `kill-session`.

`pitter new` and `pitter attach` draw into the terminal they are run in:
without one on standard input (in a script, from cron, `ssh host pitter`
without `-t`) they stop with a message and make no session; `pitter new
-d` starts one without a terminal. A `-S` or `-f` path that is not
absolute is taken from the directory pitter is run in.

A session's name may not contain `:` or begin with `%` (those name
windows and panes in a target), nor control characters, and is at most
64 bytes.

A **target** is a session's name, `name:N` (its window `N`), or `%N` (a
pane, as `list-panes` shows it). Without one, a command run inside a pane
acts on that pane and its server; elsewhere on the session used last.
A command from a pane does not move the focus, except those that act
through the active pane (moving the focus, zoom, resize), which make the
named pane active first.

### 11.2 Keys

Most keys are the **leader** (`ctrl+a`, see `leader` in 11.4) then
another key; the status row shows the leader while it waits.

| Keys | What they do |
|---|---|
| leader `d` | Detach: the terminal is left, the session keeps running |
| leader `%` or `\|` | Split the pane: the new one to the right |
| leader `"` or `-` | Split the pane: the new one below |
| leader `x` | Close the pane (its program is hung up; no question asked) |
| leader arrows, or `h` `j` `k` `l` | The pane to the left, below, above, to the right |
| leader `o` / leader `;` | The next pane / the pane active before |
| leader `z` | Zoom: the pane fills the window, the others wait; again to undo |
| leader `ctrl`+arrow / `alt`+arrow | Move the pane's edge 1 / 5 cells |
| leader `c` | A new window |
| leader `n` / `p` / `tab` | The next / previous / last window |
| leader `1` to `9` | Window 1 to 9 |
| leader `&` | Close the window (every pane in it) |
| leader `<` / `>` | The window changes places (and numbers) with the one before / after it |
| leader `r` | Read `pitter.conf` again |
| leader `pageup` | Scroll the pane back a page |
| leader `/` | Find in the pane (11.6) |
| leader `[` | Copy mode: select and copy with the keyboard, vi's keys (11.6) |
| leader `y` | Copy the pane's selection to the clipboard |
| leader `i` | Keys to the pitter inside this pane, or to this one (11.8) |
| leader `m` | The menu (11.10) |
| leader `?` | The Help: every key as bound now, the mouse, copy mode (11.10) |
| leader leader, or leader `a` | Send the leader key itself to the program |
| leader then any other key | Nothing (both are dropped) |

Direct chords, for terminals that report them (patter, kitty, ghostty,
foot, WezTerm: pitter turns on the kitty keyboard protocol's first flag
in your terminal and encodes keys again for each program):

| Keys | What they do |
|---|---|
| `ctrl+shift+d` / `ctrl+shift+e` | Split right / down |
| `ctrl+shift+w` | Close the pane |
| `ctrl+shift+t` | A new window |
| `ctrl+shift+]` / `ctrl+shift+[` | The next / previous pane |
| `ctrl+shift+enter` | Zoom |
| `shift+pageup` / `shift+pagedown`, `shift+home` / `shift+end`, `ctrl+shift+up` / `down` | Scroll the pane, as patter does |
| `ctrl+shift+z` / `ctrl+shift+x` | The previous / next prompt (OSC 133), as patter |
| `ctrl+shift+c` / `ctrl+shift+a` / `ctrl+shift+f` | Copy, select all, find, as patter |
| `ctrl+shift+o` | Keys to the pitter inside this pane, or to this one (11.8) |

pitter also binds `cmd+d`, `cmd+shift+d`, `cmd+w`, `cmd+t`, `cmd+]`,
`cmd+[`, `cmd+shift+enter`, `cmd+1` to `cmd+9`, `cmd+c`, `cmd+a`,
`cmd+f`, `cmd+up` / `cmd+down` (scroll a line), `cmd+shift+up` /
`cmd+shift+down` (the prompts). Only patter sends Cmd to a program, and
only to one that asks, as pitter does (11.8); these work on every
system, so patter on a Mac reaches a pitter over ssh on Linux.

### 11.3 Commands for bindings and the command line

`split_right`, `split_down`, `close_pane`, `focus_left`, `focus_right`,
`focus_up`, `focus_down`, `next_pane`, `previous_pane`, `last_pane`,
`new_window`, `next_window`, `previous_window`, `last_window`,
`select_window N`, `kill_window`, `swap_window_left`,
`swap_window_right`, `zoom`, `resize_left N`,
`resize_right N`, `resize_up N`, `resize_down N` (cells, default 1),
`rename_window name` (empty: named by its program again),
`rename_session name`, `detach`, `kill_session`, `send_leader`,
`reload_config`, `scroll_page_up`, `scroll_page_down`, `scroll_line_up`,
`scroll_line_down`, `scroll_top`, `scroll_bottom`, `previous_prompt`,
`next_prompt`, `clear_scrollback`, `reset`, `copy`, `select_all`,
`find`, `copy_mode`, `toggle_inner`, `paste_selection` (pitter's last
selection, what a middle click pastes, into the pane), `menu`, `help`,
`about` (11.10), and `none` (in a binding:
removes a default: a single key bound to `none` goes to the program
again; a leader sequence bound to `none` is still taken, and does
nothing). On the command line `-` and `_` are the same.

### 11.4 pitter.conf

`$XDG_CONFIG_HOME/pitter/pitter.conf` (else
`~/.config/pitter/pitter.conf`; on macOS also
`~/Library/Application Support/pitter/pitter.conf`), or `-f file` when the
server starts. The format is `patter.conf`'s (section 3). Mistakes are
shown in the status row of each terminal that attaches, and by `pitter
reload-config`; the rest of the file still applies. A mistake never ends
the server, at a reload either: there a line with a mistake keeps its
setting's value in use (the message says so), and a file that cannot be
read changes nothing.

| Setting | Default | What it does |
|---|---|---|
| `leader` | `"ctrl+a"` | The key that starts the bindings of several keys: one key, written in one word (`"ctrl+b"`; the space key is `"ctrl+space"`). A blank in it is a mistake, and the default stays |
| `status` | `"bottom"` | The status row: `"bottom"`, `"top"` or `"off"` |
| `shell` | `""` | The program new panes run (`""`: your login shell) |
| `scrollback_lines` | `10000` | History per pane |
| `osc52` | `"copy"` | `"copy"`: programs' clipboard stores reach your terminal; `"off"`: dropped |
| `mouse` | `true` | pitter takes the mouse (11.5); `false`: your terminal keeps it, and the active pane's program gets it if it asks |
| `copy_on_select` | `false` | A selection made with the mouse also goes to the clipboard, not only to the primary selection |
| `word_separators` | patter's | What ends a word for a double click |
| `wheel_lines` | `3` | Lines the wheel scrolls a pane per notch, a whole number from 1 to 100 (its scrollback, copy mode, and the arrows sent to a full-screen program); a program that takes the mouse gets the wheel itself |
| `escape_time` | `20` | Milliseconds, 0 to 2000, a lone ESC (or ESC and one character) may be the start of a key's sequence before it is the Escape key (or Alt and that key). Only that waits: a sequence already begun is completed by what arrives next, however late. Terminals that report keys in the kitty protocol (patter, kitty) never send a lone ESC; `0` suits a terminal on this machine |
| `term` | `""` | `TERM` for programs in panes (`""`: `patter` if its entry is installed, else `xterm-256color`) |
| `terminal_colors` | `"auto"` | What your terminal can show: `"auto"` (from `TERM`, `COLORTERM` and what the terminal says it is when pitter asks: patter, a pitter around this one, kitty, WezTerm, foot, ghostty, contour, iTerm2 and xterm get 24-bit colours even over ssh), `"truecolor"`, `"256"` or `"16"` |
| `renumber_windows` | `false` | After a window closes, the others are numbered again from 1 |
| `include` | | Another file's settings, read at that point (a theme): a name relative to this file's directory, `~/...`, or a list. `leader` must be in the main file. Each file is a regular file of at most 1 MiB, included files nest four deep at most, and a load reads 64 files at most; on a reload, a file that cannot be read keeps the values it gave |

`[keybindings]` binds keys to commands: `"leader v" = "split_right"`,
`"ctrl+shift+d" = "none"`, `"leader m" = "select_window 3"`,
`"alt+l" = "next_window"`, `"ctrl+t" = "new_window"`. `leader` stands
for the leader key. A capital letter by itself is Shift and the letter,
as in tmux: `"leader D"` is typed leader, Shift+D, and is not the binding
of `"leader d"`. On macOS, Alt chords (`alt+l`) need patter's
`macos_option_as_alt` (else Option types characters). The leader cannot
be bound alone (`"ctrl+a" = ...` with the leader Ctrl+A): it would hide
every `leader ...` key, so it is reported as a problem and not bound;
bind `"leader leader"` instead.

After a reload, a new `shell`, `scrollback_lines` or `term` applies to
panes made from then on; everything else (the keys, the colours, the
status row, `osc52`, the mouse) applies at once, in every pane.

**Colours.** `[colors]` sets what pitter draws and the panes' own
colours. A colour is `"#rrggbb"`, a palette number `0` to `255` (or
`"colour136"` as tmux writes it), a name (`"red"`, `"bright_blue"`), or
`"default"` (your terminal's own). In a terminal with fewer colours,
pitter draws the nearest.

| Entry (`_foreground`, `_background`) | What | Default |
|---|---|---|
| `status` | The status row | `0` on `2` (black on green) |
| `window` | The windows' names in it | the status row's |
| `current_window` | The current window's name (bold) | the windows' |
| `message` | Messages and the find prompt | the status row's |
| `divider` | Dividers | the terminal's |
| `active_divider` | Dividers along the active pane | `2` on the terminal's |
| `selection` | A selection | reverse video |
| `find`, `find_current` | Matches of the find prompt; the current one | `0` on `3`; `15` on `1` |
| (none: `foreground`, `background`) | The panes' default colours, and what a program that asks is told (OSC 10, 11: vim picks `background=dark` by it) | the terminal's |
| `inactive` | The same for the panes but the active one | the panes' |
| `menu` | The menu, Help and About | the panes' |
| `menu_selected` | The menu's selected entry | the status row's |
| `menu_border` | Their edges | the active divider's colour on the menu's |

Themes go well in a file of their own, with `include`: two are in
pitter's source tree, `docs/pitter-themes/solarized-dark.conf` and
`solarized-mix.conf` (dark panes, a light status row); `Patter.app` does
not carry them. Copy one next to `pitter.conf` and add `include =
"solarized-dark.conf"`.

### 11.5 The mouse

With `mouse = true`, pitter asks your terminal for presses and drags:

- **A click** in a pane makes it active (and reaches its program if it
  asked for the mouse, in its own cells).
- **Dragging a divider** moves it. The drag ends when the button is let
  go, on the status row too, and when the window under it changes (a
  key, another terminal on the session).
- **The wheel** over a pane: to its program if it asked for the mouse;
  arrows on the alternate screen (less, vim); otherwise it scrolls the
  pane's history (any key returns to the live screen). A notch is
  `wheel_lines` lines or arrows (3).
- **A click on a window's name** in the status row chooses it (not
  while the find prompt covers the row).
- **Selecting text** in a pane, as in patter: drag to select (the cells
  pressed and released are both in), double click for a word, triple
  click for the line, Alt+drag for a block (both corner columns are in,
  whichever way the drag goes), Shift+click to extend (a selection made
  with copy mode's keys is extended from its own start); dragging past
  the pane's top or bottom scrolls its history. A program that asked for the mouse gets
  it instead. The selection shows in reverse video and stays inside its
  pane. On release, also on the status row or over another pane, it goes
  to your terminal's primary selection (and to its clipboard with
  `copy_on_select`) through OSC 52, so your terminal
  must allow programs to set the clipboard (patter does by default; in
  xterm `allowWindowOps`, in kitty `clipboard_control`).
- **The right button**, or **Ctrl+click** (a Mac without a mouse),
  opens the menu where it was pressed (11.10), on a pane or on the status
  row; when the pane's program asked for the mouse, it gets the click and
  Shift with it opens the menu.
- **The middle button** pastes pitter's last selection into the pane
  (pitter cannot read your terminal's clipboard; paste that with your
  terminal's own paste key).
- **Shift** takes the mouse back from a pane's program, as in patter:
  Shift+drag selects in the pane. pitter asks your terminal for Shift
  (XTSHIFTESCAPE) to see it; patter and xterm give it. In other
  terminals Shift+drag is still the terminal's own selection, across
  panes and dividers; with `mouse = false` it is in patter too.

With `mouse = false` the active pane's program alone gets the mouse, if
it asked. A drag that began in the pane and leaves it, and the button's
release outside it, are reported at the pane's edge, so the program is
not left with a button held.

### 11.6 Copy, select all, find, links

- **Copy** (`ctrl+shift+c`, leader `y`) sends the selection to your
  terminal's clipboard (OSC 52). **Select all** (`ctrl+shift+a`) selects
  the pane's whole history and screen.
- **Find** (`ctrl+shift+f`, leader `/`) opens a prompt in the status row
  (on the last row if there is none) for the active pane. Typing
  searches as you type: without capitals, case is ignored. Matches show
  yellow; the current one red, with its number at the right (`3/7`), and
  the pane scrolls to it. Enter or Up goes to the next older match,
  Shift+Enter or Down to the next newer; Backspace and `ctrl+u` edit; a
  paste adds its first line; Escape closes the prompt, and so does its
  pane leaving the view (another window, another pane zoomed).
- **Copy mode** (leader `[`; tmux's, with `mode-keys vi`) selects and
  copies with the keyboard. A cursor starts where the program's is, and
  moves over the screen and the history with vi's keys; the view follows
  it, and `[3/120]` at the pane's top right says how many lines back the
  view is, of how many. While the program prints, the view stays on the
  text it showed (as in tmux), and the cursor and a selection being made
  stay on theirs; where there is no history to keep it in (the alternate
  screen, `scrollback_lines = 0`) the text scrolls away under the view.
  Keys go to copy mode, not to the program, until it ends; the leader's
  keys still work, and so does the mouse. The wheel scrolls copy mode's
  view, never the program (on the alternate screen there is nothing to
  scroll); a paste ends copy mode and goes to the program.

  | Keys | What they do |
  |---|---|
  | `h` `j` `k` `l`, arrows | A cell left, a line down, up, a cell right |
  | `w` `b` `e`, `W` `B` `E` | The next word, the word's start, its end (the capitals: words between blanks). After the last word, `w` goes to its end and `e` stays |
  | `0` / `^` / `$`, `home` / `end` | The line's start / first character / last character |
  | `H` / `M` / `L` | The view's top / middle / bottom line |
  | `g` / `G` | The top of the history / the bottom of the screen |
  | `ctrl+u` / `ctrl+d` | Half a page up / down |
  | `ctrl+b` / `ctrl+f`, `pageup` / `pagedown` | A page up / down |
  | `ctrl+y` / `ctrl+e` | The view a line up / down (the cursor stays) |
  | a number first | That many times (`5j`) |
  | `v` / `space` | Select from here, cell by cell (`v` again: no selection) |
  | `V` | Select whole lines |
  | `ctrl+v` | Select a rectangle |
  | `o` | The cursor to the selection's other end |
  | `y`, `enter` | Copy the selection (clipboard and primary selection) and leave |
  | `/` / `?` | Search down / up: a prompt, Enter goes to the match |
  | `n` / `N` | The next match the same way / the other way (wrapping) |
  | `escape` | Drop the selection; without one, leave |
  | `q`, `ctrl+c` | Leave |

  Leaving returns the view to the bottom.
- **Links**: URLs in a pane's text (`https://`, `http://`, `file://`)
  reach your terminal as OSC 8 links, as programs' own links do, so it
  can open them (in patter: Cmd+click on macOS, Ctrl+click elsewhere).

### 11.7 How it behaves

- **Sessions** are named `0`, `1`, ... unless named with `-s`; windows are
  numbered from 1, the lowest free number. A pane closes when its program
  exits (a background job left behind does not keep it, as in patter);
  a window closes with its last pane, a session with its last window, the
  server with its last session.
- **The status row** shows `[session]`, then each window as
  `number:name`: `*` the current one, `-` the one before, `Z` zoomed. A
  window is named by its active pane's title (OSC 2), else its program,
  unless renamed. Names are cut to 24 columns, and shorter when the
  windows do not fit; if they still do not, those around the current
  one are shown, with `<` and `>` where more are: the current window is
  always there. Messages and the leader waiting show at the right end,
  in the room the windows leave (half the row at least).
- **Dividers** are lines one cell wide; those along the active pane are
  green. A new pane takes half the pane it splits; dividers keep their
  proportion when the window is resized.
- **New panes** start in the directory of the program in the pane they
  come from (the session's starting directory if it cannot be known).
- **Size**: a session takes the size of the terminal that typed into it
  or attached last. In a smaller terminal it shows the top-left part; in a
  bigger one, dots where it ends. Each terminal has its own status row.
  A size beyond 2000 columns or 1000 rows is cut to that.
- **What passes through** to your terminal: the active pane's title, the
  bell, clipboard stores (OSC 52, if your terminal allows them), the
  cursor's shape (a program that sets none shows your terminal's own),
  links (OSC 8). The active pane's kitty keyboard flags
  are set in your terminal (with the first flag always on), so keys reach
  the program as it asked. A terminal that is behind (a slow link) gets
  one bell however many rang, and the last clipboard store of each kind.
  A link whose address is longer than 2083 bytes is drawn without the
  link, and so are links past 256 KiB of addresses in one frame (they
  get theirs in a later frame).
- **Keys pitter takes** (a binding's, the leader and the key after it,
  those typed in copy mode or at the find prompt) do not reach the
  program, and neither do their releases, for a program that asked for
  releases.
- **Focus**: a program that asked for focus reports (mode 1004) is told
  when its pane becomes active or stops being it, also when it becomes
  active because the pane or window before it was closed.
- **Your terminal while attached**: pitter places every cell itself, so
  it turns your terminal's line wrapping off (a character your terminal
  draws wider than pitter counts, an ambiguous-width one in a terminal
  set for East Asian text, then cannot push text into the next row) and
  on again when it leaves. A full redraw also puts right what was left
  on before pitter: the line-drawing character set, insert mode, origin
  mode, a scroll region, a link left open. Leaving restores the
  terminal (the main screen, the title, the keyboard and mouse modes),
  also when the client is ended with `SIGTERM` or `SIGHUP`
  (`[terminated]`) or its input ends (`[lost terminal]`).
- **Pastes** are bracketed by your terminal and checked again for the
  program: control characters are removed (as patter does).
- **Colours** are sent as your terminal can show them: truecolor when
  `COLORTERM` is `truecolor` (or the terminal is known to have it), else
  the nearest of 256 or 16 colours.
- **Programs in a pane** see `TERM=patter` if the entry is installed
  (else `xterm-256color`), `TERM_PROGRAM=pitter`, and `PITTER` (the
  socket, the server's process id, the session, the pane). Attaching to a
  session of the same server from inside one is refused.
- **The socket** is `$XDG_RUNTIME_DIR/pitter/<name>`, else
  `/tmp/pitter-<uid>/<name>`. The directory must be yours alone (mode
  0700); pitter refuses one that is not. A socket's path must be shorter
  than about 100 bytes. A server holds a lock on `<socket>.lock` beside
  it for as long as it runs (the file stays afterwards), so of several
  started at once one serves and the others find it. Only the socket of
  a server that is gone is replaced; a `-S` path that is some other
  file is refused, not removed.
- **The server** keeps nothing open of the terminal or the program that
  started it, and raises its own limit on open files towards the hard
  limit (each pane takes several; at most 10240 on macOS, 65536
  elsewhere); programs in panes keep the limit it was started with.
- **Speed**: pitter reads a program's output as fast as patter does and
  sends your terminal only what changed on screen, at most 60 frames a
  second, so `cat` of a big file is as quick as without it (a slow
  terminal or ssh link skips frames; it never slows the program). A
  typed key shows at once, about 1 ms later than without pitter.

### 11.8 patter's keys, and a pitter in a pitter

**In patter, patter's keys act on the active pane.** pitter asks patter
for its session keys (section 4's exception): Cmd+F (Ctrl+Shift+F) finds
in the pane, Cmd+C copies the pane's selection, Cmd+A selects the pane's
history, Shift+PageUp, Cmd+Up and the like scroll the pane,
Cmd+Shift+Up / Down jump between its prompts. The Cmd chords of 11.2
work too. Paste, new window and the font sizes stay patter's. After
detaching, patter has its keys back. With `key_passthrough = false` in
`patter.conf`, patter keeps them all (use the leader's keys and the
`ctrl+shift` chords).

**A pitter in a pane** (on another machine over ssh, or here): the outer
pitter sees that the program in the pane asked for its keys and passes
its own chords on: `cmd+d`, `ctrl+shift+d`, `cmd+f` ... act on the
inner pitter, at any depth. Its status row says `keys: inner` at the
right end.

- **The leader's keys stay the outer pitter's.** The leader typed twice
  sends it in: `ctrl+a ctrl+a d` detaches the inner one.
- **`ctrl+shift+o`** (leader `i`, `toggle_inner`) keeps the chords in the
  outer pitter for that pane (`keys: here`); again to give them back.
- **Copy** with a selection the outer pitter made in that pane stays
  the outer pitter's.
- **A click on another pane** of the outer pitter leaves the inner one:
  keys follow the active pane.

### 11.9 Coming from tmux

pitter's configuration is not tmux's, but most of a tmux file has an
equivalent. An example, setting by setting:

| tmux | pitter.conf |
|---|---|
| `set -g prefix C-a`, `bind C-a send-prefix` | the default (`leader = "ctrl+a"`; leader twice sends it) |
| `bind r source-file ~/.tmux.conf` | the default (leader `r`) |
| `set -sg escape-time 0` | `escape_time = 0` |
| `set -g base-index 1`, `pane-base-index 1` | the default (windows from 1; panes are `%N`) |
| `set -g renumber-windows on` | `renumber_windows = true` |
| `setw -g aggressive-resize on` | the default: a session takes the size of the terminal that used it last |
| `bind-key -n C-t new-window` | `"ctrl+t" = "new_window"` |
| `bind t new-window`, `bind w kill-window` | `"leader t" = "new_window"`, `"leader w" = "kill_window"` |
| `bind-key -n M-l next-window`, `M-h previous-window` | `"alt+l" = "next_window"`, `"alt+h" = "previous_window"` |
| `bind-key -n M-1 select-window -t 1` ... `M-0 ... -t 10` | `"alt+1" = "select_window 1"` ... `"alt+0" = "select_window 10"` |
| `bind M-Left swap-window -t -1`, `M-Right ... +1` | the default leader `<` / `>`, or `"leader alt+left" = "swap_window_left"` (that replaces resizing by 5) |
| `bind h select-pane -L` (and `j`, `k`, `l`) | the default |
| `set -g mouse on` | the default (`mouse = true`) |
| `set -g default-terminal "tmux-256color"` | `term = "tmux-256color"` (default: `patter`) |
| `set -ga terminal-overrides ",xterm:Tc"` | `terminal_colors = "truecolor"` (rarely needed: pitter asks the terminal) |
| `set-option -g set-clipboard off` | `osc52 = "off"` (programs' copies); pitter's own copies always go to the terminal |
| `set -g default-shell /usr/local/bin/slosh` | `shell = "/usr/local/bin/slosh"` |
| `source ~/.tmux/solarized.rgb.dark` | `include = "solarized-dark.conf"` |
| `status-style`, `window-status-style`, `window-status-current-style`, `message-style`, `mode-style`, `pane-border-style`, `pane-active-border-style`, `window-style`, `window-active-style` | `[colors]`: `status_*`, `window_*`, `current_window_*`, `message_*`, `selection_*`, `divider_*`, `active_divider_*`, `inactive_*` and `foreground` / `background` |
| `setw -g mode-keys vi` | copy mode (leader `[`) always has vi's keys (11.6); `v` selects (tmux's `space`, which works too), `y` copies |
| `set -g status-keys vi` | no equivalent: pitter has no command prompt (its find prompt edits as patter's) |
| `display-panes-colour`, `clock-mode-colour` | no equivalent: pitter has neither |
| `bind ? list-keys`, `display-menu` (the right click) | the default: leader `?` is the Help, the right click and leader `m` the menu (11.10) |

### 11.10 The menu, Help and About

pitter draws them with characters over the panes, so they work in any
terminal, over ssh too.

**The menu**: a right click or Ctrl+click (on a pane or on the status row), or leader
`m` (in the middle of the terminal). It holds the everyday commands,
each with its keys as they are bound now (your own bindings included),
and the leader in its bottom edge:

- Copy, Paste Selection (pitter's last selection), Select All, Find,
  Copy Mode;
- Split Right, Split Down, Zoom Pane, Close Pane;
- New Window, Next Window, Previous Window;
- Clear Scrollback, Reset Terminal, Reload Configuration, Detach;
- Help, About pitter.

What cannot be done now is dim and passed over (Copy without a
selection, Paste Selection with none, Zoom with one pane, the next
window with one window); Zoom Pane reads Unzoom Pane while a pane is
zoomed. In a terminal smaller than 4 columns by 3 rows the menu, the
Help and About are not opened, and one already open closes. The
arrows, `j` `k`, Tab, Home, End and the pages move; Enter or Space runs
the entry; Escape or `q` closes the menu. With the mouse: point at an
entry and click it, or press the right button (or Ctrl+click), move onto the entry and
let it go; a press outside closes the menu; the wheel moves over the
entries. An entry acts on the pane the menu was opened on. A terminal
shorter than the menu scrolls it (▲ and ▼ in its edges say there is
more); in one narrower than the menu, keys that do not fit are cut
(`…`).

**The Help** (leader `?`, or the menu): the whole terminal, every
command with its keys as bound now (those without a key are left out),
the find prompt's keys, copy mode's, the mouse, the commands to run
from a shell, and what the commands written with an argument take
(`select_window`: a number). It scrolls with the arrows, `j` `k`, PageUp and PageDown
(also Space, `b`, `f`, Ctrl+U, Ctrl+D), Home and End (`g`, `G`), and the
wheel; `q` or Escape closes it. Long lines go on below.

**About pitter** (the menu; bind `about` for a key): the version, the
server (its process, how long it has run, its socket, the sessions,
windows and panes it holds), the configuration file in use, the leader,
`TERM` in panes, and this terminal: its size, the colours pitter draws
it in, whether it shows links, and what it said it is (its answer to
XTVERSION). Any key or click closes it; in a terminal too small for it,
it scrolls as the Help does.

From a shell, `pitter menu`, `pitter help` and `pitter about` open them
in the terminal that shows the session. Their colours are `menu`,
`menu_selected` and `menu_border` in `[colors]` (11.4). With
`mouse = false` the right button and Ctrl+click are the program's: use leader `m`.

