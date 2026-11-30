//! patter: a small, fast GPU terminal emulator.
//!
//! The application is built at milestone M4 (see `PLAN.md`, section 15). Until
//! then this binary only reports its version.

#![forbid(unsafe_code)]

fn main() {
    let arg = std::env::args().nth(1);
    match arg.as_deref() {
        Some("--version") | Some("-v") => println!("patter {}", env!("CARGO_PKG_VERSION")),
        _ => {
            eprintln!(
                "patter {}: no window yet (milestone M4). The terminal core is `patter-vt`.",
                env!("CARGO_PKG_VERSION")
            );
            std::process::exit(2);
        }
    }
}
