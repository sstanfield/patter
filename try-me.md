# Try me: what to test by hand

What the automated tests cannot check: windows, keyboards, input methods,
how it feels. Tick items off and write down anything odd (what you did,
what you expected, what happened); "felt slow" or "looked wrong" is useful
too. Decisions referred to (D-nn) are in `design/decisions.md`.

## Setup

```sh
cargo build --release -p patter
./target/release/patter                        # macOS: AppKit + Metal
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
- [ ] Resize by dragging an edge or corner. Rows and columns follow, and
      there's no stretching, smearing or lag behind the edge (D-55).
      `stty size` agrees afterwards.
- [ ] Reflow (M8, D-69, new): `ls -l /usr/bin | head -40` or a long
      `git log`, then narrow the window: long lines wrap onto the next row
      instead of being cut; widen it again and they join back, scrollback
      included (scroll up to check). Making the window taller brings back
      lines from scrollback. The prompt and cursor stay where your typing
      was. Full-screen programs (vim, htop) just redraw. A drag stays smooth
      with a full scrollback (10,000 lines)?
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
- [ ] With patter open, Apple menu → Log Out (or Restart), then Cancel in
      the system's countdown dialog. patter must not have stopped the log
      out: the countdown dialog appears at all. (A review fix: it used to
      cancel the log out and then quit anyway.)
- [ ] Child exits while minimized or hidden (`sleep 3; exit`, then
      minimize): the window goes away anyway.
- [ ] `patter -g 100x30`: `stty size` says `30 100`.

## 2. Drawing

- [ ] Colours: compare a theme or `ls --color` against iTerm2. Patter
      tags its output as sRGB (D-52). Say if one looks more right.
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

### Fonts (D-65, new)

- [ ] Bold and italic in the default font (Menlo) are Menlo's own faces
      now, not synthesized: `printf 'plain \e[1mbold\e[m \e[3mitalic\e[m \e[1;3mboth\e[m\n'`.
      Italic leans less and has its own shapes; bold is less smeared.
- [ ] CJK and Korean come from Hiragino and Apple SD Gothic Neo (were Arial
      Unicode): `echo 中文 日本語 あいう 한국어`. Say if a CJK font you'd
      rather have is missing.
- [ ] Symbols Menlo lacks (`echo '★ ✓ ⌘ ⇒ ∀'`) come from Apple Symbols.
- [ ] An `.otf` font works now: e.g. `font = "Source Code Pro"` if you have
      the OpenType build installed, or any `.otf` from `patter --list-fonts`.
- [ ] Colour emoji (M7, D-66, new): `echo '😀 ❤️ 👍 🦀 🎉 ✅'` in colour;
      `echo '❤ ☺ ©'` stays text, in the text colour. On coloured and
      selected backgrounds they keep their colours. Sizes look right next
      to text?
- [ ] Emoji sequences (D-67, D-76 new): `echo '🇺🇸 👍🏽 👨‍⚕️ ❤️‍🔥 1️⃣ 🏳️‍🌈'`
      shows six emoji, each two cells, with or without mode 2027. From
      the emoji picker (Ctrl+Cmd+Space), skin tones (👍🏽, 👩🏽‍💻) are one
      emoji, no swatch after (your report). In Claude Code's input the
      cursor lines up after them; in zsh it may be two cells off (zsh
      counts 4), as in iTerm2.
- [ ] Claude Code's bullets ⏺ show as dots in the text colour (were
      boxes): `echo '⏺ ⏵ ⏸ ⏻'`. They come from STIX Two Math.
- [ ] The Unicode test page (M7 acceptance, D-68): `cat tests/unicode/test-page.txt`,
      then `printf '\e[?2027h'; cat tests/unicode/test-page.txt`. Compare
      with `tests/golden/unicode_page.png` and `unicode_page_2027.png`
      (drawn with the test fonts, so the shapes differ; the layout and the
      `|` at each line's end shouldn't). **On X11 too**, with Noto Color
      Emoji installed: this is the Linux half of M7's acceptance.
- [ ] With a Nerd Font's symbols installed (Symbols Nerd Font, or a patched
      font), the Nerd line shows a branch, a lock and round separators.
- [ ] Memory: Activity Monitor shows patter around 80 MB with Latin text,
      a little more only after CJK has been on screen (fallback fonts load
      when first needed). After an emoji, about 95 MB: font files are
      mapped, not read (D-139; it was 295 MB).

### Configuration reload (M9, D-74, new)

- [ ] Change a colour or the font size in `patter.conf`, then right click,
      Reload Configuration: it applies at once. The same with
      `pkill -USR1 patter`.
- [ ] Your shell's Solarized palette (OSC 4) survives a reload.
- [ ] A mistake in the file during a reload shows the problems window and
      leaves the rest working.

### Links (M9, D-73, new)

- [ ] `echo 'see https://example.com/a(b). and file:///etc/hosts'`: hold
      Cmd (Ctrl on Linux) and point at each: underlined (without the full
      stop), hand pointer; click opens. Release the key: the underline goes.
- [ ] `ls --hyperlink=auto` (GNU ls) or `printf '\e]8;;https://example.com\e\\link\e]8;;\e\\\n'`:
      the same for hyperlinks; right click on one: Open Link.
- [ ] In vim with `set mouse=a`, Cmd/Ctrl+click on a URL opens it instead
      of moving vim's cursor; a click without the key still goes to vim.
- [ ] (new, D-78) File links open only what cannot run. In a scratch
      directory: `echo hi > note.txt; printf '#!/bin/sh\necho ran\n' >
      run.command; chmod +x run.command`, then
      `printf '\e]8;;file://%s/note.txt\e\\note\e]8;;\e\\ \e]8;;file://%s/run.command\e\\looks harmless\e]8;;\e\\\n' "$PWD" "$PWD"`.
      Cmd/Ctrl+click on `note`: your editor opens it. On `looks harmless`:
      the Finder shows `run.command` selected (Linux: the folder opens);
      nothing runs.
- [ ] (new, D-81) Where a link leads shows before you click:
      `printf '\e]8;;https://evil.example/login\e\\https://bank.example\e]8;;\e\\\n'`,
      hold Cmd (Ctrl on Linux) and point at it: a light line over the
      bottom row (the top row if the link is in the lower half of the
      window) reads `https://evil.example/login`; it goes when you
      release the key. Right click on the link: the line shows while the
      menu is open. On the `looks harmless` link above it reads the
      file's path and "(shown, not opened)". Is it easy to
      notice, and out of the way?
- [ ] (new) A link to a file on another machine is only named:
      `printf '\e]8;;file://elsewhere/etc/hosts\e\\remote\e]8;;\e\\\n'`,
      Cmd/Ctrl+click: a message "A file on another computer".

### After the third review (2026-12-01, new)

- [ ] Pasting text with control characters cannot run anything (D-79):
      `printf 'echo one\003echo BROKE-OUT\n' | pbcopy` (Linux: `xclip
      -selection clipboard`), paste at a zsh or bash prompt: the line
      `echo oneecho BROKE-OUT` waits at the prompt; nothing ran.
- [ ] Start Patter.app from the Finder or the Dock: `locale` shows a UTF-8
      locale, and `ls` in a directory with accented or Asian file names
      shows them (it showed `?`).
