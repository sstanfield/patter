//! The Metal backend against the software renderer (the specification) on
//! every golden scene: the images must be identical. Needs a Metal device
//! but no window; without a device (some virtual machines) it says so and
//! passes. Images of differences go to the temporary directory.
#![cfg(target_os = "macos")]

use patter_render::WindowRenderer;
use patter_render_metal::MetalRenderer;

include!("../../../tests/golden/scenes.rs");
include!("../../../tests/golden/check.rs");

#[test]
fn metal_matches_the_software_renderer() {
    let mut gpu = match MetalRenderer::headless() {
        Ok(r) => r,
        Err(e) => {
            eprintln!("no Metal here ({e}): skipped");
            return;
        }
    };
    println!("{}", gpu.info());
    let failed = check_gpu(&mut gpu, 0, "metal");
    assert_eq!(failed, 0, "{failed} scene(s) differ (run with --nocapture for the list)");
}
