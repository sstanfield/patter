# A recorded vttest run (M9 acceptance)

vttest 2.7 (20251205) at 80x24, driven through patter's headless shim
(`crates/patter-vt/examples/shim`): for each main-menu choice, every screen
it shows, dumped in the snapshot format, Return pressed between screens.
`test-N.txt` is menu choice N: 1 cursor movements, 2 screen features,
3 character sets, 6 terminal reports, 8 VT102 insert/delete, 11 non-VT100
features (3, 6 and 11: their sub-menus only).

Reviewed 2026-12-01 screen by screen against what each screen says it
should show, and against the same keys through vttest inside tmux: no
screen is wrong. Expected differences: DECCOLM (132 columns) is ignored,
as st does, so the 132-column screens wrap, and, since DECCOLM does not
clear the screen either, the autowrap screens of test 1 keep the old
border on their first and last rows; double-width and double-height lines
(DECDWL, DECDHL) are drawn normal width; reverse video (DECSCNM) and blink
do not show in a text dump. See `design/decisions.md`, "M9 acceptance".

To record it again (vttest installed), from the repository root:

    cargo build -p patter-vt --example shim
    # then, for each choice N and number of screens S, run the shim with
    #   --size 80x24 --wait-for choice --send 'N\r' --quiet 300
    #   (--quiet 300 --dump --send '\r') x S  -- vttest

## Through pitter (P3 acceptance, 2026-12-02)

`pitter/test-1.txt` and `pitter/test-2.txt`: choices 1 (cursor movements)
and 2 (screen features) the same way, with vttest in a pitter pane and the
shim showing pitter's client (`-- pitter -S DIR/s new -- vttest`, a
private socket directory, `pitter -S DIR/s kill-server` after). Compared
with `test-1.txt` and `test-2.txt` above: every screen's text, cursor and
attributes are the same, but for two things that do not show:

- no row of the outer terminal is soft-wrapped (`\` in the dump): pitter
  places each row with a cursor move, so nothing wraps there;
- reverse video (DECSCNM) is drawn: pitter sends every cell of a pane in
  that mode inverted (`attrs ... inverse` in the dump, and cells that were
  inverse are not), where the direct dump only records the mode.

macOS, vttest 2.7 (20251205).
