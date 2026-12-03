//! Reading a CLIPBOARD that its owner sends in pieces (ICCCM 2.7.2, INCR:
//! what programs do with anything big), review of the copy, X11.
//!
//! The requestor "waits for a PropertyNotify with the state argument
//! NewValue" for the property of the transfer, reads it and deletes it,
//! until a piece of length zero. `get_property_bytes` takes any property's
//! change on the window for the next piece (a window manager setting
//! `_NET_WM_STATE` or `_NET_FRAME_EXTENTS`, say): it then reads a property
//! that is not there yet, takes that for the end and returns the text cut
//! short, a part of a command pasted into a shell.
//!
//! And it frees none of the pieces Xlib hands it (`XFree` is only on the
//! two ways out, not on the way round), so every byte pasted this way
//! stays allocated for as long as the program runs.
//!
//! One test in this file: a process opens one miniquad window. It needs an
//! X server and `xwininfo`, and skips without either
//! (`xvfb-run -a cargo test -p patter-miniquad --test clipboard_incr`).
#![cfg(target_os = "linux")]

mod x11;

use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::Mutex;
use std::time::Duration;

use miniquad::conf::{Conf, LinuxBackend, Platform};
use miniquad::{window, EventHandler};

const TITLE: &str = "patter-miniquad incr test";
const MIB: usize = 1024 * 1024;

/// Set by the controller: the next update reads the clipboard.
static ASK: AtomicBool = AtomicBool::new(false);
/// What the last read gave, once it returned.
static READ: Mutex<Option<Option<String>>> = Mutex::new(None);
/// The memory the process held before the last read and after its text
/// was dropped, in bytes.
static BEFORE: AtomicUsize = AtomicUsize::new(0);
static AFTER: AtomicUsize = AtomicUsize::new(0);
static PROBLEMS: Mutex<Vec<String>> = Mutex::new(Vec::new());

/// The memory this process holds (its resident set), in bytes.
fn resident() -> usize {
    let statm = std::fs::read_to_string("/proc/self/statm").unwrap_or_default();
    let pages: usize = statm.split_whitespace().nth(1).and_then(|p| p.parse().ok()).unwrap_or(0);
    pages * 4096
}

struct Reader;

impl EventHandler for Reader {
    fn update(&mut self) {
        // On the event loop's thread, as a paste in the window is.
        if ASK.swap(false, Ordering::SeqCst) {
            BEFORE.store(resident(), Ordering::SeqCst);
            let got = window::clipboard_get();
            // Only its length and its ends are kept: the text is dropped.
            let kept =
                got.map(
                    |t| if t.len() > 64 { format!("{} bytes, ending {:?}", t.len(), &t[t.len() - 8..]) } else { t },
                );
            AFTER.store(resident(), Ordering::SeqCst);
            *READ.lock().unwrap() = Some(kept);
        }
    }
    fn draw(&mut self) {}
}

/// Owns CLIPBOARD and gives it to the window in `pieces`, as ICCCM 2.7.2
/// says. With `meddle`, another property of the window changes once in
/// between, as a window manager's would. Gives what the window read.
fn transfer(x: &x11::X, me: x11::Window, pieces: &[&[u8]], meddle: bool) -> Result<Option<String>, String> {
    let (clipboard, utf8, incr) = (x.atom("CLIPBOARD"), x.atom("UTF8_STRING"), x.atom("INCR"));
    if !x.own(clipboard, me) {
        return Err(String::from("could not own CLIPBOARD"));
    }
    *READ.lock().unwrap() = None;
    ASK.store(true, Ordering::SeqCst);
    window::schedule_update();
    let request = x.hear_request(Duration::from_secs(10)).ok_or("the window never asked for CLIPBOARD")?;
    let (to, place) = (request.requestor, request.property);
    // "INCR": the value is a lower bound of the size.
    let total: usize = pieces.iter().map(|p| p.len()).sum();
    x.set_longs(to, place, incr, &[total as std::ffi::c_ulong]);
    x.answer(&request, place);
    // Each piece once the window has deleted the one before; the last has
    // length zero.
    let end: &[u8] = &[];
    for (i, piece) in pieces.iter().chain(std::iter::once(&end)).enumerate() {
        let taken = x11::wait_for(|| (x.property(to, place).is_none() || READ.lock().unwrap().is_some()).then_some(()));
        if taken.is_none() {
            return Err(format!("the window did not take piece {} of the transfer", i));
        }
        if READ.lock().unwrap().is_some() {
            break;
        }
        if meddle && i == 1 {
            // Not the transfer's property, and time to take it for it.
            x.set_bytes(to, x.atom("PATTER_TEST_OTHER"), x.atom("STRING"), b"something else");
            std::thread::sleep(Duration::from_millis(300));
        }
        x.set_bytes(to, place, utf8, piece);
    }
    let read = x11::wait_for(|| READ.lock().unwrap().clone()).ok_or("the read did not return")?;
    Ok(read)
}

fn control() -> Result<(), String> {
    x11::wait_for(|| x11::window_named(TITLE)).ok_or("the window did not open")?;
    let x = x11::X::open().ok_or("no second connection to the X server")?;
    let me = x.window();
    let mut problems = Vec::new();

    // Three pieces, undisturbed.
    let pieces: [&[u8]; 3] = [b"echo one; ", b"echo two; ", b"echo three"];
    let whole = "echo one; echo two; echo three";
    let read = transfer(&x, me, &pieces, false)?;
    if read.as_deref() != Some(whole) {
        problems.push(format!("three pieces read as {:?}", read));
    }

    // The same, with another property of the window changing in between.
    let read = transfer(&x, me, &pieces, true)?;
    if read.as_deref() != Some(whole) {
        problems.push(format!(
            "three pieces, with another property of the window changed between two of them, read as {:?}",
            read
        ));
    }

    // Thirty-two pieces of a megabyte: when the text has been dropped,
    // the memory is back (within a quarter of it).
    let piece = vec![b'x'; MIB];
    let pieces: Vec<&[u8]> = (0..32).map(|_| piece.as_slice()).collect();
    let read = transfer(&x, me, &pieces, false)?;
    let want = format!("{} bytes, ending {:?}", 32 * MIB, "xxxxxxxx");
    if read.as_deref() != Some(want.as_str()) {
        problems.push(format!("32 MiB in pieces read as {:?}", read));
    }
    let grown = AFTER.load(Ordering::SeqCst).saturating_sub(BEFORE.load(Ordering::SeqCst));
    if grown > 8 * MIB {
        problems.push(format!(
            "after reading 32 MiB in pieces and dropping the text the process holds {} MiB more than before",
            grown / MIB
        ));
    }
    PROBLEMS.lock().unwrap().extend(problems);
    Ok(())
}

#[test]
fn a_clipboard_sent_in_pieces_is_read_whole_and_given_back() {
    if !x11::usable() {
        return;
    }
    let controller = std::thread::spawn(|| {
        let problem = control().err();
        PROBLEMS.lock().unwrap().extend(problem);
        window::order_quit();
    });
    let conf = Conf {
        window_title: String::from(TITLE),
        window_width: 200,
        window_height: 100,
        platform: Platform { blocking_event_loop: true, linux_backend: LinuxBackend::X11Only, ..Default::default() },
        ..Default::default()
    };
    miniquad::start(conf, || Box::new(Reader));
    controller.join().unwrap();
    assert_eq!(*PROBLEMS.lock().unwrap(), Vec::<String>::new());
}
