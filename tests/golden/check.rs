// GPU backend versus the software renderer (the specification), on every
// golden scene. Shared by the GPU checks (`include!` after `scenes.rs`):
// `patter-render-miniquad/examples/check.rs` and
// `patter-render-metal/tests/check.rs`.

fn write_png(path: &std::path::Path, size: Size, rgba: &[u8]) {
    let file = std::fs::File::create(path).unwrap();
    let mut enc = png::Encoder::new(std::io::BufWriter::new(file), size.w, size.h);
    enc.set_color(png::ColorType::Rgba);
    enc.set_depth(png::BitDepth::Eight);
    enc.write_header().unwrap().write_image_data(rgba).unwrap();
}

/// The golden scenes, plus the gamma scene at gammas where a coverage value
/// lies within 1e-5 of a rounding tie (where computing the curve on the GPU
/// instead of using the table would differ).
fn check_scenes() -> Vec<Scene> {
    let mut all = scenes();
    for (g, name) in [(1.18, "font_gamma_1.18"), (1.35, "font_gamma_1.35"), (3.9, "font_gamma_3.9")] {
        let mut s = scenes().into_iter().find(|s| s.name == "font_gamma").unwrap();
        s.opts.font_gamma = g;
        s.name = name;
        all.push(s);
    }
    all
}

/// Renders every scene offscreen with `gpu` and compares each pixel with the
/// software renderer's, allowing `tolerance` per channel. Prints one line per
/// scene (images of failures go to the temporary directory) and returns the
/// number of scenes that differ.
fn check_gpu(gpu: &mut dyn patter_render::WindowRenderer, tolerance: u8, tag: &str) -> usize {
    let mut failed = 0;
    for scene in check_scenes() {
        let mut soft = patter_render_soft::SoftRenderer::new();
        let size = scene.render_with(&mut soft);
        gpu.set_offscreen(Some(size));
        scene.render_with(gpu);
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
            let g = dir.join(format!("patter-check-{}-{tag}.png", scene.name));
            let s = dir.join(format!("patter-check-{}-soft.png", scene.name));
            write_png(&g, size, &got);
            write_png(&s, size, want);
            let (x, y, a, b) = first.unwrap();
            println!(
                "FAIL  {:24} {differing} pixels differ by more than {tolerance} (largest {worst}); first at ({x}, {y}): {tag} {a:?}, soft {b:?}\n      {}\n      {}",
                scene.name,
                g.display(),
                s.display()
            );
        }
    }
    failed += check_flash(gpu, tolerance, tag);
    gpu.set_offscreen(None);
    failed
}

/// The visual bell: a translucent color over the whole frame, which the
/// software renderer does not draw. Its specification is
/// `patter_render::flash_premultiplied` blended over every pixel with
/// `blend_over`; the frame stays opaque.
fn check_flash(gpu: &mut dyn patter_render::WindowRenderer, tolerance: u8, tag: &str) -> usize {
    let mut failed = 0;
    for (name, color) in [("flash", [229, 229, 229, 0x40]), ("flash_red", [205, 0, 0, 0x9c])] {
        let scene = check_scenes().into_iter().find(|s| s.name == "colors").unwrap();
        let mut soft = patter_render_soft::SoftRenderer::new();
        let size = scene.render_with(&mut soft);
        let mut want = soft.pixels().to_vec();
        let s = patter_render::flash_premultiplied(color).map(u32::from);
        for px in want.as_chunks_mut::<4>().0 {
            patter_render::blend_over(px, s);
        }
        gpu.set_offscreen(Some(size));
        gpu.set_flash(Some(color));
        scene.render_with(gpu);
        gpu.set_flash(None);
        let got = gpu.read_offscreen().unwrap();
        let diff = |a: &[u8; 4], b: &[u8; 4]| (0..4).map(|k| a[k].abs_diff(b[k])).max().unwrap();
        let pairs = || got.as_chunks::<4>().0.iter().zip(want.as_chunks::<4>().0);
        let worst = pairs().map(|(a, b)| diff(a, b)).max().unwrap_or(0);
        match pairs().enumerate().find(|(_, (a, b))| diff(a, b) > tolerance) {
            None => println!("ok    {name:24} {}x{} (largest difference {worst})", size.w, size.h),
            Some((i, (a, b))) => {
                failed += 1;
                let (x, y) = (i as u32 % size.w, i as u32 / size.w);
                println!("FAIL  {name:24} largest difference {worst}; first at ({x}, {y}): {tag} {a:?}, the specification {b:?}");
            }
        }
    }
    failed
}
