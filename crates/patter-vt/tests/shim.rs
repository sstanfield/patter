//! End-to-end headless runs (`PLAN.md` M2): real programs on a pseudo-terminal
//! feeding the core, through the `shim` example's runner.
//!
//! Output of our own scripts is compared exactly. For external programs whose
//! drawing differs a little between versions (vim, less) the comparison is of
//! the text only (vim, `tests/shim/*.snap`, `BLESS=1` rewrites) or of the
//! properties that matter (less). A missing program skips its test with a note.
#![cfg(unix)]

#[path = "../examples/shim/run.rs"]
mod run;

use std::time::Duration;

use run::{Options, Step, run, unescape};

fn installed(program: &str) -> bool {
    std::process::Command::new("sh")
        .args(["-c", &format!("command -v {program}")])
        .output()
        .is_ok_and(|o| o.status.success())
}

/// The text rows and cursor of a snapshot, without the attribute lines.
fn text_only(snapshot: &str) -> String {
    snapshot.lines().filter(|l| !l.starts_with("attrs")).map(|l| format!("{l}\n")).collect()
}

fn check_snapshot(name: &str, got: &str) {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/shim").join(format!("{name}.snap"));
    if std::env::var_os("BLESS").is_some() {
        std::fs::write(&path, got).unwrap();
        return;
    }
    let want = std::fs::read_to_string(&path).unwrap_or_default();
    assert_eq!(got, want, "{} differs (BLESS=1 to rewrite, then look at it)", path.display());
}

#[test]
fn printf_colors_exactly() {
    let mut o = Options::new("/bin/sh", &["-c", r"printf '\033[1;31mred\033[m \033[38;2;1;2;3;4mrgb\033[m\n中\tx\n'"]);
    o.cols = 12;
    o.rows = 3;
    let out = run(&o).unwrap();
    assert_eq!(out.exit, Some(0));
    assert_eq!(
        out.dumps[0],
        "|red rgb·····|\n|中›······x···|\n|············|\ncursor 0,2 visible block\n\
         attrs  r0 c0-2 bold fg=1\nattrs  r0 c4-6 underline fg=#010203\n"
    );
}

#[test]
fn ansi_output() {
    let mut o = Options::new("/bin/sh", &["-c", r"printf '\033[1;31mred\033[m plain'"]);
    o.ansi = true;
    let out = run(&o).unwrap();
    assert!(out.dumps[0].starts_with("\x1b[0;1;38;5;1mred\x1b[0m plain\n"), "{:?}", out.dumps[0]);
}

#[test]
fn exit_status_and_signals() {
    assert_eq!(run(&Options::new("/bin/sh", &["-c", "exit 7"])).unwrap().exit, Some(7));
    assert_eq!(run(&Options::new("/bin/sh", &["-c", "kill -TERM $$"])).unwrap().exit, Some(128 + 15));
}

#[test]
fn scripted_input_and_resize() {
    let mut o = Options::new("/bin/sh", &["-c", "stty size; read x; echo \"got $x\"; stty size"]);
    o.steps = vec![
        Step::WaitFor("24 80".into()),
        Step::Resize(100, 30),
        Step::Send(b"hello\r".to_vec()),
        Step::WaitFor("30 100".into()),
    ];
    let out = run(&o).unwrap();
    assert_eq!(out.timed_out, None);
    let last = &out.dumps[0];
    assert!(last.contains("|got hello"), "{last}");
    assert!(last.lines().count() > 30, "the terminal itself was resized too");
}

#[test]
fn wait_for_times_out() {
    let mut o = Options::new("/bin/sh", &["-c", "sleep 3"]);
    o.timeout = Duration::from_millis(300);
    o.steps = vec![Step::WaitFor("never".into())];
    let out = run(&o).unwrap();
    assert_eq!(out.timed_out.as_deref(), Some("waiting for \"never\""));
}

#[test]
fn terminal_replies_reach_the_program() {
    // The program asks for the cursor position (DSR 6) and prints the reply.
    let script = r#"stty raw -echo; printf '\033[3;5H\033[6n'; r=$(dd bs=1 count=6 2>/dev/null); stty sane; printf '\r\n%s' "$r" | od -An -c"#;
    let mut o = Options::new("/bin/sh", &["-c", script]);
    o.cols = 100;
    o.rows = 6;
    let out = run(&o).unwrap();
    let screen = &out.dumps[0];
    assert!(screen.contains("033   [   3   ;   5   R"), "{screen}");
}

#[test]
fn vim_shows_and_quits() {
    if !installed("vim") {
        eprintln!("vim not installed: skipped");
        return;
    }
    // `noruler`: some builds turn the ruler on even with `-u NONE` (Ubuntu's).
    let args = ["-u", "NONE", "-i", "NONE", "-N", "--cmd", "set shm+=I noruler", "-c", "echo \"hi\""];
    let mut o = Options::new("vim", &args);
    o.cols = 40;
    o.rows = 8;
    // vim may show the message before drawing the rest (CI's builds do):
    // dump once it has stopped drawing.
    o.steps = vec![
        Step::WaitFor("hi".into()),
        Step::Quiet(Duration::from_millis(300)),
        Step::Dump,
        Step::Send(b":q\r".to_vec()),
    ];
    let out = run(&o).unwrap();
    assert_eq!(out.timed_out, None);
    assert_eq!(out.exit, Some(0));
    check_snapshot("vim-echo", &text_only(&out.dumps[0]));
    // vim restored the (empty) primary screen when it quit.
    assert!(
        out.dumps[1].lines().take(8).all(|l| l.trim_matches(|c| c == '|' || c == '·').is_empty()),
        "{}",
        out.dumps[1]
    );
}

