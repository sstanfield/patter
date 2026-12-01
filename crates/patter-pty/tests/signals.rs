//! SIGUSR1 reaches the callback (configuration reload, `PLAN.md` 11.2).
#![cfg(unix)]

use std::sync::mpsc;
use std::time::Duration;

#[test]
fn sigusr1_calls_back() {
    let (tx, rx) = mpsc::channel();
    patter_pty::on_sigusr1(move || {
        let _ = tx.send(());
    })
    .unwrap();
    assert!(patter_pty::on_sigusr1(|| {}).is_err(), "once per process");
    for _ in 0..2 {
        let pid = std::process::id().to_string();
        assert!(std::process::Command::new("kill").args(["-USR1", &pid]).status().unwrap().success());
        rx.recv_timeout(Duration::from_secs(5)).expect("the callback ran");
    }
}
