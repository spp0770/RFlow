use std::{fmt::Write, fs, path::PathBuf};

type Layer = (u32, Vec<[f32; 2]>);

// The two checked-in SVGs are the artwork for the website, desktop and app.
// Only simple filled polygons are supported. Compile them into static data so
// neither renderer needs an SVG library, file access or per-frame parsing.
fn artwork(name: &str, width: u32, height: u32, source: &mut String) -> Vec<Layer> {
    let path = format!("docs/{name}.svg");
    println!("cargo:rerun-if-changed={path}");
    let svg = fs::read_to_string(path).unwrap();
    let mut lines = svg.lines();
    assert!(
        lines
            .next()
            .unwrap()
            .ends_with(&format!("viewBox=\"0 0 {width} {height}\">"))
    );
    assert_eq!(lines.next_back(), Some("</svg>"));
    writeln!(source, "const {}: &[Layer] = &[", name.to_uppercase()).unwrap();
    let mut layers = vec![];
    for line in lines {
        let (rgb, points) = line
            .trim()
            .strip_prefix("<polygon fill=\"#")
            .unwrap()
            .strip_suffix("\"/>")
            .unwrap()
            .split_once("\" points=\"")
            .unwrap();
        let color = 0xff000000 | u32::from_str_radix(rgb, 16).unwrap();
        let points: Vec<[f32; 2]> = points
            .split_whitespace()
            .map(|pair| {
                let (x, y) = pair.split_once(',').unwrap();
                [x.parse().unwrap(), y.parse().unwrap()]
            })
            .collect();
        assert!((3..=16).contains(&points.len()));
        assert!(
            points
                .iter()
                .all(|&[x, y]| (0.0..=width as f32).contains(&x)
                    && (0.0..=height as f32).contains(&y))
        );
        writeln!(source, "({color}, &{points:?}),").unwrap();
        layers.push((color, points));
    }
    assert!(!layers.is_empty());
    source.push_str("];\n");
    layers
}

fn contains(points: &[[f32; 2]], x: f32, y: f32) -> bool {
    let mut prev = *points.last().unwrap();
    let mut inside = false;
    for &[u, v] in points {
        let [a, b] = prev;
        if (v > y) != (b > y) && x < u + (a - u) * (y - v) / (b - v) {
            inside = !inside;
        }
        prev = [u, v];
    }
    inside
}

// Supersample once at build time. Keep straight alpha for both SDL and ICO.
fn pixels(layers: &[Layer], n: u32) -> Vec<[u8; 4]> {
    // At small sizes a swept tip can round into a different pixel on one
    // side. Translate the whole foreground by fractions of a pixel, leaving
    // the original SVG, scale, angles and background tile untouched.
    // Offsets are measured in 1/32 of an output pixel.
    let (dx, dy) = match n {
        16 => (2, 9),
        20 => (0, 8),
        24 => (0, 6),
        32 => (1, 13),
        40 => (0, -3),
        48 => (0, 10),
        64 => (0, 7),
        128 => (-4, 4),
        _ => (0, 0),
    };
    let [dx, dy] = [dx, dy].map(|d| d as f32 * 2. / n as f32);
    let (tile, fan) = layers.split_first().unwrap();
    let mut margins = [[n; 4]; 2];
    let mut data = Vec::with_capacity((n * n) as usize);
    for y in 0..n {
        for x in 0..n {
            let mut rgb = [0u32; 3];
            let mut count = 0u32;
            let mut ink = 0;
            let at = |i: u32| (i as f32 + 0.5) * 16. / n as f32;
            for i in 0..16 {
                let (u, v) = (at(x * 4 + i % 4), at(y * 4 + i / 4));
                let foreground = fan
                    .iter()
                    .rev()
                    .find(|(_, pts)| contains(pts, u - dx, v - dy));
                ink += u32::from(foreground.is_some());
                if let Some((color, _)) =
                    foreground.or_else(|| contains(&tile.1, u, v).then_some(tile))
                {
                    for (dst, byte) in rgb.iter_mut().zip(&color.to_be_bytes()[1..]) {
                        *dst += u32::from(*byte);
                    }
                    count += 1;
                }
            }
            // Check both the faintest edge and the visible silhouette.
            for (bounds, threshold) in margins.iter_mut().zip([1, 7]) {
                if ink >= threshold {
                    for (inset, distance) in bounds.iter_mut().zip([x, n - 1 - x, y, n - 1 - y]) {
                        *inset = (*inset).min(distance);
                    }
                }
            }
            let [r, g, b] = rgb.map(|v| ((v + count / 2) / count.max(1)) as u8);
            data.push([r, g, b, ((count * 255 + 8) / 16) as u8]);
        }
    }
    for edges in margins {
        assert!(
            edges[0] > 0 && edges[0] < n && edges == [edges[0]; 4],
            "{n}px icon margins: {edges:?}"
        );
    }
    data
}

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    let out = PathBuf::from(std::env::var_os("OUT_DIR").unwrap());
    let mut source = String::new();
    let mark = artwork("rflow", 64, 64, &mut source);
    artwork("wordmark", 192, 36, &mut source);
    fs::write(out.join("brand.rs"), source).unwrap();
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("linux") {
        fs::write(out.join("rflow.rgba"), pixels(&mark, 48).as_flattened()).unwrap();
    }
    #[cfg(windows)]
    if std::env::var_os("CARGO_CFG_WINDOWS").is_some() {
        windows_icon(&mark, out.join("rflow.ico"));
    }
}

#[cfg(windows)]
fn windows_icon(layers: &[Layer], path: PathBuf) {
    let sizes = [16u32, 20, 24, 32, 40, 48, 64, 128];
    let mut icon = vec![0, 0, 1, 0, sizes.len() as u8, 0];
    let mut images = Vec::new();
    for n in sizes {
        let mask = n.div_ceil(32) * 4 * n;
        let size = n * n * 4 + mask;
        icon.extend([n as u8, n as u8, 0, 0, 1, 0, 32, 0]);
        icon.extend((40 + size).to_le_bytes());
        icon.extend((6 + sizes.len() as u32 * 16 + images.len() as u32).to_le_bytes());
        for v in [40, n, 2 * n, 0x200001, 0, size, 0, 0, 0, 0] {
            images.extend(v.to_le_bytes());
        }
        let mut transparent = vec![0u8; mask as usize];
        for (y, row) in pixels(layers, n).chunks_exact(n as usize).rev().enumerate() {
            for (x, &[r, g, b, a]) in row.iter().enumerate() {
                images.extend([b, g, r, a]);
                if a == 0 {
                    transparent[y * (mask / n) as usize + x / 8] |= 0x80 >> (x % 8);
                }
            }
        }
        images.extend(transparent);
    }
    icon.extend(images);
    fs::write(&path, icon).unwrap();
    winresource::WindowsResource::new()
        .set_icon(path.to_str().unwrap())
        .set("ProductName", "RFlow")
        .set("FileDescription", "RFlow fan controller")
        .set("OriginalFilename", "RFlow.exe")
        .compile()
        .unwrap();
}