#[test]
fn less_shows_a_file_and_quits() {
    if !installed("less") {
        eprintln!("less not installed: skipped");
        return;
    }
    let dir = std::env::temp_dir().join(format!("patter-shim-less-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("five.txt"), "line 1\nline 2\nline 3\nline 4\nline 5\n").unwrap();
    let mut o = Options::new("less", &["five.txt"]);
    o.cwd = Some(dir.clone());
    // `-c`: paint from the top line down. By default less paints a full
    // screen by scrolling up from the bottom, so a short file ends up just
    // above the prompt (Ubuntu's less does; macOS's paints from the top).
    o.env = vec![("LESS".into(), "-c".into()), ("LESSHISTFILE".into(), "-".into())];
    o.cols = 40;
    o.rows = 10;
    o.steps = vec![Step::WaitFor("(END)".into()), Step::Dump, Step::Send(b"q".to_vec())];
    let out = run(&o).unwrap();
    std::fs::remove_dir_all(&dir).unwrap();
    assert_eq!(out.timed_out, None);
    assert_eq!(out.exit, Some(0));
    let screen = &out.dumps[0];
    let rows: Vec<&str> = screen.lines().take(10).collect();
    for (i, row) in rows.iter().take(5).enumerate() {
        assert!(row.starts_with(&format!("|line {}", i + 1)), "{screen}");
    }
    // The prompt: the file name and (END), in inverse video.
    let prompt = rows.iter().position(|r| r.contains("five.txt (END)")).expect(screen);
    assert!(screen.contains(&format!("attrs  r{prompt} c0-")) && screen.contains("inverse"), "{screen}");
}

#[test]
fn unescaping() {
    assert_eq!(unescape(r"a\r\n\t\e\\\x41").unwrap(), b"a\r\n\t\x1b\\A");
    assert!(unescape(r"\q").is_err());
    assert!(unescape(r"\xZZ").is_err());
}

#[test]
fn dumps_while_running_and_sleeps() {
    let mut o = Options::new("/bin/sh", &["-c", "echo one; read x; echo two"]);
    o.cols = 10;
    o.rows = 3;
    o.steps = vec![
        Step::WaitFor("one".into()),
        Step::Sleep(Duration::from_millis(50)),
        Step::Dump,
        Step::Send(b"\r".to_vec()),
    ];
    let out = run(&o).unwrap();
    assert_eq!(out.dumps.len(), 2);
    assert!(out.dumps[0].starts_with("|one·······|\n|··········|"), "{}", out.dumps[0]);
    assert!(out.dumps[1].contains("|two"), "{}", out.dumps[1]);
}

#[test]
fn program_that_closes_its_terminal_but_keeps_running() {
    let mut o = Options::new("/bin/sh", &["-c", "exec </dev/null >/dev/null 2>&1; sleep 5"]);
    o.timeout = Duration::from_millis(500);
    let start = std::time::Instant::now();
    let out = run(&o).unwrap();
    assert!(start.elapsed() < Duration::from_secs(3), "the timeout did not apply");
    // Linux ends the output (EIO) when the last descriptor of the terminal
    // closes; macOS does not while it is the controlling terminal. Either
    // way the timeout applies.
    let t = out.timed_out.expect("timed out");
    assert!(t == "waiting for the program to exit" || t == "waiting for the program to finish", "{t}");
}

/// M9 acceptance: neovim detects the kitty keyboard protocol (it asks with
/// `CSI ? u` at start) and uses it: kitty's encoding of Ctrl+I reaches it as
/// `<C-i>`, a plain Tab as `<Tab>` (legacy terminals send both as 0x09).
#[test]
fn neovim_uses_the_kitty_keyboard_protocol() {
    if !installed("nvim") {
        eprintln!("nvim not installed: skipped");
        return;
    }
    let args = [
        "--clean",
        "-c",
        "nnoremap <C-i> :echo 'got ctrl-i'<CR>",
        "-c",
        "nnoremap <Tab> :echo 'got tab'<CR>",
        "-c",
        "echo 'ready'",
    ];
    let mut o = Options::new("nvim", &args);
    o.cols = 40;
    o.rows = 6;
    o.steps = vec![
        Step::WaitFor("ready".into()),
        Step::Quiet(Duration::from_millis(300)),
        Step::Dump,
        // Ctrl+I as the kitty protocol sends it (flag 1).
        Step::Send(b"\x1b[105;5u".to_vec()),
        Step::WaitFor("got ctrl-i".into()),
        Step::Send(b"\t".to_vec()),
        Step::WaitFor("got tab".into()),
        Step::Send(b":qa!\r".to_vec()),
    ];
    let out = run(&o).unwrap();
    assert_eq!(out.timed_out, None, "{:?}", out.dumps.last());
    assert_eq!(out.exit, Some(0));
    // neovim turned the protocol on (it pushes disambiguate, flag 1) and
    // popped it when it quit.
    assert_eq!(out.kitty_flags.first().map(|f| f & 1), Some(1), "flags while running: {:?}", out.kitty_flags);
    assert_eq!(out.kitty_flags.last(), Some(&0), "flags after quitting: {:?}", out.kitty_flags);
}
