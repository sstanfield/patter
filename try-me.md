# Try me: what to test by hand

What the automated tests cannot check: windows, keyboards, input methods,
how it feels. Tick items off and write down anything odd (what you did,
what you expected, what happened); "felt slow" or "looked wrong" is useful
too. Decisions referred to (D-nn) are in `design/decisions.md`.

## Setup

```sh
cargo build --release -p patter
./target/release/patter                        # macOS: AppKit + Metal (the default)
PATTER_BACKEND=miniquad ./target/release/patter   # macOS: the old miniquad + OpenGL path, to compare
./target/release/patter --stats                # frame timings on stderr
patter --install-terminfo                      # once, so TERM=patter
```

The first start after a new build takes about 90 ms longer while macOS
compiles the shaders (cached after that). Nothing to report there.

## 1. The window (macOS)

- [ ] It opens in front with the keyboard focus. You can type at once,
      without clicking.
- [ ] The title follows the shell, and `printf '\e]2;hello\a'` sets it.
- [ ] Move the window, then type: it keeps taking input (the M4 bug).
- [ ] Resize by dragging an edge or corner. The text stays anchored top
      left, rows and columns follow, and there's no stretching, smearing or
      lag behind the edge (D-55). `stty size` agrees afterwards.
- [ ] Green button / full screen and back.
- [ ] Drag the window between a Retina screen and a non-Retina one (if you
      have both). The text changes pixel size but keeps its look, and the
      grid is right afterwards.
- [ ] Cmd+M minimizes, and clicking it in the Dock restores it with the
      contents intact. Leave output running while it's minimized (for
      example `while sleep 1; do date; done`): it's current when restored.
- [ ] Cmd+H hides; Cmd+Opt+H hides the others.
- [ ] Cmd+Q and the red close button both close patter (the shell exits).
      Cmd+W does nothing (there's no Close any more; it goes to the
      terminal).
- [ ] Child exits while minimized or hidden (`sleep 3; exit`, then
      minimize): the window goes away anyway.
- [ ] `patter -g 100x30`: `stty size` says `30 100`.

## 2. Drawing

- [ ] Colours: compare a theme or `ls --color` against the miniquad build
      (`PATTER_BACKEND=miniquad`) and iTerm2. Patter tags its output as
      sRGB (D-52). Say if one looks more right.
- [ ] Bold, italic, underline styles (`printf '\e[4:3mcurly\e[m \e[4:2mdouble\e[m \e[9mstrike\e[m\n'`),
      CJK (`echo 中文字`), box drawing (`tmux`, `htop`), Powerline symbols.
- [ ] Visual bell: `printf '\a'` flashes once.
- [ ] Floods: `cat` a big file, `yes | head -2000000`, `find /`. They stay
      responsive, Ctrl+C stops them quickly, and the screen isn't left
      half drawn.
- [ ] Idle: Activity Monitor shows patter at about 0% CPU with the shell
      idle, and also with the window hidden or minimized.
- [ ] Typing feels immediate: echo shouldn't wait for a frame (D-55 draws
      at once after a pause).
- [ ] Scrolling back with the trackpad and the wheel, and Shift+PageUp/Down.

## 3. Keyboard (macOS)

- [ ] Plain typing, Shift, key repeat (hold a key).
- [ ] Arrows, Home/End, PageUp/Down, Delete (forward), F1–F12, in a shell
      and in vim.
- [ ] Keypad digits and operators type once (not `55`); in vim, keypad keys
      work in insert mode.
