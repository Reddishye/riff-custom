//! Procedural artwork for the demo catalog: `demo:{kind}/{seed}/{size}`
//! URLs become abstract, colorful textures, generated on the spot.

fn hsl(h: f32, s: f32, l: f32) -> [f32; 3] {
    let c = (1.0 - (2.0 * l - 1.0).abs()) * s;
    let h = (h.rem_euclid(360.0)) / 60.0;
    let x = c * (1.0 - (h % 2.0 - 1.0).abs());
    let (r, g, b) = match h as u32 {
        0 => (c, x, 0.0),
        1 => (x, c, 0.0),
        2 => (0.0, c, x),
        3 => (0.0, x, c),
        4 => (x, 0.0, c),
        _ => (c, 0.0, x),
    };
    let m = l - c / 2.0;
    [r + m, g + m, b + m]
}

fn mix(a: [f32; 3], b: [f32; 3], t: f32) -> [f32; 3] {
    let t = t.clamp(0.0, 1.0);
    [
        a[0] + (b[0] - a[0]) * t,
        a[1] + (b[1] - a[1]) * t,
        a[2] + (b[2] - a[2]) * t,
    ]
}

fn smooth(edge0: f32, edge1: f32, x: f32) -> f32 {
    let t = ((x - edge0) / (edge1 - edge0)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

struct Palette {
    dark: [f32; 3],
    main: [f32; 3],
    accent: [f32; 3],
    light: [f32; 3],
}

fn palette(seed: usize) -> Palette {
    let hue = (seed as f32 * 67.0 + 15.0) % 360.0;
    Palette {
        dark: hsl(hue, 0.55, 0.18),
        main: hsl(hue + 25.0, 0.7, 0.45),
        accent: hsl(hue + 160.0, 0.75, 0.58),
        light: hsl(hue + 50.0, 0.85, 0.78),
    }
}

/// The color of a cover at (x, y), both in 0..1.
fn cover(seed: usize, x: f32, y: f32) -> [f32; 3] {
    let p = palette(seed);
    let mut color = mix(p.dark, p.main, (x + y) / 2.0);
    // Two soft glows.
    let glow = |cx: f32, cy: f32, r: f32| 1.0 - smooth(0.0, r, ((x - cx).powi(2) + (y - cy).powi(2)).sqrt());
    color = mix(color, p.accent, glow(0.78, 0.22, 0.55) * 0.75);
    color = mix(color, p.light, glow(0.2, 0.85, 0.4) * 0.45);
    let (dx, dy) = (x - 0.5, y - 0.52);
    let r = (dx * dx + dy * dy).sqrt();
    match seed % 4 {
        // Concentric rings.
        0 => {
            let ring = ((r * 38.0).sin() * 0.5 + 0.5) * (1.0 - smooth(0.18, 0.42, r));
            color = mix(color, p.light, ring * 0.55);
        }
        // A sun sinking behind horizontal bands.
        1 => {
            let sun = 1.0 - smooth(0.2, 0.215, r);
            let band = if y > 0.52 && ((y * 60.0) as i32) % 3 == 0 { 1.0 } else { 0.0 };
            color = mix(color, p.light, sun * (1.0 - band));
        }
        // Vertical stripes fading out.
        2 => {
            let stripe = if ((x * 14.0) as i32) % 2 == 0 { 1.0 } else { 0.0 };
            color = mix(color, p.accent, stripe * (1.0 - y) * 0.45);
        }
        // A diagonal fold.
        _ => {
            let fold = smooth(-0.01, 0.01, y - (1.0 - x) * 0.9 - 0.05);
            color = mix(color, mix(p.accent, p.light, y), fold * 0.6);
        }
    }
    color
}

fn artist(seed: usize, x: f32, y: f32) -> [f32; 3] {
    let p = palette(seed + 3);
    let r = ((x - 0.5).powi(2) + (y - 0.42).powi(2)).sqrt();
    let mut color = mix(p.main, p.dark, smooth(0.0, 0.75, r));
    // A soft head-and-shoulders shape.
    let head = 1.0 - smooth(0.15, 0.17, ((x - 0.5).powi(2) + (y - 0.42).powi(2)).sqrt());
    let shoulders = 1.0 - smooth(0.33, 0.35, ((x - 0.5).powi(2) * 0.8 + (y - 1.05).powi(2)).sqrt());
    color = mix(color, p.light, (head + shoulders).min(1.0) * 0.55);
    color
}

/// Four covers in a grid, like Spotify's playlist mosaics.
fn playlist(seed: usize, x: f32, y: f32) -> [f32; 3] {
    let col = (x >= 0.5) as usize;
    let row = (y >= 0.5) as usize;
    let tile = seed * 3 + row * 2 + col;
    cover(tile, (x * 2.0).fract(), (y * 2.0).fract())
}

/// RGBA pixels for a `demo:` URL, or `None` if it is not one.
pub fn pixels(url: &str, width: usize, height: usize) -> Option<Vec<u8>> {
    let mut parts = url.strip_prefix("demo:")?.split('/');
    let kind = parts.next()?;
    let seed: usize = parts.next()?.parse().ok()?;
    let paint: fn(usize, f32, f32) -> [f32; 3] = match kind {
        "cover" => cover,
        "artist" => artist,
        "playlist" => playlist,
        _ => return None,
    };
    let (width, height) = (width.max(1), height.max(1));
    let mut data = Vec::with_capacity(width * height * 4);
    for py in 0..height {
        for px in 0..width {
            let [r, g, b] = paint(
                seed,
                (px as f32 + 0.5) / width as f32,
                (py as f32 + 0.5) / height as f32,
            );
            data.extend_from_slice(&[
                (r.clamp(0.0, 1.0) * 255.0) as u8,
                (g.clamp(0.0, 1.0) * 255.0) as u8,
                (b.clamp(0.0, 1.0) * 255.0) as u8,
                255,
            ]);
        }
    }
    Some(data)
}

pub fn texture(url: &str, width: i32, height: i32) -> Option<gdk::Texture> {
    let (w, h) = (width.max(1) as usize, height.max(1) as usize);
    let data = pixels(url, w, h)?;
    let bytes = glib::Bytes::from_owned(data);
    Some(
        gdk::MemoryTexture::new(w as i32, h as i32, gdk::MemoryFormat::R8g8b8a8, &bytes, w * 4)
            .into(),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_demo_urls_paint() {
        assert!(pixels("https://example.com/a.png", 4, 4).is_none());
        assert!(pixels("demo:unknown/1/64", 4, 4).is_none());
        let data = pixels("demo:cover/3/64", 8, 4).unwrap();
        assert_eq!(data.len(), 8 * 4 * 4);
        assert!(data.chunks(4).all(|px| px[3] == 255));
    }

    #[test]
    fn seeds_give_different_art() {
        let a = pixels("demo:cover/1/64", 16, 16).unwrap();
        let b = pixels("demo:cover/2/64", 16, 16).unwrap();
        assert_ne!(a, b);
    }
}
