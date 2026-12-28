#[cfg(windows)]
fn main() {
    if std::env::var_os("CARGO_CFG_WINDOWS").is_none() {
        return;
    }
    // A six-vane impeller, rendered at each shell icon size.
    let sizes = [16u32, 24, 32, 48, 64, 128];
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
        for y in (0..n).rev() {
            for x in 0..n {
                let mut count = 0;
                for i in 0..16 {
                    let f = |pos: u32, s: u32| {
                        (pos as f32 + (s as f32 + 0.5) / 4.) * 2. / n as f32 - 1.
                    };
                    let (u, v) = (f(x, i % 4), f(y, i / 4));
                    let r = u.hypot(v);
                    let a = (v.atan2(u) + r * 0.95).rem_euclid(std::f32::consts::PI / 3.);
                    if r < 0.18
                        || ((0.26..0.98).contains(&r)
                            && a < 0.79
                            && (r - 0.60).powi(2) + (a - 0.4).powi(2) * 0.55 < 0.132)
                    {
                        count += 1;
                    }
                }
                images.extend([188, 229, 90, (count * 255 / 16) as u8]);
            }
        }
        images.resize(images.len() + mask as usize, 0);
    }
    icon.extend(images);
    let path = std::path::PathBuf::from(std::env::var_os("OUT_DIR").unwrap()).join("rflow.ico");
    std::fs::write(&path, icon).unwrap();
    winresource::WindowsResource::new()
        .set_icon(path.to_str().unwrap())
        .set("ProductName", "RFlow")
        .set("FileDescription", "RFlow fan controller")
        .set("OriginalFilename", "RFlow.exe")
        .compile()
        .unwrap();
    println!("cargo:rerun-if-changed=build.rs");
}
#[cfg(not(windows))]
fn main() {}