- [ ] At a prompt, `cat`, type `é`, Backspace, `ok`, Enter: `ok` comes
      back (not `?ok`). Ctrl+D ends cat.
- [ ] A status line keeps its history: `sudo apt install` something with
      the progress bar (Linux), or
      `printf '\e[1;%dr' $((LINES-1)); seq 200; printf '\e[r'`: scrolling
      back shows the numbers that went off the top.
- [ ] Right-click, Clear Scrollback and Reset Terminal while output
      streams (`yes | head -100000 | nl`): no stray bits of escape
      sequences appear.
- [ ] `patter -e vim`: closing the window asks first. `patter -e zsh`
      does not.
- [ ] Started from a tmux pane, `tmux` inside patter starts without the
      "sessions should be nested" complaint, and `echo $TMUX` is empty.
- [ ] `patter -g 100x30 -c work`, then New Window: also 100×30 (and on
      Linux in the same window class).

### Prompt marks (M9, D-72, new)

- [ ] With the zsh or bash lines from the manual (section 3, "Jumping
      between prompts"), or fish 4: run a few commands with long output,
      then Cmd+Shift+Up (Ctrl+Shift+Z) steps back prompt by prompt, and
      Cmd+Shift+Down (Ctrl+Shift+X) forward and finally to the live screen.
- [ ] Still right after making the window narrower (reflow).
- [ ] After `clear` (or Ctrl+L), the jumps go only to real prompts.

### Kitty keyboard protocol (M9, D-71, new)

- [ ] In neovim, map `<C-i>` and `<Tab>` to different things
      (`:nnoremap <C-i> :echo "ctrl-i"<CR>` and `:nnoremap <Tab> :echo "tab"<CR>`):
      each key does its own. Same in helix if you use it.
- [ ] After quitting neovim (or killing it with `kill -9` from another
      window), the shell still types normally and Ctrl+C still works.
- [ ] fish 3.7+ (if you use it) and other kitty-aware programs keep working
      with Alt and Ctrl chords.
- [ ] macOS, in neovim's insert mode: Option+Backspace deletes a word and
      Option+Left/Right move by words (if your nvim maps them); Option+e e
      still types é (fixed in the after-M9 review).

### Packaging (M9, D-75, new)

- [ ] `packaging/macos/make-app.sh`, copy `target/release/Patter.app` to
      `/Applications`: starts from Spotlight and the Dock with its icon,
      the shell in your home directory; Cmd+N opens another window.
- [ ] `man ./docs/patter.1` reads well.
- [ ] Linux: `packaging/linux/patter.desktop` in
      `~/.local/share/applications/`: patter appears in the launcher, and
      its window groups with the launcher's icon in the dock or taskbar
      (window class `patter`).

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
      - Option+e then Return types ´ and then Return reaches the shell (a
        review fix: the Return was lost). The same with an arrow key or
        Ctrl+C after Option+e.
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

## 6. Selection, copy and paste (M5, new; D-57 to D-60)

Shortcuts below are macOS's; on Linux read Cmd+C/V/A as Ctrl+Shift+C/V/A.

- [ ] (new) The Linux keys work on macOS too: Ctrl+Shift+C / V copy and
      paste, Ctrl+Shift+A, F, N, Z/X, = and - as on Linux; Cmd+C/V still
      work.

Selecting:

- [ ] Drag selects. The highlight follows the pointer; a plain click selects
      nothing and clears the old highlight.
- [ ] Double click selects a word. `/usr/local/bin` and
      `https://example.com/a?b=c` select whole; `"quoted"` selects without
      the quotes. A double click on a space selects the run of spaces.
- [ ] Triple click selects the whole line, including the part soft-wrapped
      onto the next row (make a long line by narrowing the window).
- [ ] Double click then drag extends word by word; triple click then drag
      extends line by line.
- [ ] Shift+click extends the selection to the click.
- [ ] Option+drag (Alt+drag on Linux) selects a rectangle.
- [ ] Dragging past the top or bottom edge scrolls (faster further away)
      and keeps selecting into the scrollback. Just outside the edge it
      should be a steady crawl, about 20 lines a second, not a rush (a
      review fix). Holding the drag outside at the very top of the
      scrollback: CPU goes quiet (Activity Monitor).
- [ ] Wide characters (`echo 中文字`) are selected whole, even if you start
      or end in the middle of one.

Copying:

- [ ] Cmd+C copies, then paste in another app. Check:
      - lines end with exactly one newline;
      - there are no trailing spaces;
      - a soft-wrapped long line comes out as one line (no newline where
        it wrapped);
      - a rectangle comes out as one line per row.
- [ ] Cmd+A selects everything (scrollback and screen) and Cmd+C copies it.
- [ ] `copy_on_select = true` in the config: selecting alone puts it on the
      clipboard.

Keeping and dropping the selection:

- [ ] With `while sleep 1; do date; done` running below it, a selection
      higher up stays.
- [ ] Typing on a selected line (or `clear`) removes the highlight.
- [ ] Scrolling the view keeps it.

Pasting:

- [ ] Middle click pastes the last selection. On Linux/X11 this is the real
      PRIMARY: select in patter, middle-click in another X11 app, and the
      other way round. On macOS it's patter's own.
- [ ] Copy text in another app, Cmd+V in patter: pasted as is (Unicode too,
      several lines). In bash or zsh, bracketed paste doesn't run lines as
      you paste.
- [ ] A paste can't break out of bracketed paste. Copy text that tries
      to end the bracket and then run a command:
      `printf 'echo hi\e[201~echo pwned\n' | pbcopy` (Linux:
      `xclip -selection clipboard`). Cmd+V at a zsh or bash prompt: the text
      appears in the line editor but nothing runs until you press Enter, and
      `pwned` is never printed on its own.

OSC 52 (programs setting the clipboard):

- [ ] `printf '\e]52;c;%s\a' "$(printf 'from patter' | base64)"`, then paste
      in another app.
- [ ] tmux with `set -g set-clipboard on`, over ssh: copy in tmux's copy
      mode, then paste locally (M5 acceptance).
- [ ] Reading: with `osc52 = "copy-paste"`, `printf '\e]52;c;?\a'; cat -v`
      first asks (section 8), then shows `^[]52;c;<base64 of your
      clipboard>^[\`. With the default `"copy"`, nothing is shown.

## 7. The mouse in programs (M5, new; D-58)

- [ ] vim with `:set mouse=a`:
      - clicking moves the cursor;
      - dragging selects in visual mode;
      - the wheel scrolls;
      - Shift+drag makes a patter selection instead.
- [ ] htop: clicking a process selects it, and clicking column headers sorts.
- [ ] tmux with `set -g mouse on`: clicking switches panes, dragging a pane
      border resizes, the wheel enters copy mode.
- [ ] The pointer is an arrow over a program that has the mouse, and the
      I-beam while you hold Shift (and outside such programs).
- [ ] A mouse with back/forward side buttons: they do nothing in vim or
      tmux (they used to send stray clicks).
- [ ] Hold left and right buttons in tmux or vim and release them one by
      one: neither thinks a button is still held afterwards.
- [ ] less and man (no mouse mode): the wheel scrolls them (sent as arrows).
- [ ] At the shell prompt the wheel scrolls patter's scrollback.

## 8. Popups (M6, new; D-61 to D-64)

The menu's keys, Help and About (D-82, D-83, new; both platforms):

- [ ] `patter --version` prints one line: the version, `main` and the
      commit, the profile, the target, the build time and rustc. Right
      after a commit there is no `+` after the commit; with an edited
      source file there is.
- [ ] The menu always starts with Copy: dimmed with nothing selected (it
      is not highlighted, the arrow keys pass it, a click does nothing),
      normal with a selection.
- [ ] Each entry has its key at the right, dimmer: on macOS the Cmd ones
      (Cmd+C), on Linux Ctrl+Shift+C. Entries without a key (Clear
      Scrollback, Reload Configuration, Help) have none.
- [ ] Bind something (`"f5" = "reload_config"` under `[keybindings]`),
      Reload Configuration, open the menu again: F5 shows next to it.
- [ ] The whole menu fits a window of 80×24 without scrolling, wherever
      you open it: right click on the top row, the middle and the bottom
      row, at the left and right edges. Its top must never be cut off
      (it was, fixed in 0.2.1). In a window smaller than the menu
      (80×10) it starts at the top and scrolls.
- [ ] Help: a window with the keys, the search bar and the mouse, in two
      columns that line up. In an 80×24 window the title ends "(scroll
      for more)" and the wheel, arrows, Page Up/Down, Space, Home and End
      scroll it; nothing of that reaches the shell. Enter or Escape
      closes it. In a tall window all of it shows and the title has no
      hint.
- [ ] About patter: the version and build as `--version` has them, then
      Renderer (Metal and the GPU's name on macOS; OpenGL and the driver
      on Linux), Window (AppKit / X11 / Wayland, pixels, scale), Grid,
      Font, Scrollback, Program, TERM, Configuration. Are they right for
      your window? On Linux there is a `miniquad` row too:
      `0.4.11 (patter's copy)`.
- [ ] Copy in About, then paste somewhere: the same text. Close and
      Escape close without touching the clipboard.
- [ ] `echo $TERM_PROGRAM_VERSION` prints patter's version (it said
      0.1.0 before, whatever patter was).

Context menu:

- [ ] Right click opens the menu at the pointer; so does Ctrl+click on
      macOS. Copy is dimmed without a selection.
- [ ] Hovering highlights entries; arrows plus Enter choose; Escape and a
      click outside close it. That click must not reach the terminal: it
      must not start a selection or reach vim.
- [ ] Each entry does what it says: Copy, Paste, Select All, Find…,
      Clear Scrollback (scroll up afterwards: empty), Reset Terminal (after
      `printf '\e[31m'`: the colour goes), the font sizes, New Window.
- [ ] In vim with `set mouse=a`, right click goes to vim and Shift+right
      click opens patter's menu.
- [ ] Open Link: `printf '\e]8;;https://example.com\e\\link\e]8;;\e\\\n'`, right click on
      `link`, then Open Link opens the browser.

Search bar:

- [ ] Cmd+F (Ctrl+Shift+F) opens the search bar bottom right with the
      focus.
- [ ] Typing highlights every match on screen and scrolls to the newest.
- [ ] Enter steps to older matches, Shift+Enter to newer, wrapping round.
- [ ] Upper case makes the search case-sensitive.
- [ ] Escape closes it and the highlights go.
- [ ] While it's open, keys don't reach the shell (M6 acceptance): type in
      the bar, then check nothing appeared at the prompt.
- [ ] Cmd+V pastes into the bar; Cmd+A/C/X work in it.
- [ ] Output arriving while you search (`while sleep 1; do date; done`)
      keeps the highlights right.
- [ ] Typing or pasting CJK into the bar shows it (it was left out before:
      U-7, D-65).

Message windows:

- [ ] Run `vim` (or `sleep 100`), then Cmd+Q or the close button: "Close
      patter?" with Close / Cancel. Cancel keeps patter, Close quits. At an
      idle shell prompt it closes without asking.
- [ ] `confirm_multiline_paste = true`: copy three lines elsewhere, then
      paste into `cat`. patter asks, showing them; Paste sends, Cancel
      doesn't. Into zsh or bash (bracketed paste) it doesn't ask.
- [ ] `osc52 = "copy-paste"`: `printf '\e]52;c;?\a'; cat -v` asks once.
      Allow shows the clipboard; restarting and choosing Deny gives an
      empty answer. It doesn't ask again in the same window.
- [ ] A config file with a mistake (`bell = "loud"`) shows "Problems in
      patter.conf" at start.

Behaviour:

- [ ] Popups scale on Retina and stay sharp; fades are smooth.
- [ ] CPU is about 0% with a popup open and idle. The search bar's caret
      blinks, so a little there, as with other apps.
- [ ] Resizing the window with the search bar open keeps it bottom right.

## 9. Programs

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

## 10. The miniquad fallback (macOS)

Removed on 2026-12-03 (D-104, patter 0.4.0): macOS is the AppKit window
with Metal only, and `PATTER_BACKEND=miniquad` no longer exists. Nothing
to check here.

## 11. Linux / X11 (the rest of the M4 day of use)

- [ ] (new, D-102) patter now runs on its own copy of miniquad
      (`crates/patter-miniquad`), not the one from crates.io. Everything
      on Linux should be as before: start, type, resize, copy and paste,
      the middle-click selection. Say if anything differs.
- [ ] Builds and runs.
- [ ] (new, D-105, patter 0.4.1) Idle CPU: with the shell at its prompt,
      `top` shows patter at about 0%. The event loop on X11 now waits
      for events and for output; before, it drew a frame at the
      display's rate, idle or not. Note the figure.
- [ ] (new, D-105) Nothing is stale. Every draw now follows an event or a
      wake from another thread, so anything that used to be drawn only
      because the next frame came anyway would now show late, or not
      until you move the mouse. Output, the first frame and a child's
      exit were checked under Xvfb; these need you. Keep your hands off
      the mouse where it says so:
      - Typing echoes at once.
      - `for i in 1 2 3; do echo $i; sleep 1; done` with the mouse
        still: each number appears as it comes, one a second.
      - `cursor_blink = true`, then `printf '\e[1 q'` (a blinking
        block): the cursor blinks, evenly, with nothing else going on.
      - The visual bell: `sleep 2; printf '\a'` with the mouse still:
        the flash comes and ends by itself.
      - A selection drag follows the pointer; held past the top or
        bottom edge with the pointer still, it keeps scrolling.
      - Resizing the window redraws as it goes, and after the last
        step.
      - Popups: the context menu, the search bar (Ctrl+Shift+F) and
        About open, fade in, and close, each without a further key or
        mouse move; the search bar's caret blinks.
      - With an input method, if you use one: its candidates show and
        the chosen text arrives at once.

      - The window's title follows the shell or the program (new,
        D-106: it stayed "patter" on X11 and Wayland before):
        `printf '\033]2;hello\007'; sleep 3` shows "hello" in the title
        bar, the task list and `xprop WM_NAME _NET_WM_NAME`; vim shows
        the file's name.
      - Focus (new, D-108): click another window and back: the cursor
        goes hollow and solid again; in vim with `:set autoread` a file
        changed elsewhere reloads when patter gets the focus (DEC mode
        1004). Press a window-manager key chord (switch workspace and
        back, open its menu): the cursor does not flicker hollow while
        patter stays the window in use.
      - The keypad (new, D-109): with Num Lock on it types digits, in
        the shell and in fish or another program that uses the kitty
        keyboard protocol (there it sent codes the program did not
        know). With Num Lock off, 7 is Home, 1 is End, 9 and 3 page,
        the arrows move, 0 is Insert and the decimal key Delete; 5
        does nothing.
      - The window starts without libXi and shows no miniquad logo
        (new, D-107): where the window manager shows a window's own
        icon there is now none, or the launcher's if
        `patter.desktop` is installed. Say if you want patter's icon
        there.

      If anything is stale, say which, and try
      the same with `PATTER_BLOCKING=0 patter` (the old loop, which
      draws every frame): if it is right there, the new loop is at
      fault.
