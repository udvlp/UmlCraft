//! Pictures on diagrams (`Shape::Image`): their SVG documents rasterized at the size the
//! canvas draws them, kept until their text or that size changes.

use std::collections::{HashMap, HashSet};
use std::hash::{Hash, Hasher};
use std::sync::Arc;

use gpui_kit::*;
use umlcraft_model::Id;

/// The largest side, in device pixels, a picture is rasterized at; larger ones are stretched.
const MAX_SIDE: i32 = 4096;

/// The largest SVG file taken as a picture.
pub const MAX_BYTES: u64 = 4 * 1024 * 1024;

/// How large a dropped picture starts at most, in diagram units, on its longer side.
const MAX_START: f32 = 300.0;

/// The rasterized pictures of the diagram shown, by presentation.
#[derive(Default)]
pub struct Images {
    entries: HashMap<Id, Entry>,
    /// Pictures painted in the frame being painted; the others are dropped at its end.
    used: HashSet<Id>,
}

struct Entry {
    hash: u64,
    /// `None` when the text is no SVG that can be drawn.
    parsed: Option<ParsedSvg>,
    image: Option<(Size<DevicePixels>, Arc<RenderImage>)>,
}

impl Images {
    /// Paints the picture `id` with SVG text `svg` into `bounds`.
    pub fn paint(
        &mut self,
        id: Id,
        svg: &str,
        bounds: Bounds<Pixels>,
        window: &mut Window,
        cx: &App,
    ) {
        self.used.insert(id);
        let hash = {
            let mut h = std::collections::hash_map::DefaultHasher::new();
            svg.hash(&mut h);
            h.finish()
        };
        let renderer = cx.svg_renderer();
        let entry = self.entries.entry(id).or_insert_with(|| Entry {
            hash: hash.wrapping_add(1),
            parsed: None,
            image: None,
        });
        if entry.hash != hash {
            entry.hash = hash;
            entry.parsed = renderer.parse_svg(svg.as_bytes()).ok();
            if let Some((_, old)) = entry.image.take() {
                window.drop_image(old).ok();
            }
        }
        let Some(parsed) = &entry.parsed else { return };
        let scale = window.scale_factor();
        let side = |v: Pixels| ((f32::from(v) * scale).round() as i32).clamp(1, MAX_SIDE);
        let size = Size::new(
            DevicePixels::from(side(bounds.size.width)),
            DevicePixels::from(side(bounds.size.height)),
        );
        if entry.image.as_ref().is_none_or(|(s, _)| *s != size) {
            if let Some((_, old)) = entry.image.take() {
                window.drop_image(old).ok();
            }
            if let Ok(image) = renderer.render_parsed(parsed, SvgSize::ExactSize(size)) {
                entry.image = Some((size, image));
            }
        }
        if let Some((_, image)) = &entry.image {
            window.paint_image(bounds, bounds, Corners::default(), image.clone(), 0, false).ok();
        }
    }

    /// Forgets the pictures not painted since the last call, freeing their rasters.
    pub fn end_frame(&mut self, window: &mut Window) {
        let used = std::mem::take(&mut self.used);
        let gone: Vec<Id> = self.entries.keys().copied().filter(|id| !used.contains(id)).collect();
        for id in gone {
            if let Some((_, image)) = self.entries.remove(&id).and_then(|e| e.image) {
                window.drop_image(image).ok();
            }
        }
    }
}

/// The size a picture starts at: the SVG's own, scaled down to at most [`MAX_START`] on its
/// longer side. `None` if the text is no SVG.
pub fn start_size(svg: &str) -> Option<(f32, f32)> {
    let tree =
        resvg::usvg::Tree::from_data(svg.as_bytes(), &resvg::usvg::Options::default()).ok()?;
    let size = tree.size();
    let (w, h) = (size.width(), size.height());
    if !(w > 0.0 && h > 0.0) {
        return None;
    }
    let scale = (MAX_START / w.max(h)).min(1.0);
    Some((w * scale, h * scale))
}

#[cfg(test)]
mod tests {
    use super::start_size;

    #[test]
    fn a_picture_starts_at_its_own_size_up_to_300() {
        let svg = |w: u32, h: u32| {
            format!(r#"<svg xmlns="http://www.w3.org/2000/svg" width="{w}" height="{h}"/>"#)
        };
        assert_eq!(start_size(&svg(100, 60)), Some((100.0, 60.0)));
        assert_eq!(start_size(&svg(600, 300)), Some((300.0, 150.0)));
        assert_eq!(start_size("no picture"), None);
        // As SVG Repo writes them: a DOCTYPE, sizes in px and a viewBox of other units.
        let repo = r#"<!DOCTYPE svg PUBLIC "-//W3C//DTD SVG 1.1//EN" "http://www.w3.org/Graphics/SVG/1.1/DTD/svg11.dtd">
<svg height="100px" width="100px" viewBox="-153.6 -153.6 819.20 819.20" xmlns="http://www.w3.org/2000/svg"><path d="M0 0H512V512Z"/></svg>"#;
        assert_eq!(start_size(repo), Some((100.0, 100.0)));
    }
}
