//! `--check` (`PLAN.md` 13.3): renders every golden scene offscreen with the
//! GL backend and compares it with the software renderer, the specification.
//! Exits 0 when all match, 1 otherwise (images of the differences are
//! written to the temporary directory). Linux only, as the backend is
//! (elsewhere it says so and does nothing). Needs a display; CI has none, so
//! run it by hand:
//!
//! ```sh
//! cargo run -p patter-render-miniquad --example check
//! ```
//!
//! The images must be identical. `--tolerance N` allows each channel to
//! differ by N, for a GPU whose blending rounds differently from the
//! software renderer's whole-byte `s + round(d · (255 − a) / 255)` (every
//! source is premultiplied in whole bytes, D-77); report such a GPU
//! (decision D-40). The Metal backend's check is a test
//! (`patter-render-metal/tests/check.rs`): it needs no window.

#[cfg(target_os = "linux")]
use patter_platform::{Gpu, WindowConfig, run};
#[cfg(target_os = "linux")]
use patter_render::WindowRenderer;
#[cfg(target_os = "linux")]
use patter_render_miniquad::MiniquadRenderer;

#[cfg(target_os = "linux")]
include!("../../../tests/golden/scenes.rs");
#[cfg(target_os = "linux")]
include!("../../../tests/golden/check.rs");

#[cfg(not(target_os = "linux"))]
fn main() {
    println!("the OpenGL check runs on Linux only (macOS: cargo test -p patter-render-metal --test check)");
}

#[cfg(target_os = "linux")]
fn main() {
    let args: Vec<String> = std::env::args().collect();
    let tolerance: u8 = match args.iter().position(|a| a == "--tolerance") {
        Some(i) => args.get(i + 1).and_then(|v| v.parse().ok()).expect("--tolerance takes a number 0-255"),
        None => 0,
    };
    let cfg = WindowConfig {
        title: String::from("patter check"),
        width: 320,
        height: 120,
        blocking: Some(false),
        ..Default::default()
    };
    run(cfg, move |_platform, gpu| {
        let Gpu::Gl(ctx) = gpu;
        let mut gpu = MiniquadRenderer::new(ctx);
        println!("{}", gpu.info());
        let failed = check_gpu(&mut gpu, tolerance, "gl");
        if failed > 0 {
            println!("{failed} scene(s) differ");
            std::process::exit(1);
        }
        println!("all scenes match");
        std::process::exit(0);
    });
}
