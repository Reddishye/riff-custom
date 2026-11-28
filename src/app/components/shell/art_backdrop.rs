//! Album art turned into backdrops: a blurred texture rendered once per
//! track (blurring a large area every frame is expensive), or the cover's
//! main colors painted as a soft mesh of gradients.

use gtk::prelude::*;
use gtk::{gdk, graphene, gsk};

/// Blurs (and optionally desaturates) `art` into a `size`×`size` texture
/// using the widget's renderer. `None` until the widget is realized.
pub fn blurred_texture(
    widget: &impl IsA<gtk::Widget>,
    art: &gdk::Texture,
    size: f32,
    radius: f64,
    saturation: Option<f32>,
) -> Option<gdk::Texture> {
    let renderer = widget.native()?.renderer()?;
    let bounds = graphene::Rect::new(0.0, 0.0, size, size);
    // Drawn larger than the bounds so the blur has no transparent edges.
    let bleed = radius as f32 * 2.0;
    let art_rect = graphene::Rect::new(-bleed, -bleed, size + bleed * 2.0, size + bleed * 2.0);

    let snapshot = gtk::Snapshot::new();
    snapshot.push_clip(&bounds);
    if let Some(s) = saturation {
        // Rows are input channels, columns output (GSK applies the
        // transpose); luminance weights from Rec. 709.
        let (r, g, b) = (0.2126 * (1.0 - s), 0.7152 * (1.0 - s), 0.0722 * (1.0 - s));
        let matrix = graphene::Matrix::from_float([
            r + s, r, r, 0.0, //
            g, g + s, g, 0.0, //
            b, b, b + s, 0.0, //
            0.0, 0.0, 0.0, 1.0,
        ]);
        snapshot.push_color_matrix(&matrix, &graphene::Vec4::zero());
    }
    snapshot.push_blur(radius);
    snapshot.append_texture(art, &art_rect);
    snapshot.pop();
    if saturation.is_some() {
        snapshot.pop();
    }
    snapshot.pop();
    let node = snapshot.to_node()?;
    Some(renderer.render_texture(node, Some(&bounds)))
}

/// An sRGB color, 0–1 per channel.
pub type Rgb = [f32; 3];

/// The `k` most common colors of `pixels` (k-means, deterministic), most
/// common first, each with the share of pixels it stands for. Colors closer
/// than a small distance are merged, so a flat cover yields fewer.
pub fn quantize(pixels: &[Rgb], k: usize) -> Vec<(Rgb, f32)> {
    if pixels.is_empty() || k == 0 {
        return vec![];
    }
    let distance = |a: &Rgb, b: &Rgb| {
        (a[0] - b[0]).powi(2) + (a[1] - b[1]).powi(2) + (a[2] - b[2]).powi(2)
    };
    // Seeds spread over the pixels sorted by brightness, so dark and light
    // regions both get a center.
    let mut by_luma: Vec<&Rgb> = pixels.iter().collect();
    by_luma.sort_by(|a, b| {
        let luma = |c: &Rgb| 0.2126 * c[0] + 0.7152 * c[1] + 0.0722 * c[2];
        luma(a).total_cmp(&luma(b))
    });
    let mut centers: Vec<Rgb> = (0..k)
        .map(|i| *by_luma[(i * 2 + 1) * by_luma.len() / (k * 2)])
        .collect();

    let mut counts = vec![0usize; k];
    for _ in 0..10 {
        let mut sums = vec![[0f32; 3]; k];
        counts = vec![0; k];
        for p in pixels {
            let nearest = (0..k)
                .min_by(|&a, &b| distance(p, &centers[a]).total_cmp(&distance(p, &centers[b])))
                .unwrap_or(0);
            counts[nearest] += 1;
            for c in 0..3 {
                sums[nearest][c] += p[c];
            }
        }
        for i in 0..k {
            if counts[i] > 0 {
                centers[i] = sums[i].map(|s| s / counts[i] as f32);
            }
        }
    }

    let mut clusters: Vec<(Rgb, usize)> = centers
        .into_iter()
        .zip(counts)
        .filter(|(_, n)| *n > 0)
        .collect();
    clusters.sort_by_key(|cluster| std::cmp::Reverse(cluster.1));
    // Merge near-duplicates into the more common one.
    let mut merged: Vec<(Rgb, usize)> = vec![];
    for (color, n) in clusters {
        match merged.iter_mut().find(|(m, _)| distance(m, &color) < 0.004) {
            Some((_, count)) => *count += n,
            None => merged.push((color, n)),
        }
    }
    let total = pixels.len() as f32;
    merged
        .into_iter()
        .map(|(color, n)| (color, n as f32 / total))
        .collect()
}

/// Makes a cover color usable behind light text: more saturated, and with
/// its lightness kept in a dark band.
pub fn vivid(rgb: Rgb) -> Rgb {
    let [r, g, b] = rgb;
    let max = r.max(g).max(b);
    let min = r.min(g).min(b);
    let lightness = (max + min) / 2.0;
    let delta = max - min;
    if delta < 1e-4 {
        let l = lightness.clamp(0.14, 0.38);
        return [l, l, l];
    }
    let saturation = delta / (1.0 - (2.0 * lightness - 1.0).abs());
    let hue = if max == r {
        ((g - b) / delta).rem_euclid(6.0)
    } else if max == g {
        (b - r) / delta + 2.0
    } else {
        (r - g) / delta + 4.0
    } / 6.0;

    let s = (saturation * 1.25 + 0.05).min(1.0);
    let l = lightness.clamp(0.18, 0.42);
    let c = (1.0 - (2.0 * l - 1.0).abs()) * s;
    let h = hue * 6.0;
    let x = c * (1.0 - (h.rem_euclid(2.0) - 1.0).abs());
    let (r1, g1, b1) = match h as u32 {
        0 => (c, x, 0.0),
        1 => (x, c, 0.0),
        2 => (0.0, c, x),
        3 => (0.0, x, c),
        4 => (x, 0.0, c),
        _ => (c, 0.0, x),
    };
    let m = l - c / 2.0;
    [r1 + m, g1 + m, b1 + m]
}