- [ ] Ctrl chords: Ctrl+C, Ctrl+D, Ctrl+Z, Ctrl+R (shell history), Ctrl+A
      and Ctrl+E, Ctrl+[ (Escape). Ctrl+Space (set mark in emacs mode) only
      if macOS doesn't use it to switch input sources. Ctrl+Tab reaches the
      terminal (`cat -v` shows something, or tmux/vim bindings see it).
- [ ] Dead keys (D-53, new): with `macos_option_as_alt = "none"` (the
      default):
      - Option+e then e gives é; Option+u then u gives ü; Option+n then n
        gives ñ.
      - The accent shows underlined at the cursor while you're between the
        two keys.
      - Option+a gives å directly.
- [ ] Option as Alt: set `macos_option_as_alt = "both"` in the config.
      - Option+b and Option+f move by word in bash/zsh.
      - Option+e doesn't start an accent.
- [ ] One Option as Alt (D-56, new): `macos_option_as_alt = "left"`.
      - Left Option+b moves back a word.
      - Right Option+e then e still gives é.
      - With `"right"`, the other way round.
      - A binding like `"alt+enter" = "paste"` works with either Option key.
- [ ] Cmd+= / Cmd+- / Cmd+0 change the font size. Then click another app:
      the cursor still turns hollow (a font change once reset that).
- [ ] Cmd+N opens a new window (a new patter process).
- [ ] Cmd+Up and Cmd+Down scroll by a line.

## 4. Input methods (macOS, D-53, new)

Add an input source in System Settings → Keyboard → Input Sources
(Japanese Romaji, Pinyin – Simplified, or Korean 2-Set) and switch to it
from the menu bar, the Globe key, or Ctrl+Space (macOS's default
shortcut).

- [ ] Type `nihon` (Japanese) or `zhongwen` (Pinyin). The composition shows
      at the cursor, underlined, and the shell sees nothing yet.
- [ ] Space or the arrows bring up candidates. The candidate window opens at
      the cursor, not in a corner of the screen.
- [ ] Enter commits. The text appears in the shell, and that same Enter
      doesn't run the command; a second Enter does.
- [ ] Escape cancels the composition, and nothing is typed.
- [ ] Composition near the right edge of the window shifts left to fit.
- [ ] Commit something in vim's insert mode and in a tmux pane.
- [ ] Switch back to the US layout: plain typing and Ctrl chords as before.
- [ ] The emoji and symbol viewer (Ctrl+Cmd+Space or Globe+E) inserts what
      you pick. Try it straight after a shortcut (Cmd+= or
      Shift+PageUp, say): it must still type (D-53 fixed a case where it
      would not).

## 5. Focus (D-54, new)

- [ ] Click another app: the block cursor turns hollow. Click back: it's
      filled.
- [ ] Focus reports: run `printf '\e[?1004h'; cat -v`, switch away and
      back: `^[[O` and `^[[I` appear. Ctrl+C, then `printf '\e[?1004l'`.
- [ ] vim with `autoread`, or tmux with `focus-events on`, notices focus
      changes.

## 6. Clipboard

- [ ] Copy text in another app, Cmd+V in patter: pasted as is (Unicode too,
      several lines). In bash or zsh, bracketed paste doesn't run lines as
      you paste.
- [ ] OSC 52 (on by default as `osc52 = "copy"`):
      `printf '\e]52;c;%s\a' "$(printf 'from patter' | base64)"`, then paste
      in another app.
- [ ] Copying a selection with the mouse comes in M5 (not yet).

## 7. Programs

Each should look and behave as it does in iTerm2:

- [ ] vim / nvim (syntax colours, splits, `:terminal` in nvim)
- [ ] less, man
- [ ] htop / btop
- [ ] tmux (status line, splits, resizing the window)
- [ ] ssh to a Linux box (TERM=patter there needs the entry: run
      `infocmp patter | ssh host tic -x -`, or use `term = "xterm-256color"`)
- [ ] fish, zsh with a fancy prompt
- [ ] `git log --graph --color`, `cargo build` output
- [ ] vttest: go through the screens and note which pass (M4 acceptance;
      record in `design/decisions.md`)

## 8. The miniquad fallback (macOS)

- [ ] `PATTER_BACKEND=miniquad`: opens, types, resizes and quits as before.
      Dead keys and input methods aren't expected to work there; keypad
      digits still type once.

## 9. Linux / X11 (the rest of the M4 day of use)

- [ ] Builds and runs. Idle CPU isn't 0% yet (miniquad can't be woken from
      another thread, tf-updates.md M-1): note the figure.
- [ ] `cargo run -p patter-render-miniquad --example check`: says
      "all scenes match". If not, send the output and the images it names.
- [ ] Keypad digits type once; arrows and Ctrl chords as on macOS.
- [ ] Focus (D-54, new on X11): the cursor turns hollow when another window
      has focus. Also check the cursor doesn't go hollow just from moving
      the window.
- [ ] Clipboard: Ctrl+Shift+C/V with other X11 apps.
- [ ] Wayland (`PATTER_BACKEND=wayland`): starts and types. No focus events
      expected there.
- [ ] Throughput against alacritty: `time cat bigfile` in each (the plan
      wants patter within 1.5×).

## What to send back

For each problem: the item, what happened, and the output of
`patter --stats` if it's about speed. For input methods, which input
source you used.
