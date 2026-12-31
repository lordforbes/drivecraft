//! Renders the bundled SVG art (app icon, tray icons) to RGBA pixels.

pub const APP_ICON: &str = include_str!("../assets/app-icon.svg");
/// The root element of `APP_ICON`: a 1024-unit canvas with the 864-unit tile
/// at 80, 80, the margin of the macOS icon grid.
#[cfg(any(not(target_os = "macos"), test))]
const APP_ICON_ROOT: &str = r#"width="1024" height="1024" viewBox="0 0 1024 1024""#;

/// The app icon without the margin of the macOS icon grid: the tile fills the
/// image, as the Crafting Apps icons do on Windows and Linux.
#[cfg(any(not(target_os = "macos"), test))]
pub fn app_icon_tile() -> String {
    assert!(
        APP_ICON.contains(APP_ICON_ROOT),
        "app-icon.svg has a new root"
    );
    APP_ICON.replacen(
        APP_ICON_ROOT,
        r#"width="864" height="864" viewBox="80 80 864 864""#,
        1,
    )
}
// The icons of the tray (tray.rs).
#[cfg(any(target_os = "macos", target_os = "windows", target_os = "linux"))]
pub const TRAY_IDLE: &str = include_str!("../assets/icons/cloud.svg");
#[cfg(any(target_os = "macos", target_os = "windows", target_os = "linux"))]
pub const TRAY_SYNCING: &str = include_str!("../assets/icons/cloud-sync.svg");
#[cfg(any(target_os = "macos", target_os = "windows", target_os = "linux"))]
pub const TRAY_ERROR: &str = include_str!("../assets/icons/cloud-alert.svg");
#[cfg(any(target_os = "macos", target_os = "windows", target_os = "linux"))]
pub const TRAY_DONE: &str = include_str!("../assets/icons/cloud-check.svg");

/// Straight (not premultiplied) RGBA pixels of a square image.
pub struct Rgba {
    pub pixels: Vec<u8>,
    pub size: u32,
}

pub fn render(svg: &str, size: u32) -> Rgba {
    let pixels = pixmap(svg, size)
        .pixels()
        .iter()
        .flat_map(|p| {
            let c = p.demultiply();
            [c.red(), c.green(), c.blue(), c.alpha()]
        })
        .collect();
    Rgba { pixels, size }
}

fn pixmap(svg: &str, size: u32) -> resvg::tiny_skia::Pixmap {
    use resvg::{tiny_skia, usvg};
    let tree = usvg::Tree::from_str(svg, &usvg::Options::default()).expect("bundled SVG is valid");
    let mut pixmap = tiny_skia::Pixmap::new(size, size).expect("icon size is not zero");
    let s = tree.size();
    let scale = size as f32 / s.width().max(s.height());
    resvg::render(
        &tree,
        tiny_skia::Transform::from_scale(scale, scale),
        &mut pixmap.as_mut(),
    );
    pixmap
}

/// A Lucide icon in one color. Lucide icons draw with `currentColor`.
#[cfg(any(target_os = "macos", target_os = "windows", target_os = "linux"))]
pub fn lucide(svg: &str, color: &str) -> String {
    svg.replace("currentColor", color)
}

#[cfg(test)]
mod tests {
    /// Writes the macOS icon set for the app bundle. To update the icon:
    ///
    /// ```text
    /// cargo test -p drivecraft app_icon_set -- --ignored
    /// iconutil -c icns target/DriveCraft.iconset -o crates/app/assets/DriveCraft.icns
    /// ```
    #[test]
    #[ignore = "writes PNG files; run on demand"]
    fn app_icon_set() {
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../target/DriveCraft.iconset");
        std::fs::create_dir_all(&dir).unwrap();
        for size in [16, 32, 128, 256, 512] {
            for (scale, suffix) in [(1, ""), (2, "@2x")] {
                let name = format!("icon_{size}x{size}{suffix}.png");
                super::pixmap(super::APP_ICON, size * scale)
                    .save_png(dir.join(name))
                    .unwrap();
            }
        }
    }

    /// Writes the full-tile icon (no macOS margin) for Windows, Linux, the
    /// website, and the ArtCraft Launcher. `crates/app/assets/app-icon.md`
    /// says where each size goes.
    #[test]
    #[ignore = "writes PNG files; run on demand"]
    fn app_icon_tiles() {
        let dir =
            std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target/DriveCraft-tile");
        std::fs::create_dir_all(&dir).unwrap();
        let svg = super::app_icon_tile();
        for size in [16, 32, 48, 64, 128, 256, 512] {
            super::pixmap(&svg, size)
                .save_png(dir.join(format!("{size}.png")))
                .unwrap();
        }
    }

    #[test]
    fn app_icon_tile_has_no_margin() {
        let tile = super::pixmap(&super::app_icon_tile(), 64);
        // A corner is outside the rounded tile; the middle of an edge is on it.
        assert_eq!(tile.pixel(0, 0).unwrap().alpha(), 0);
        assert_eq!(tile.pixel(32, 0).unwrap().alpha(), 255);
        assert_eq!(tile.pixel(0, 32).unwrap().alpha(), 255);
    }
}
