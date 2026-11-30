//! `--check` (`PLAN.md` 13.3): renders every golden scene offscreen on the GPU
//! and compares it with the software renderer, the specification. Exits 0
//! when all match, 1 otherwise (images of the differences are written to the
//! temporary directory). Needs a display; CI has none, so run it by hand:
//!
//! ```sh
//! cargo run -p patter-render-miniquad --example check
//! ```
//!
//! The images must be identical. `--tolerance N` allows each channel to
//! differ by N, for a GPU whose blending rounds differently from the
//! software renderer's integer `(c·a + d·(255 − a) + 127) / 255`; report such
//! a GPU (decision D-40).

use patter_platform::{WindowConfig, run};
use patter_render_miniquad::MiniquadRenderer;
use patter_render_soft::SoftRenderer;

include!("../../../tests/golden/scenes.rs");

fn write_png(path: &std::path::Path, size: Size, rgba: &[u8]) {
    let file = std::fs::File::create(path).unwrap();
    let mut enc = png::Encoder::new(std::io::BufWriter::new(file), size.w, size.h);
    enc.set_color(png::ColorType::Rgba);
    enc.set_depth(png::BitDepth::Eight);
    enc.write_header().unwrap().write_image_data(rgba).unwrap();
}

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
        let mut gpu = MiniquadRenderer::new(gpu);
        println!("{}", gpu.info());
        let mut failed = 0;
        // The golden scenes, plus the gamma scene at gammas where a coverage
        // value lies within 1e-5 of a rounding tie (where computing the curve
        // on the GPU instead of using the table would differ).
        let mut all = scenes();
        for (g, name) in [(1.18, "font_gamma_1.18"), (1.35, "font_gamma_1.35"), (3.9, "font_gamma_3.9")] {
            let mut s = scenes().into_iter().find(|s| s.name == "font_gamma").unwrap();
            s.opts.font_gamma = g;
            s.name = name;
            all.push(s);
        }
        for scene in all {
            let mut soft = SoftRenderer::new();
            let size = scene.render_with(&mut soft);
            gpu.set_offscreen(Some(size));
            scene.render_with(&mut gpu);
            let got = gpu.read_offscreen().unwrap();
            let want = soft.pixels();
            let mut worst = 0u8;
            let mut differing = 0usize;
            let mut first = None;
            for (i, (a, b)) in got.as_chunks::<4>().0.iter().zip(want.as_chunks::<4>().0).enumerate() {
                let d = (0..4).map(|k| a[k].abs_diff(b[k])).max().unwrap();
                if d > tolerance {
                    differing += 1;
                    first.get_or_insert((i as u32 % size.w, i as u32 / size.w, [a[0], a[1], a[2]], [b[0], b[1], b[2]]));
                }
                worst = worst.max(d);
            }
            if differing == 0 {
                println!("ok    {:24} {}x{} (largest difference {worst})", scene.name, size.w, size.h);
            } else {
                failed += 1;
                let dir = std::env::temp_dir();
                let g = dir.join(format!("patter-check-{}-gpu.png", scene.name));
                let s = dir.join(format!("patter-check-{}-soft.png", scene.name));
                write_png(&g, size, &got);
                write_png(&s, size, want);
                let (x, y, a, b) = first.unwrap();
                println!(
                    "FAIL  {:24} {differing} pixels differ by more than {tolerance} (largest {worst}); first at ({x}, {y}): gpu {a:?}, soft {b:?}\n      {}\n      {}",
                    scene.name,
                    g.display(),
                    s.display()
                );
            }
        }
        gpu.set_offscreen(None);
        if failed > 0 {
            println!("{failed} scene(s) differ");
            std::process::exit(1);
        }
        println!("all scenes match");
        std::process::exit(0);
    });
}
