# Supported escape sequences

The terminal core (`crates/patter-vt`) implements the set below: `PLAN.md`
section 6, plus what M9 and the multiplexer added (the kitty keyboard
protocol, OSC 133, XTSHIFTESCAPE, mode 7288). Every row names its test (a
function in a file of `crates/patter-vt/tests/`, unless another place is
named). Anything not listed is parsed and ignored, never printed, and
counted in `Terminal::stats()` (`vtreplay --stats FILE` shows what a recording
sends that we ignore).

Notation: `CSI` = `ESC [`, `OSC` = `ESC ]`, `DCS` = `ESC P`, `ST` = `ESC \`.
Parameters in `<>`; a missing or 0 count means 1.

## Parser

| Behaviour | Test |
|---|---|
| UTF-8 decoded in the ground state, across `advance` calls | `parser.rs` (unit) `utf8_decoding`; `wide_and_graphemes.rs` `utf8_split_across_advance_calls` |
| Invalid UTF-8: one U+FFFD per maximal invalid subpart; raw C1 bytes are invalid UTF-8, not controls | `parser.rs` `utf8_decoding`; `wide_and_graphemes.rs` `invalid_utf8_prints_replacement_characters` |
| Up to 32 parameters × 8 colon values; values saturate at 65535; excess dropped | `parser.rs` `csi_params_and_subparams`, `too_many_params_are_dropped` |
| CAN/SUB abort a sequence (a string is still dispatched); ESC restarts | `parser.rs` `can_aborts_csi`, `esc_restarts`, `osc_terminators` |
| OSC ends with BEL or ST; 4 KiB limit (1 MiB for OSC 52), over the limit dropped | `parser.rs` `osc_terminators`, `osc_limits`; `sgr_osc_dcs.rs` `osc_52_accepts_large_payloads` |
| DCS collected (4 KiB) and dispatched whole; APC, PM, SOS consumed | `parser.rs` `dcs_collects`, `apc_pm_sos_ignored` |
| DEL ignored in the ground state | `parser.rs` `del_ignored_in_ground` |
| Same actions as `vte` on the corpus and on random streams (listed differences: decisions D-17) | `parser_diff.rs` |

## C0 and ESC (6.1)

| Sequence | Action | Test (`c0_esc.rs` unless noted) |
|---|---|---|
| printable | print, autowrap with pending wrap at the last column | `printing_and_autowrap`, `wrap_is_pending_at_the_last_column` |
| BEL | `Host::bell` | `bel_rings` |
| BS | left one, stops at 0, clears pending wrap | `backspace_stops_at_column_zero_and_clears_pending_wrap` |
| HT | next tab stop or last column; keeps a pending wrap (xterm: a tab after a full line does not lose the last column) | `tab_moves_to_next_stop_or_last_column`, `tab_keeps_a_pending_wrap` |
| LF, VT, FF | down one (scroll at the region bottom); LNM adds CR | `lf_vt_ff_move_down_and_keep_column`, `lf_scrolls_at_the_bottom`, `lnm_makes_lf_return_too` |
| CR | column 0 | `cr_returns` |
| SO / SI | GL = G1 / G0 | `so_si_switch_to_g1_and_back` |
| NUL, ENQ, XON, XOFF, DEL | ignored | `ignored_controls_print_nothing` |
| `ESC 7` / `ESC 8` | DECSC / DECRC: position, attributes, charsets, origin mode, pending wrap | `decsc_decrc_restore_position_attributes_charset_and_origin`, `decrc_without_save_homes_and_resets_attributes`, `decsc_saves_pending_wrap` |
| `ESC D` / `ESC E` / `ESC M` | IND / NEL / RI, inside the scroll region | `ind_nel_ri`, `ind_and_ri_respect_the_scroll_region` |
| `ESC H` | HTS | `hts_sets_a_tab_stop` |
| `ESC c` | RIS (keeps scrollback, D-20) | `ris_resets_everything_but_scrollback` |
| `ESC =` / `ESC >` | DECKPAM / DECKPNM | `deckpam_deckpnm` |
| `ESC ( 0`, `ESC ( B`, `ESC ) 0`, `ESC ) B` | DEC Special Graphics / ASCII for G0 / G1 (graphics always narrow) | `dec_special_graphics`, `dec_graphics_stay_narrow_with_wide_ambiguous` |
| `ESC # 8` | DECALN | `decaln_fills_with_e` |
| `ESC % G` / `ESC % @` | select UTF-8 / the default character set: accepted, no effect (UTF-8 is always on) | `selecting_utf8_is_accepted_and_changes_nothing` |
| `ESC \` | ST | `string_terminator_alone_is_harmless` |
| `ESC k <title> ST` | old screen/st title (4096 bytes at most, whatever it starts with) | `sgr_osc_dcs.rs` `osc_title`, `an_esc_k_title_starting_with_52_keeps_the_osc_limit` |
| other ESC | ignored, counted | `unknown_esc_is_ignored_and_counted` |

## CSI (6.2)

| Final | Name | Test (`csi.rs` unless noted) |
|---|---|---|
| `@` `P` `X` | ICH, DCH, ECH (wide-character aware) | `ich_inserts_blanks`, `dch_deletes_cells`, `ech_erases_without_moving`; `wide_and_graphemes.rs` `ich_on_either_half_splits_the_pair`, `dch_on_either_half_splits_the_pair`, `ech_and_el_across_a_pair` |
| `A` `B` `C` `D` | CUU, CUD, CUF, CUB (stop at margins) | `cursor_up_down_forward_back`, `cursor_motion_clamps_at_edges` |
| `E` `F` | CNL, CPL | `cnl_cpl_move_lines_and_return` |
| `G` `` ` `` `a` | CHA, HPA, HPR | `cha_hpa_hpr` |
| `H` `f` `d` `e` | CUP, HVP, VPA, VPR (origin-mode aware) | `cup_hvp_vpa_vpr`, `origin_mode_addresses_inside_the_region` |
| `I` `Z` | CHT, CBT (stop at the margin); CHT keeps a pending wrap, as HT | `cht_cbt`, `cht_keeps_a_pending_wrap`, `huge_repeat_and_tab_counts_are_cheap` |
| `J`, `? J` | ED 0/1/2, ED 3 clears scrollback; DECSED as ED | `ed_erases_display`, `ed3_clears_scrollback_only` |
| `K`, `? K` | EL 0/1/2; DECSEL as EL | `el_erases_line`, `erase_uses_the_current_background` |
| `L` `M` | IL, DL (inside the region only) | `il_dl_inside_the_scroll_region` |
| `S` `T` | SU, SD (SU feeds scrollback when the region starts at the top row, as every scroll off the top of the primary screen does) | `su_sd_scroll_the_region`, `su_on_the_full_screen_feeds_scrollback`, `screen.rs` `a_region_from_the_top_row_feeds_scrollback` |
| `b` | REP (row by row; past a screenful: a screenful and the remainder, the same result in every mode) | `rep_repeats_the_last_character`, `rep_repeats_wide_and_ascii_characters`, `huge_repeat_and_tab_counts_are_cheap`, `rep_equals_printing_in_every_mode`, `rep_floods_stay_fast_in_insert_mode_and_without_autowrap` |
| `c`, `> c` | DA1 `CSI ? 62 ; 22 c`, DA2 `CSI > 1 ; <version> ; 0 c` (patter 1.22.3 is `12203`; the core alone reports its crate's, `100`) | `da1_da2`, `the_version_reported_is_the_programs` |
| `g` | TBC 0, 3 | `tbc_clears_tab_stops` |
| `h` `l` | SM / RM: IRM (4), LNM (20) | `irm_inserts`, `irm_pushes_text_off_the_edge`; `c0_esc.rs` `lnm_makes_lf_return_too` |
| `? h` `? l` | DECSET / DECRST (below) | `modes.rs` |
| `m` | SGR (below) | `sgr_osc_dcs.rs` |
| `n`, `? n` | DSR 5, 6; DECXCPR | `dsr_status_and_cursor_position` |
| `$ p`, `? $ p` | DECRQM | `modes.rs` `decrqm_reports_every_mode` |
| `r` | DECSTBM | `decstbm_sets_region_and_homes` |
| `s` `u` | SCOSC, SCORC | `scosc_scorc` |
| `> s` | XTSHIFTESCAPE: 1 and 2 give Shift with the mouse to the program (a modifier in its reports), 0 and 3 to the terminal (D-91); RIS clears it | `modes.rs` `xtshiftescape`; patter-session `gestures.rs` `shift_escape_leaves_shift_to_the_program`; pitter `nesting.rs` `shift_with_the_mouse_for_a_program_that_asks` |
| `t` | XTWINOPS 14, 18, 22, 23 (no move/resize/iconify) | `xtwinops_size_reports_and_title_stack` |
| `SP q` | DECSCUSR 0 to 6 (0: the configured shape; 1 to 6 mark the style chosen, `CursorView::styled`, D-134) | `decscusr_sets_cursor_shape`, `decscusr_zero_and_ris_restore_the_configured_shape`, `the_cursor_is_styled_only_when_the_program_chose` |
| `> q` | XTVERSION `DCS > \| patter <version> ST` (patter's version, D-82; the embedder's name and version: `pitter <version>` in pitter's panes) | `xtversion`, `the_version_reported_is_the_programs` |
| `! p` | DECSTR (D-20) | `decstr_soft_reset` |
| `> u` `< u` `= u` `? u` | kitty keyboard protocol: push, pop, set (modes 1 to 3), query (`CSI ? flags u`); a stack per screen, 16 deep (D-71) | `kitty_keyboard_flags_stack`, `kitty_keyboard_stacks_per_screen`; keys: the file `kitty_keys.rs` (against kitty's encoder), neovim: `shim.rs` `neovim_uses_the_kitty_keyboard_protocol` |
| `> m` | XTMODKEYS: ignored (not SGR) | `xterm_modify_other_keys_is_not_sgr` |
| other | ignored, counted | `unknown_csi_is_ignored_and_counted` |

## DEC private modes (6.3)

All reportable with DECRQM (`modes.rs` `decrqm_reports_every_mode`).

| Mode | Meaning | Test (`modes.rs`) |
|---|---|---|
| 1 | DECCKM | `decckm` |
| 5 | DECSCNM reverse video (full damage) | `decscnm_reverse_video_damages_everything` |
| 6 | DECOM | `csi.rs` `origin_mode_addresses_inside_the_region` |
| 7 | DECAWM | `decawm_off_overwrites_the_last_column` |
| 12 | cursor blink | `mode_12_cursor_blink` |
| 25 | DECTCEM | `dectcem` |
| 47, 1047, 1048, 1049 | alternate screen, cursor save (xterm semantics) | `mode_1049_saves_cursor_and_uses_a_clean_alternate_screen`, `alternate_screen_has_no_scrollback`, `mode_47_switches_without_clearing`, `mode_1047_clears_when_leaving`, `mode_1048_saves_and_restores_the_cursor` |
| 1000, 1002, 1003 | mouse tracking: one value; resetting any of the three turns it off, whichever was set (xterm, kitty) | `mouse_modes`, `resetting_any_mouse_mode_turns_tracking_off_as_in_xterm` |
| 1006, 1016 | SGR, SGR-pixels encoding; resetting either gives X10 | `mouse_modes`, `resetting_any_mouse_mode_turns_tracking_off_as_in_xterm` |
| 1004, 2004, 2026, 2027 | focus, bracketed paste, synchronized output (updates counted: `sync_updates`), grapheme clusters | `focus_bracketed_paste_sync_grapheme_modes`, `synchronized_updates_are_counted` |
| 7288 | key pass-through, patter's own (D-85, D-91): the terminal sends the chords of its session actions and Cmd chords to the program as `CSI u` with every modifier (`input.rs` `passthrough_encoding`); permanently reset with `key_passthrough = false`; RIS clears it | `key_passthrough_mode`; patter `config.rs` `passthrough_with_the_mode`; pitter `nesting.rs` |
| 9, 1001, 1005, 1015 | not supported; DECRQM says permanently reset | `unsupported_mouse_encodings_are_ignored` |

## SGR (6.5)

| Codes | Test (`sgr_osc_dcs.rs`) |
|---|---|
| 0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 53 and resets 22, 23, 24, 25, 27, 28, 29, 55 | `sgr_attributes`, `sgr_rapid_blink_and_reset` |
| `4:0` to `4:5`, 21 | `sgr_underline_styles` |
| 30–37, 39, 40–47, 49, 90–97, 100–107 | `sgr_basic_and_bright_colors` |
| 38/48 with `5;n`, `2;r;g;b`, `5:n`, `2::r:g:b`, `2:r:g:b` | `sgr_extended_colors_semicolon_and_colon_forms`, `sgr_extended_color_followed_by_more_attributes`, `sgr_malformed_extended_colors_are_ignored` |
| 58, 59 underline color | `sgr_underline_color` |
| unknown codes skipped | `sgr_unknown_codes_are_ignored` |

## OSC (6.6)

| OSC | Action | Test (`sgr_osc_dcs.rs`) |
|---|---|---|
| 0, 2 (1 ignored) | title | `osc_title` |
| 4, 104 | palette set/query/reset; queries answered with the query's terminator | `osc_4_sets_queries_and_104_resets_the_palette` |
| 10, 11, 12, 110, 111, 112 | default fg/bg/cursor set/query/reset (chained `10;fg;bg`) | `osc_10_11_12_and_resets` |
| 7 | `Host::set_cwd` (used for New Window only if the URI names this machine); dropped if it holds a control character (DEL, C1) | `osc_7_reports_the_working_directory`, `osc_7_with_a_control_character_is_dropped`; patter `app.rs` `the_osc7_directory_must_be_on_this_machine` |
| 8 | hyperlinks stored per cell (what a click opens: decision D-78, `crates/patter/src/links.rs`); a URI with a control character (DEL, C1) is no link; an id is cleaned of controls and cut to 256 bytes | `osc_8_hyperlinks`, `osc_8_keeps_no_control_characters`, `osc_8_id_is_capped` |
| 52 | clipboard set (default; several selection letters, `pc`, store once per kind named), query only with `Osc52::CopyPaste` (patter answers from the main thread with `osc52_reply`, ended by ST) | `osc_52_sets_the_clipboard`, `osc_52_with_two_selections_sets_both`, `osc_52_query_is_off_by_default`, `osc_52_accepts_large_payloads`, `osc52_reply_format` |
| 133 | shell integration marks A (prompt), B (input), C (output), D (end) on the cursor's row (`Row::marks`); other kinds ignored | `osc_133_marks_rows_and_prompts_are_found`, `recycled_rows_lose_their_marks` |
| 9, 777, others | ignored, counted | `unknown_osc_is_ignored` |

## DCS (6.7)

| DCS | Action | Test (`sgr_osc_dcs.rs`) |
|---|---|---|
| `$ q m`, `$ q r`, `$ q SP q` | DECRQSS; anything else invalid | `decrqss` |
| `+ q` | XTGETTCAP `TN`/`name`, `Co`/`colors`, `RGB`; others not found (the name echoed only if it is hex) | `xtgettcap`, `xtgettcap_does_not_echo_names_that_are_not_hex` |
| others (sixel, ...) | consumed | `other_dcs_is_consumed` |

## Input encoding (6.4, 10.5)

`input.rs`: legacy xterm keys (`cursor_keys_normal_application_and_modified`,
`editing_and_function_keys`, `keypad_numeric_and_application`,
`characters_and_control_codes`, `alt_sends_an_escape_prefix`,
`enter_tab_backspace_escape`, `super_never_reaches_the_child`), mouse
(`mouse_sgr_encoding`, `mouse_motion_modes`, `mouse_sgr_pixels`,
`mouse_legacy_x10_encoding`), paste (`paste_normalizes_newlines`,
`paste_without_brackets_strips_controls`, `bracketed_paste_cannot_be_escaped`:
no control character but tab and newline gets inside the brackets, D-79),
focus (`focus_reporting`). With the kitty protocol and without its flag 8,
a key that types text and is not a character key (the keypad with Num Lock
on) sends its text (`kitty_keys.rs`
`a_keypad_key_that_types_text_sends_it_without_flag_8`).

## Where terminals disagree (left as they are)

Closed by design (2026-12-04, Steve: "agree just document"): terminals
differ here, or the effect is small, and nothing real has broken on them.
Each is reopened if a program does.

- **The kitty keyboard protocol outside its spec:** under flag 8 a key on a
  non-US layout reports the US key at its place (the spec says the key's
  own unshifted code; patter's platforms report positions); a key an input
  method used while composing still sends its release.
- **Cases where terminals do different things** and patter does one of
  them (seen by the fourth review, not changed): ED 3 on the alternate
  screen; `?1049l` outside the alternate screen, and `?1049h` after
  `?47h`; tab stops in columns gained after `CSI 3 g`; the `wrapped`
  flag of a once-wrapped row rewritten by CUP and text; an unknown
  character set designation (`ESC ( A`) ignored rather than taken as
  ASCII; a plain-text URL taking trailing CJK punctuation.
- **XTGETTCAP of empty names** answers with up to six times its bytes
  (bounded by the reply cap).