- [ ] `cargo run -p patter-render-miniquad --example check`: says
      "all scenes match". If not, send the output and the images it names.
      (Your first run had 18 scenes one level off; text blending changed
      to whole bytes, D-77, which made them exact. The check now has two
      more lines, `flash` and `flash_red`, for the visual bell: please run
      it once more.) It can now be run with no window on your screen,
      under a virtual display:
      `xvfb-run -a -s "-screen 0 1600x1200x24" cargo run -p patter-render-miniquad --example check`.
- [ ] (new, D-80: Linux's own code path, which macOS does not run) `cargo test -p patter-pty`
      passes; and by hand: `sleep 300 &` then `exit` in bash: the window
      closes at once (it used to stay until the sleep ended).
- [ ] (new) The visual bell (`bell = "visual"`, then `printf '\a'`) is a
      brief light flash; the desktop behind the window does not show
      through it.
- [ ] Keypad digits type once; arrows and Ctrl chords as on macOS.
- [ ] Focus (D-54, new on X11): the cursor turns hollow when another window
      has focus. Also check the cursor doesn't go hollow just from moving
      the window.
- [ ] Alt+Tab away and back, then drag in patter: a normal (not
      rectangular) selection. This was a review fix: Alt used to stay
      "held".
- [ ] The wheel scrolls three lines per notch, also on Wayland and with
      `PATTER_BACKEND=wayland` (a review fix: the speed came from the
      config, not the backend in use).
- [ ] Clipboard: Ctrl+Shift+C/V with other X11 apps.
- [ ] PRIMARY (D-59, new):
      - Select in patter, middle-click in another X11 app (xterm, a browser
        text field): you get the selection.
      - Select in another app, middle-click in patter: you get it.
      - Select in patter again: the other app's highlight goes away (it lost
        PRIMARY).
      - (new: changed by reading only, please try) Select a line in
        patter, then select a very large text in another app (a whole
        long web page), middle-click in patter: either that text or
        nothing, never the line selected in patter before.
      - Select more than 200 KB in patter (`seq 40000`, select all),
        middle-click in patter: it pastes (patter keeps what is too big
        to offer other programs).