/// The cover's main colors, ready to paint behind light text, most common
/// first. Empty if the texture cannot be read.
pub fn cover_palette(texture: &gdk::Texture, count: usize) -> Vec<gdk::RGBA> {
    let (w, h) = (texture.width() as usize, texture.height() as usize);
    if w == 0 || h == 0 {
        return vec![];
    }
    let stride = w * 4;
    let mut data = vec![0u8; stride * h];
    // GDK_MEMORY_DEFAULT: B, G, R, A (premultiplied), native endian.
    texture.download(&mut data, stride);
    let step = (w.max(h) / 48).max(1);
    let mut pixels = vec![];
    for y in (0..h).step_by(step) {
        for x in (0..w).step_by(step) {
            let i = y * stride + x * 4;
            let a = data[i + 3] as f32 / 255.0;
            if a < 0.5 {
                continue;
            }
            let channel = |v: u8| (v as f32 / 255.0 / a).min(1.0);
            pixels.push([channel(data[i + 2]), channel(data[i + 1]), channel(data[i])]);
        }
    }
    quantize(&pixels, count)
        .into_iter()
        .map(|(rgb, _)| {
            let [r, g, b] = vivid(rgb);
            gdk::RGBA::new(r, g, b, 1.0)
        })
        .collect()
}

/// Paints `palette` as a soft mesh of color over `bounds`: a gradient base
/// from the two main colors, and elliptical glows of each color spread across
/// it. Nothing to blur, so it stays crisp at any size.
pub fn append_palette_mesh(snapshot: &gtk::Snapshot, bounds: &graphene::Rect, palette: &[gdk::RGBA]) {
    let Some(first) = palette.first() else { return };
    let second = palette.get(1).unwrap_or(first);
    let (x, y, w, h) = (bounds.x(), bounds.y(), bounds.width(), bounds.height());
    snapshot.append_linear_gradient(
        bounds,
        &graphene::Point::new(x, y),
        &graphene::Point::new(x + w, y + h),
        &[
            gsk::ColorStop::new(0.0, *first),
            gsk::ColorStop::new(1.0, *second),
        ],
    );
    // (center x, center y, horizontal radius, vertical radius), relative.
    const GLOWS: [(f32, f32, f32, f32); 5] = [
        (0.08, 0.15, 0.32, 1.4),
        (0.38, 0.95, 0.30, 1.2),
        (0.62, 0.05, 0.28, 1.3),
        (0.88, 0.85, 0.30, 1.4),
        (0.50, 0.50, 0.22, 0.9),
    ];
    for (i, (cx, cy, rx, ry)) in GLOWS.iter().enumerate() {
        let color = palette[(i + 1) % palette.len()];
        let center = graphene::Point::new(x + cx * w, y + cy * h);
        let (hr, vr) = (rx * w, ry * h);
        snapshot.append_radial_gradient(
            &graphene::Rect::new(center.x() - hr, center.y() - vr, hr * 2.0, vr * 2.0),
            &center,
            hr,
            vr,
            0.0,
            1.0,
            &[
                gsk::ColorStop::new(0.0, color.with_alpha(0.85)),
                gsk::ColorStop::new(0.55, color.with_alpha(0.35)),
                gsk::ColorStop::new(1.0, color.with_alpha(0.0)),
            ],
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn quantize_finds_the_main_colors_by_share() {
        let red = [0.9, 0.1, 0.1];
        let blue = [0.1, 0.1, 0.8];
        let mut pixels = vec![red; 75];
        pixels.extend(vec![blue; 25]);
        let close = |a: Rgb, b: Rgb| a.iter().zip(b).all(|(x, y)| (x - y).abs() < 1e-4);
        let palette = quantize(&pixels, 4);
        assert_eq!(palette.len(), 2, "duplicate centers are merged");
        assert!(close(palette[0].0, red), "{:?}", palette[0].0);
        assert!((palette[0].1 - 0.75).abs() < 1e-6);
        assert!(close(palette[1].0, blue), "{:?}", palette[1].0);
    }

    #[test]
    fn quantize_handles_empty_input() {
        assert!(quantize(&[], 4).is_empty());
        assert!(quantize(&[[0.5, 0.5, 0.5]], 0).is_empty());
    }

    #[test]
    fn vivid_keeps_hue_and_darkens_light_colors() {
        // A pale red: same hue, more saturated, much darker.
        let [r, g, b] = vivid([1.0, 0.8, 0.8]);
        assert!(r > g && (g - b).abs() < 1e-4, "{r} {g} {b}");
        let lightness = (r.max(g).max(b) + r.min(g).min(b)) / 2.0;
        assert!(lightness <= 0.42 + 1e-4);
        // Grays stay gray, within the dark band.
        let [r, g, b] = vivid([0.95, 0.95, 0.95]);
        assert!((r - g).abs() < 1e-6 && (g - b).abs() < 1e-6 && r <= 0.38 + 1e-6);
    }
}