- [ ] Wayland (`PATTER_BACKEND=wayland`), only if you use a Wayland
      desktop (sway, GNOME, KDE); all of this was run under a headless
      sway already, and by tests on CI: starts and types; idle CPU about
      0% (it waits by default now, D-120) and nothing stale; on another
      workspace and back, the window shows what happened meanwhile; its
      close button works while it is on another workspace; paste from
      and copy to other programs; dead keys and Compose (é, ©); a monitor
      with another scale (text sharp, the grid recomputed). Not run
      under sway (new, D-124, D-125): a floating window opens at the
      rows and columns asked for (`patter -g 100x30`); one wheel notch
      scrolls three lines, as on X11, and a touchpad scrolls smoothly; a
      touch screen, if there is one, selects as the mouse does.
- [ ] Throughput against alacritty: `time cat bigfile` in each (the plan
      wants patter within 1.5×).

After the review of the copy (2026-12-03, D-111 to D-122), on X11:

- [ ] Copy in patter, paste in a Qt or KDE program, in a GTK program and
      in xterm: the text arrives in each (they ask `TARGETS` first).
- [ ] Copy in another program, stop it (`kill -STOP`), paste in patter:
      the window is back within about a second and nothing is pasted;
      `kill -CONT` and paste again: the text.
- [ ] Type fast across a paste (Ctrl+Shift+V, then keys at once): no key
      is lost, and output keeps coming afterwards without moving the
      pointer.
- [ ] Copy a picture in another program after copying text in patter,
      paste in patter: nothing (not the older text).
- [ ] Paste something large from a browser (a long page, selected
      whole): all of it arrives.
- [ ] Hold a key, Alt+Tab away and back, press it again: under
      `kitty +kitten show-key -m kitty` it is a press, not a repeat.
- [ ] A click with AltGr held is a plain click.
- [ ] Drag a file from a file manager onto patter: the file manager
      shows it is not accepted (patter takes no drops).
- [ ] `DISPLAY=:99 patter` (no such server) from a console or ssh: one
      line saying no window could be opened, exit status 1, no panic.
- [ ] (new, D-121) Dead keys and Compose: with a layout that has dead
      keys (`setxkbmap us intl`), ' then e types é and ' then space a
      plain '; with a Compose key (`setxkbmap -option compose:ralt`),
      Compose o c types ©. Shells, vim and fish all get the composed
      character.
- [ ] (new, D-126) Copy something big in patter (`seq 3000000`, 23 MB, select
      all, Ctrl+Shift+C) and paste it in a browser's text box or
      another terminal: all of it arrives (it was refused over about
      16 MB, sent in pieces now). Select a very large text in a browser
      and middle-click in patter: it is pasted (it was nothing).
- [ ] (new, D-126) With patter open, change the desktop's scale (or
      `echo 'Xft.dpi: 192' | xrdb -merge`, then `xrdb -merge` back with
      your old value): patter's text grows or shrinks with it, the grid
      recomputed, without restarting.
- [ ] (new, D-126) About (right click, About) says X11 on X11, and
      Wayland under `PATTER_BACKEND=wayland` on a Wayland desktop.

## 12. pitter, the multiplexer (P3 to P7, new)

Build it: `cargo build --release -p pitter`. It runs anywhere; try it in
patter first, then in another terminal (Terminal.app or xterm), and over
ssh on the Linux machine. Commands and keys: manual section 11.

- [ ] `pitter` starts a shell in a session. Type, run `ls --color`, `vim`,
      `less`, `htop` or `top`: everything looks as it does without pitter
      (colours, wide characters, emoji, the cursor's shape in vim's insert
      mode).
- [ ] `ctrl+a d` detaches: `[detached (from session 0)]`, and the terminal
      is as before (no stray mouse reporting, the old title back, the
      screen you had before).
- [ ] `pitter ls` lists the session; `pitter attach` brings it back, as it
      was. Attach from a terminal of another size (a new window, or after
      resizing): the program redraws at that size.
- [ ] Resize the window while attached: the program follows.
- [ ] Close the terminal window while attached (or kill the client with
      `kill -9`): `pitter ls` still lists the session; attach again.
- [ ] `pitter new -s work` and `pitter attach -t work`; `pitter kill -t
      work` ends it. `exit` in the last session ends the server
      (`pitter ls` says `no server running`).
- [ ] `sleep 300 & exit` ends the session (`[exited]`).
- [ ] In vim or htop with the mouse on (`:set mouse=a` in vim): clicks and
      the wheel reach the program. With Shift held, a drag selects (in
      patter and xterm: pitter's selection in the pane, P6; in other
      terminals: the terminal's own).
- [ ] Paste a few lines (bracketed paste in the shell; in vim's insert
      mode): they arrive once, intact.
- [ ] `printf '\e]2;hello\a'` sets the window title; `printf '\a'` rings;
      an OSC 52 copy (`printf '\e]52;c;%s\a' $(printf hi | base64)`)
      reaches patter's clipboard.
- [ ] In a terminal without truecolor (macOS Terminal.app), colours look
      close (pitter sends the nearest of 256).
- [ ] Inside a pane, `pitter attach` says `already in a pitter session`.

P4 (splits, windows, status row, mouse, commands, `pitter.conf`):

- [ ] `ctrl+a %` and `ctrl+a "` split; the dividers join (`├`, `┤`, `┼`)
      and the ones along the active pane are green. `ctrl+a` arrows (or
      `h` `j` `k` `l`) move between panes; `ctrl+a z` zooms and back;
      `ctrl+a x` closes a pane; `exit` in a pane closes it too.
- [ ] In patter (and kitty, ghostty): `ctrl+shift+d` / `ctrl+shift+e`
      split, `ctrl+shift+w` closes, `ctrl+shift+]` moves on,
      `ctrl+shift+t` makes a window. In Terminal.app or xterm only the
      leader's keys work (expected).
- [ ] `ctrl+a c` makes a window; the status row shows `1:zsh- 2:zsh*`;
      `ctrl+a 1`, `ctrl+a n`, `ctrl+a tab`, and a click on a window's name
      switch. Does the status row (green, at the bottom) look right, and
      is the leader shown at its right end while it waits?
- [ ] The mouse: a click focuses a pane; dragging a divider resizes; the
      wheel scrolls a shell's history (a key returns), and scrolls in
      `less` and vim.
- [ ] Resize the terminal with a few splits: the panes keep their
      proportions; make it tiny and big again: the same layout as before.
- [ ] Two terminals on one session, of different sizes: the one typed into
      last sets the size; the other shows the top-left part or dots.
- [ ] From a pane: `pitter split-right`, `pitter rename-window logs`,
      `pitter list-panes`, `pitter select-window 1` act on this session
      (no `-S` needed) and do not move the focus.
- [ ] `pitter --print-default-config > ~/.config/pitter/pitter.conf`, set
      `leader = "ctrl+b"` and `status = "top"`, then `ctrl+a r` (or
      `pitter reload-config`): the status row moves to the top and
      `ctrl+b` is the leader. A mistake in the file shows in the status
      row.
- [ ] vim in a split pane: `ESC` is prompt (no lag), `ctrl+v` and
      `ctrl+w` reach vim, colours and the cursor's shape are right.

P5 (selection, copy, find and links in a pane):

- [ ] **patter first, without pitter:** patter's mouse code moved into a
      shared crate (no change meant). Run section 6's and section 7's
      mouse items again: drag, double and triple click, Alt+drag,
      Shift+click to extend, dragging past the top or bottom scrolls,
      the middle button pastes, mouse reports to vim and htop. And the
      search bar (section 8's items): it now keeps its matches across
      output; with a full scrollback and output still coming, the
      current match stays on the same text.
- [ ] In a pane of a split: drag over some text. It shows in reverse
      video, only inside the pane, and `cmd+v` (or ctrl+shift+v) in patter
      pastes it after copy (`cmd+c`, `ctrl+shift+c` or `ctrl+a y`). Does
      the primary selection get it (Linux: middle-click in another
      program)?
- [ ] Double click a word, triple click a line, Alt+drag a block, in the
      right pane of a split; drag past the pane's top edge with history
      behind it: it scrolls.
- [ ] Middle click in a pane pastes the last selection made in pitter.
- [ ] `ctrl+a /`: the prompt replaces the status row; type a word that is
      on screen and in the history: yellow matches, the current one red,
      `n/m` at the right; Enter and Shift+Enter move and scroll; Escape
      closes. Is the colour choice readable?
- [ ] `echo https://example.org`: Cmd+click (Ctrl+click on Linux) on it in
      patter opens it, through pitter.
- [ ] In Terminal.app or xterm: copying (`ctrl+a y`) reaches the system
      clipboard only if the terminal allows OSC 52 (Terminal.app: no;
      xterm: with `allowWindowOps`). Expected.

P6 (patter's keys in pitter, and a pitter inside a pitter; D-91). patter
0.3.0 or later, pitter 0.4.0 or later:

- [ ] In patter, in a pane of a split: every chord that acts on the
      session in patter acts on the pane instead: `cmd+f` (ctrl+shift+f)
      finds in the pane, `cmd+c` copies the pane's selection,
      `cmd+a` selects the pane's history, `shift+pageup` / `cmd+up` /
      `shift+home` scroll the pane, `cmd+shift+up` / `down` jump between
      the pane's prompts (with shell integration). Window chords stay
      patter's: `cmd+v` pastes, `cmd+n` opens a window, `cmd+=` makes the
      font bigger.
- [ ] In patter on macOS: `cmd+d` / `cmd+shift+d` split, `cmd+w` closes
      the pane, `cmd+t` makes a window, `cmd+1` to `cmd+9` choose one,
      `cmd+]` / `cmd+[` move between panes, `cmd+shift+enter` zooms.
      Cmd+Q, Cmd+H, Cmd+M still do what the menu says.
- [ ] Shift+drag in a pane where vim has the mouse: pitter selects in the
      pane (not patter across the dividers). With `mouse = false` in
      `pitter.conf` (and `ctrl+a r`): patter's own selection again.
- [ ] Detach (`ctrl+a d`): `cmd+f` and Shift+drag are patter's again.
- [ ] `key_passthrough = false` in patter.conf, reload: `cmd+f` opens
      patter's own search bar over pitter; `cmd+d` does nothing.
- [ ] A pitter inside a pitter: in a pane, `ssh` to the Linux machine and
      run pitter there (or locally: `pitter -S /tmp/pt/inner new`). The
      outer status row says `keys: inner`. `cmd+d`, `ctrl+shift+d`,
      `cmd+f`, `cmd+c` act on the inner pitter; `ctrl+a` sequences act on
      the outer one (`ctrl+a ctrl+a` then a key: the inner one).
      `ctrl+shift+o` (or `ctrl+a i`): `keys: here`, and the same chords
      act on the outer one; again to go back. Clicking another outer pane
      leaves the inner one.
- [ ] Over ssh: does the inner pitter on Linux take `cmd+d` from patter on
      the Mac (it binds Cmd chords on Linux too)?

P7 (packaging, man page; D-92). patter 0.3.1 or later, pitter 0.4.1 or
later:

- [ ] `packaging/macos/make-app.sh`, then install the new `Patter.app`.
      In its shell, `command -v pitter` shows the app's own pitter and
      `pitter` starts (unless you have one on your `PATH` already: that
      one wins). `man -M /Applications/Patter.app/Contents/Resources/man
      pitter` shows the man page.
- [ ] Holding a key down in a pane (`x` repeating in the shell, or `j` in
      vim): it moves as smoothly as without pitter (keys faster than a
      frame used to wait 11 ms each).
- [ ] Linux: copy `packaging/linux/patter.desktop` to
      `~/.local/share/applications/`; the launcher's right-click menu on
      patter has "New pitter Session", which opens patter running pitter.
- [ ] `man ./docs/pitter.1` reads well.

Your tmux settings (D-93; manual 11.9). pitter 0.5.0 or later:

- [ ] Copy `docs/pitter-themes/solarized-dark.conf` next to
      `~/.config/pitter/pitter.conf` and put `include =
      "solarized-dark.conf"` in it (and `shell =
      "/usr/local/bin/slosh"`, `escape_time = 0`, `renumber_windows =
      true`). Reload (`ctrl+a r`): the status row, window names,
      dividers and the panes' background are Solarized; vim in a pane
      picks the dark background. Then `solarized-mix.conf`.
- [ ] Over ssh to the Linux machine, pitter there with the same theme:
      the colors are exact (pitter asks patter what it is), not the
      nearest of 256.
- [ ] Your keys in `[keybindings]`: `"ctrl+t" = "new_window"`, `"alt+h"`
      / `"alt+l"` = `"previous_window"` / `"next_window"`, `"alt+1"` =
      `"select_window 1"` ... (macOS: patter's `macos_option_as_alt =
      "left"` or `"both"` for Alt). Leader `<` / `>` swap windows.
      Anything from your tmux habits missing?
- [ ] Copy mode (D-94; manual 11.6): `ctrl+a [`, then your tmux vi
      habits: `k`, `w`, `v`, `e`, `y` copies (paste with Cmd+V);
      `V` lines, `ctrl+v` a block, `?text` Enter then `n`, `g` / `G`,
      `ctrl+u` / `ctrl+d`, `q`. `[n/m]` at the top right. Do the keys
      you use in tmux's copy mode work the same? (Deliberate: `v`
      selects as in vim, not tmux's rectangle toggle.)

## 13. The fourth review (2026-12-02, new)

What the review of 2026-12-02 fixed and a test cannot show
(`design/decisions.md`, "Review (2026-12-02, fourth ...)"). Build both
first: `cargo build --release -p patter -p pitter`.

patter (macOS):

- [ ] A Finder alias is not opened. In the Finder make an alias of a
      `.command` script (Cmd+Ctrl+A) and rename it `notes.txt`. Then
      `printf '\e]8;;file://%s/notes.txt\e\\link\e]8;;\e\\\n' "$PWD"`
      in its folder. Cmd held over the link: the status line ends in
      `(an alias: shown, not opened)`. The click selects it in the
      Finder and runs nothing.
- [ ] The clipboard question waits. With `osc52 = "copy-paste"`:
      `printf '\e]52;c;?\a'` (then keep the pointer where "Allow" will
      be and click as it appears): a click in the first half second does
      nothing; a later one answers.
- [ ] `patter --hold -e sh -c 'printf "\033[?7288h"; exit'`: after the
      exit, Shift+PageUp scrolls and Cmd+F (Ctrl+Shift+F) opens the
      search bar (they used to go to the program that was gone).
- [ ] `packaging/macos/make-app.sh`, then install with the command it
      prints (`rm -rf /Applications/Patter.app && cp -R ...`) while the
      old Patter.app is running: the running one lives on, the new one
      starts. (A plain `cp -R` over the old bundle gave a patter that
      macOS ended at start.)
- [ ] In the new Patter.app: `osascript -e 'tell application "Finder" to
      get name of home'` shows macOS's question naming patter (once),
      then the answer. A program asking for the microphone (`ffmpeg -f
      avfoundation -i ":0" -t 1 /tmp/a.wav`, if you have ffmpeg) gets
      the question too, not a refusal.
- [ ] `patter --version` in a checkout still shows `main <commit>`.
- [ ] The keypad under the kitty keyboard protocol (a keyboard with a
      numeric keypad): in fish or nvim, which turn the protocol on, the
      keypad's digits and `+ - * / .` type as they do in zsh. (They were
      sent as keypad codes, which fish shows as nothing.) Keypad Enter
      still enters.
- [ ] A cleared screen stays cleared: `seq 1 200`, `clear`, then make
      the window a little narrower, wider and shorter: the prompt stays
      on the top row and no old numbers come back. Made taller, as many
      rows of history come back as the window gained.
- [ ] A full screen narrowed and widened again (`seq 1 200`, drag the
      window's edge in and out) looks as it did before, the prompt on
      the bottom row.
- [ ] A tab after a line that fills the width: in an 80-column window
      `printf '%080d\tX\n' 0` shows 80 zeros and the X on the next
      row (the last zero used to be replaced by the X).

pitter:

- [ ] A client that is ended restores its terminal. Attach in one
      window; in another, `pgrep -fl pitter` lists the client (the line
      without `__server`), then `kill -TERM` its pid: the first window
      says `[terminated]`, shows the screen of before pitter, the
      keyboard and the mouse are the shell's again, and `pitter ls`
      still lists the session.
- [ ] `pitter new </dev/null` says `standard input is not a terminal
      (to start a session without one: pitter new -d)`, and `pitter ls`
      shows no session made by it.
- [ ] Two terminals of different sizes on one session (`pitter attach`
      in a small and a big window). In the big one select text below
      and to the right of where the small one ends (drag, or
      `ctrl+shift+a`), and `echo https://example.com` on a low row:
      both stay attached, and the small one shows no stray inverse
      cells. (This ended the server.)
- [ ] Put `leader = "ctrl+ "` (a blank after the plus) in
      `pitter.conf`, then `ctrl+a r`: the status row shows the problem,
      `ctrl+a` is still the leader, the server lives. `leader =
      "ctrl+space"` works.
- [ ] Split left and right, drag the divider and let go on the status
      row: the divider stays; a drag in a pane afterwards selects text
      (it used to move the divider). The same with a selection let go
      on the status row: it is copied (middle click pastes it).
- [ ] Copy mode while output arrives: `seq 1 5; sleep 3; seq 6 200`,
      and during the sleep `ctrl+a [`, `k`, `V`. When the numbers come
      the view and the selected line stay; `y` copies that one line.
- [ ] Five windows with long titles in an 80-column terminal (`ctrl+a
      c` four times, a shell prompt that sets the title, or
      `pitter rename-window a-long-name-of-some-twenty-odd-chars` in
      each): the names are shortened and the current window is always
      in the row; a click on it works. With more windows, `<` or `>`
      shows where others are.
- [ ] `"shift+pageup" = "none"` in `[keybindings]`, reload, then `cat
      -v` and Shift+PageUp: the program gets it (`^[[5;2~`).
- [ ] If you have a terminal set to draw East Asian ambiguous
      characters wide (iTerm2's "Ambiguous characters are
      double-width", xterm `-cjk_width`, or patter with
      `ambiguous_width = 2`): pitter in it with a top and bottom split
      (`ctrl+a "`). The divider's line ends at the right edge and the
      rows below it stay in place (it used to wrap into the next row).
      After detaching, a long line in the shell wraps as before.
- [ ] Linux, by hand (the tests, clippy and the PRIMARY test under Xvfb
      were run on the X11 machine during the review and pass): pitter
      in patter there, attach, `kill -TERM` the client as above; and
      the keypad in fish with Num Lock on types digits (fixed since,
      D-109: section 11).

## 14. Rows in chunks (2026-12-04, new)

The rows' cells moved into shared chunks (D-127): nothing should look
different, only use less memory. Tests and fuzzing cover the core; by hand,
in patter and in a pitter pane:

- [ ] `seq 1 100000`, then scroll back to the top and down again: every
      number there, in order, colours of a colourful `ls` or `git log`
      intact further back.
- [ ] Resize the window narrower and wider several times after that, and
      after a long `git log`: wrapped lines rewrap, nothing from one row
      appears in another, the prompt stays where it should.
- [ ] vim, less, htop: scroll, redraw, quit; the shell's screen comes back
      as it was.
- [ ] A selection and a search (Cmd-F) far back in the scrollback, after
      more output has pushed it further.
- [ ] pitter's server's memory in Activity Monitor (`pitter __server`)
      after a big `cat`: a few MB, not tens.

## 15. One thread a pane (2026-12-04, new)

Every terminal's reading, writing and exit watching moved onto two threads
shared by the whole process; a pane keeps only its parser thread (D-128).
Nothing should look or feel different. In patter and in pitter with
several panes:

- [ ] Typing while another pane floods (`yes`, or `cat` of a big file):
      keys appear at once, the flooding pane stops at Ctrl-C at once.
- [ ] A big paste (a few hundred KB) into `cat > /dev/null` and into vim:
      all of it arrives, in order; the other panes stay responsive.
- [ ] `exit` in a pane closes it; `sleep 300 & exit` closes it too (as
      before, a job left behind does not keep it open). patter's window
      closes the same way.
- [ ] Ten or twenty panes in a window, then close them all: the server
      ends with its last session, nothing left in Activity Monitor.
- [ ] The server's threads in Activity Monitor (`pitter __server`): about
      seven, plus one a pane (four a pane before).

- [ ] (D-130, later the same day) Typing feels the same or quicker in
      patter and in pitter; a paste of a few hundred KB into vim arrives
      whole and in order; with twenty panes open, `cat` of a big file in
      one is as quick as with one pane, and typing in another stays
      prompt meanwhile.

## 16. pitter's menu, Help and About (2026-12-04, new)

Drawn with characters, so they should look the same in patter, Terminal,
iTerm, kitty, and over ssh (D-129; manual 11.10).

- [ ] (0.7.1) Ctrl+click in a pane opens the menu as a right click
      does (the trackpad's Ctrl+click reached pitter as a left click with
      Ctrl, and opened nothing); held, moved onto an entry and let go, it
      runs the entry.
- [ ] A right click in a pane: the menu opens at the pointer, with the
      keys as you have them bound and "leader Ctrl+A" (or yours) in its
      bottom edge. Copy is dim with nothing selected, Zoom with one pane.
- [ ] Choose an entry by clicking, and by holding the right button,
      moving onto it and letting go; Escape and a click outside close it.
- [ ] Leader `m`: the menu in the middle; the arrows, Enter, Escape.
- [ ] In vim with `set mouse=a` (or htop): the right click is vim's;
      Shift+right click opens the menu.
- [ ] A right click on the status row opens the menu above it.
- [ ] Leader `?`: the Help fills the terminal; PgDn, PgUp, the wheel,
      Home, End; `q` closes it and the panes are as they were.
- [ ] About (the last entry of the menu): the version, the socket, your
      terminal's name and size; any key closes it.
- [ ] With a theme (`include = "solarized-dark.conf"`) the menu takes
      its colors; `menu_*` in `[colors]` changes them.
- [ ] Two terminals on one session: the menu opened in one is not drawn
      in the other.

## 17. The Later lists cleared (2026-12-04, new)

What the reviews left, done at Steve's request (decisions: "The Later
lists cleared"). In pitter:

- [ ] Alt+] then a letter, typed quickly in a shell (`cat -v`): both
      arrive at once (`^[]a`); they were held until a pause or for good.
- [ ] A find prompt open (leader `/`), then another window chosen from
      another terminal (`pitter select-window -t s 1`): the prompt closes.
- [ ] In `less` or vim (alternate screen), leader `[`, then the wheel:
      nothing moves in the program; a paste then ends copy mode and is
      typed into the program.
- [ ] `"ctrl+a" = "zoom"` in `[keybindings]` (with the leader Ctrl+A):
      reload says it is the leader and leader keys keep working.
- [ ] With a bar cursor set in your terminal's own settings, attach:
      the shell's cursor is your bar, not a block; vim's insert mode
      still turns it into a bar and back.
- [ ] pitter in a small terminal (about 24 by 10): leader `m`, the menu
      fits, ▼ at its bottom; End scrolls to About (▲ at the top); Enter
      opens it.
- [ ] Leader `?`, End: the last section lists `select_window`,
      `resize_*` and `rename_*` with what each takes.
- [ ] A typo in a setting you had (`escape_time = "x"` where it was 50),
      then reload: the message ends "the value in use stays" and the old
      value stays. The same in patter (`font_size = "14"`: the size does
      not jump back to the default).

In patter:

- [ ] Change `background` (or the font) in `patter.conf`, reload from the
      menu: the menu, the search bar and About open in the new colours
      and font (they kept the first ones). With the search bar open, its
      text stays and typing goes on after it.
- [ ] Cmd+F, type a word on screen several times: `n/m` left of the field;
      Enter moves the count; a word that is nowhere says `no matches`.
- [ ] With the bar open, click the terminal: typing goes to the shell
      and the matches stay highlighted; click the bar and typing goes to
      it again.
- [ ] Open About, then make the window small and big again: the window
      stays inside, its title says "(scroll for more)" only while small.

The icon (D-138):

- [ ] `packaging/macos/make-app.sh`, then the new Patter.app in the
      Finder and the Dock: a λ and the green cursor, not `>`.
- [ ] Linux: `packaging/linux/install.sh`, then patter in the launcher
      (X11 and Wayland, e.g. sway or GNOME): the λ icon in the launcher,
      and on the window in the task bar or switcher (Alt+Tab).

## 18. Turbo Ferret's fixes, fonts mapped (2026-12-04, new)

Turbo Ferret's new version (D-139, D-140; patter 0.5.22). The popups
look as before (the menu four pixels wider); what they do is Turbo
Ferret's now:

- [ ] The menu: right click, then the arrow keys, Home and End move
      (Copy dimmed without a selection is passed), Enter chooses, Escape
      closes. A click on Copy dimmed does nothing.
- [ ] Right click near the bottom of the window: the whole menu shows,
      above the pointer or as low as fits.
- [ ] With the search bar open (Cmd+F, a word), right click, Escape:
      typing goes on into the search bar. The same after choosing an
      entry (Select All).
- [ ] A question (paste three lines into `cat`): its buttons say Paste
      and Cancel, Escape cancels. About: Close and Copy; Copy puts the
      text on the clipboard.
- [ ] Help in a small window: a thin scroll bar at the right of the
      text, its thumb moving with the arrows, Page Up and Down, Home,
      End, Space and the wheel.
- [ ] Memory: an emoji on screen (`echo 😀`), then Activity Monitor:
      about 95 MB (it was about 295). The first start after this version
      scans the fonts again (a new index format): about a tenth of a
      second.
- [ ] `patter --list-fonts`: Al Tarikh, Damascus, Geeza Pro and the
      others are listed by their English names.
- [ ] A font that is a later face of a `.ttc` (a family whose Regular
      is not the file's first face): the menu and About use the same
      face as the terminal.

## 19. The leftovers, and nvim's cursor (2026-12-04, new)

`design/decisions.md`, "The leftovers" (D-141 to D-148).

- [ ] nvim (your init.vim, solarized): `i` on a line end (the `¬`) and
      on a space (`·`): the bar shows, light, where it was gone. (Before
      a letter it was thin; 3 px since D-155, section 21.)
- [ ] The same in nvim inside pitter.
- [ ] `wheel_lines = 6` in patter.conf, reload (`pkill -USR1 patter`):
      a notch scrolls six lines; in less, six arrows. Also
      `wheel_lines = 6` in pitter.conf and `pitter reload-config`: a
      notch scrolls a pane six lines.
- [ ] `fallback_fonts = ["STIX Two Math"]`: Claude Code's `⎿` is a full
      height corner (Apple Symbols drew a small L).
- [ ] Linux, Num Lock off: the keypad's 5 in `cat -v` shows `^[[E`.
- [ ] Linux, X11: select a big file in patter (`cat` a 1 MB file, select
      all), middle click in another program (xterm, a browser's text
      field): all of it arrives (over 192 KiB nothing did).
- [ ] `printf 'é\e[9999b'` a few hundred times (`for i in $(seq 300);
      do printf 'é\e[9999b'; done`): the window keeps up, as with `x`.

## 20. Ligatures, and fonts to try (2026-12-04, new)

`design/decisions.md`, "Ligatures, and fonts to try" (D-149, D-150).
Put this in `patter.conf` (the path to your checkout):

```toml
font = "~/work/patter/fonts/FiraCode/FiraCode-Regular.ttf"
bold_font = "~/work/patter/fonts/FiraCode/FiraCode-Bold.ttf"
font_ligatures = true
```

- [ ] Reload (`pkill -USR1 patter`): Fira Code, and `printf 'a -> b != c
      === d <= e\n'` draws arrows and ≠ ≡ ≤ as one shape each.
- [ ] Type `x->y` at the prompt: while the cursor is on it the arrow is
      plain `->`; type a space after it and it becomes →.
- [ ] Select and copy `!=`: the paste is `!=`.
- [ ] `font_ligatures = false`, reload: plain again. Then the other
      folders of `fonts/` (JetBrains Mono, Cascadia Code, Victor Mono,
      Monaspace Neon have ligatures; Hack, Source Code Pro, IBM Plex
      Mono, Inconsolata do not): each loads, bold included.
- [ ] Your own font and config back: nothing looks different from before.

## 21. The last of the lists (2026-12-04, new)

`design/decisions.md`, "The last of the lists" (D-151 on).

- [ ] Links open only listed document types (D-152): `ls --hyperlink`
      in a source tree, then Cmd+click (Ctrl+click on Linux) a `.rs`
      or `.md` file: it opens in its editor. Cmd+click `Makefile`,
      `README` (no extension) or a `.sh`: the Finder shows it, and the
      status line said `(shown, not opened)` for the `.sh` and `(a
      folder is opened, a file shown)` for `Makefile` while you pointed
      at it.
      A folder opens in the Finder as before.
- [ ] The bar cursor is a touch wider (D-155): `printf '\e[6 q'`, or
      nvim's insert mode. 3 pixels where it was 2: easier to find beside
      a letter, still clearly a bar.
- [ ] Optional, only if you ever run patter on Wayland with an input
      method (fcitx5 or IBus; D-154): type `nihon` or `zhongwen`. The
      composition shows at the cursor, the candidates beside it, and
      the text chosen reaches the shell. (Checked on a headless sway by
      the tests; no one has used it with a real method yet.)

## 22. The fifth review (2026-12-04, new)

`design/decisions.md`, "Review (2026-12-04, fifth: everything since the
fourth)" (D-156 on). Mostly checked by tests; what a person sees:

- [ ] pitter: right click a pane, then make the outer terminal much
      shorter: the menu stays on screen and Escape closes it. Open the
      menu on a pane, close that pane from another (leader `x`): the
      menu goes with it.
- [ ] pitter: in copy mode (leader `[`), paste with Cmd+V (the outer
      terminal's paste) or, on Linux, the middle button: copy mode ends
      and the text reaches the program.
- [ ] Links (D-158, macOS): `echo hi > /tmp/n.txt`, then in the Finder
      Get Info on it, "Open with" another application (say TextEdit to
      Terminal, without "Change All"). `ls --hyperlink /tmp/n.txt`,
      Cmd+click it: it is shown in the Finder, not opened. (The status
      line goes by the name since section 23: it says `/tmp/n.txt`.)
- [ ] Linux, if you use it: `printf '<html><body>x</body></html>' >
      /tmp/p.txt`, `ls --hyperlink /tmp/p.txt`, Ctrl+click: its folder
      opens, not the browser. A real `.txt` still opens in the editor.
- [ ] With a trackpad and vim's mouse on (`:set mouse=a`): a slow
      two-finger scroll moves vim as a wheel does, not three times as
      far.
- [ ] Nothing else should look different. Parsing speed is level
      (measured); fonts on Linux in `~/.local/share/fonts` are read into
      memory now, so patter may take a few MB more there.

## 23. The fifth review's Later list (2026-12-04, new)

`design/decisions.md`, "The fifth review's Later list worked through"
(D-161 on). Mostly checked by tests; what a person sees:

- [ ] Links (D-161): point at a file link with Cmd (Ctrl) held: the
      status line shows the path as written and what its name says,
      quickly, even for a link into a network share that is slow or
      gone. Click a `notes.txt` link: it opens as before; click a link
      to a program named like a document (`ln -s /bin/sh /tmp/x.txt`,
      `ls --hyperlink /tmp/x.txt`): it is only shown, though the status
      line said nothing about it. A missing file: the click does nothing.
- [ ] If you ever turn ligatures on (`font_ligatures = true`) with
      `cell_width_adjust` set: Fira Code's `->`, `=>`, `!=` join, no gap
      in the middle.
- [ ] pitter: open the menu (leader `m`), then make the outer terminal
      tiny (two or three columns), type, and make it big again: the menu
      is gone and what you typed reached the shell.
- [ ] patter (D-165): right click, Reset Terminal: it asks first.
      Cancel (or Escape) leaves everything as it was; Reset clears the
      screen. Try it with pitter running in the window: Cancel and
      pitter carries on untouched.
- [ ] Nothing else should look different.

## What to send back

For each problem: the item, what happened, and the output of
`patter --stats` if it's about speed. For input methods, which input
source you used.
