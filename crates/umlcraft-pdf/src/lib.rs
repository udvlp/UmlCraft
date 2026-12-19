//! SVG drawings as the pages of a PDF document.
//!
//! The SVG exports of diagrams and structograms are parsed by usvg, which lays out their texts
//! with the system's fonts, and each becomes one page: paths stay vectors, and texts are
//! written with their glyphs in subsets of those fonts, embedded, so that the text can be
//! searched and copied. What the exports never contain is left out: gradients and patterns
//! are filled with a color of theirs, masks and filters are not drawn, and of the images only
//! SVG ones (pictures in diagrams) are drawn.

use std::collections::{BTreeMap, HashMap};
use std::sync::Arc;

use pdf_writer::types::{
    CidFontType, FontFlags, LineCapStyle, LineJoinStyle, SystemInfo, UnicodeCmap,
};
use pdf_writer::{Content, Filter, Finish, Name, Pdf, Rect, Ref, Str, TextStr};
use resvg::usvg::{self, Transform, fontdb, tiny_skia_path as path};

/// Points per CSS pixel: SVG sizes are pixels at 96 dpi, PDF's are points at 72.
const PT_PER_PX: f32 = 0.75;

/// Where a drawing goes on its page.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Page {
    /// The page is as large as the drawing: for placing it in another document.
    #[default]
    Fit,
    /// A sheet of paper, turned to the drawing's shape. The drawing keeps its size and sits at
    /// the top, centered; one larger than the sheet is made smaller to fit.
    Paper(Paper),
}

/// The paper sizes [`Page::Paper`] offers.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Paper {
    A4,
    A3,
    Letter,
}

impl Paper {
    /// Width and height upright, in points.
    fn size(self) -> (f32, f32) {
        match self {
            Paper::A4 => (595.28, 841.89),
            Paper::A3 => (841.89, 1190.55),
            Paper::Letter => (612.0, 792.0),
        }
    }
}

impl Page {
    /// The page for a name as the MCP server and the CLI take it: `fit`, `a4`, `a3`, `letter`.
    pub fn parse(name: &str) -> Option<Page> {
        Some(match name.to_ascii_lowercase().as_str() {
            "fit" => Page::Fit,
            "a4" => Page::Paper(Paper::A4),
            "a3" => Page::Paper(Paper::A3),
            "letter" => Page::Paper(Paper::Letter),
            _ => return None,
        })
    }
}

/// The margin around a drawing on paper: 15 mm.
const MARGIN: f32 = 15.0 * 72.0 / 25.4;

/// Why no PDF came out.
#[derive(Debug)]
pub enum Error {
    /// A drawing is no SVG usvg reads.
    Svg(usvg::Error),
    /// A drawing has no size.
    Empty,
    /// Nothing to write.
    NoPages,
}

impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Error::Svg(err) => write!(f, "the drawing could not be read: {err}"),
            Error::Empty => f.write_str("the drawing is empty"),
            Error::NoPages => f.write_str("there is nothing to write"),
        }
    }
}

impl std::error::Error for Error {}

/// The fonts generic families fall back to, best first: Arial, which the drawings name, then
/// fonts with its metrics (Liberation Sans, Arimo), then what Linux systems usually have.
const SANS_SERIF: [&str; 7] =
    ["Arial", "Liberation Sans", "Arimo", "Helvetica", "Nimbus Sans", "DejaVu Sans", "Noto Sans"];

/// The system's fonts for drawing SVG, as PNG and PDF. fontdb takes Arial for `sans-serif`
/// and Times New Roman for `serif`, which usvg falls back to when no family of a text is
/// installed. A Linux system without Microsoft's fonts has neither, and its texts would be
/// left out: there both families are set to the first installed font of [`SANS_SERIF`], or
/// to any font at all.
pub fn system_fonts() -> fontdb::Database {
    let mut fonts = fontdb::Database::new();
    fonts.load_system_fonts();
    let installed =
        |name: &str| fonts.faces().any(|face| face.families.iter().any(|(n, _)| n == name));
    let sans =
        SANS_SERIF.into_iter().find(|name| installed(name)).map(str::to_owned).or_else(|| {
            fonts.faces().find_map(|face| face.families.first()).map(|(n, _)| n.clone())
        });
    let times = installed("Times New Roman");
    if let Some(sans) = sans {
        if !times {
            fonts.set_serif_family(sans.clone());
        }
        fonts.set_sans_serif_family(sans);
    }
    fonts
}

/// A PDF of the SVG documents `svgs`, one page each, their texts laid out with `fonts`.
/// `title` becomes the document's title, `creator` the program named as its maker.
pub fn document(
    svgs: &[&str],
    page: Page,
    fonts: Arc<fontdb::Database>,
    title: &str,
    creator: &str,
) -> Result<Vec<u8>, Error> {
    if svgs.is_empty() {
        return Err(Error::NoPages);
    }
    let options = usvg::Options { fontdb: fonts.clone(), ..usvg::Options::default() };
    let trees = svgs
        .iter()
        .map(|svg| usvg::Tree::from_str(svg, &options).map_err(Error::Svg))
        .collect::<Result<Vec<_>, _>>()?;
    let mut writer = Writer::new(fonts);
    let catalog = writer.next();
    let tree_id = writer.next();
    let info = writer.next();
    let mut pages = Vec::new();
    for tree in &trees {
        pages.push(writer.page(tree, page)?);
    }
    let page_ids: Vec<Ref> = pages.iter().map(|_| writer.next()).collect();
    for (written, &id) in pages.iter().zip(&page_ids) {
        let contents = writer.next();
        let data = deflate(&written.content);
        writer.pdf.stream(contents, &data).filter(Filter::FlateDecode);
        let mut page = writer.pdf.page(id);
        page.media_box(Rect::new(0.0, 0.0, written.size.0, written.size.1));
        page.parent(tree_id);
        page.contents(contents);
        let mut resources = page.resources();
        let mut fonts = resources.fonts();
        for font in writer.fonts.values() {
            fonts.pair(Name(font.name.as_bytes()), font.id);
        }
        fonts.finish();
        let mut states = resources.ext_g_states();
        for (name, id) in writer.alphas.values() {
            states.pair(Name(name.as_bytes()), *id);
        }
    }
    writer.pdf.pages(tree_id).kids(page_ids.iter().copied()).count(page_ids.len() as i32);
    writer.pdf.catalog(catalog).pages(tree_id);
    let mut document_info = writer.pdf.document_info(info);
    document_info.title(TextStr(title));
    document_info.creator(TextStr(creator));
    document_info.producer(TextStr(creator));
    document_info.finish();
    writer.write_alphas();
    writer.write_fonts();
    Ok(writer.pdf.finish())
}

/// The streams of a page before it is written.
struct Written {
    content: Vec<u8>,
    size: (f32, f32),
}

/// A font the pages use, gathered while they are written.
struct UsedFont {
    /// Its name in the pages' resources.
    name: String,
    /// The Type0 font object.
    id: Ref,
    /// The font's units per em.
    units_per_em: f32,
    /// Glyph ids in the subset, from the font's own.
    glyphs: subsetter::GlyphRemapper,
    /// The text each glyph of the subset stands for, for copying and searching.
    texts: BTreeMap<u16, String>,
}

struct Writer {
    pdf: Pdf,
    fontdb: Arc<fontdb::Database>,
    next: Ref,
    fonts: HashMap<fontdb::ID, UsedFont>,
    /// The graphics states for fill and stroke opacity (in thousandths): their names and ids.
    alphas: BTreeMap<(u16, u16), (String, Ref)>,
}

impl Writer {
    fn new(fontdb: Arc<fontdb::Database>) -> Self {
        Writer {
            pdf: Pdf::new(),
            fontdb,
            next: Ref::new(1),
            fonts: HashMap::new(),
            alphas: BTreeMap::new(),
        }
    }

    fn next(&mut self) -> Ref {
        self.next.bump()
    }

    /// The content of the page showing `tree`.
    fn page(&mut self, tree: &usvg::Tree, page: Page) -> Result<Written, Error> {
        let (width, height) = (tree.size().width() * PT_PER_PX, tree.size().height() * PT_PER_PX);
        if !(width > 0.0 && height > 0.0) {
            return Err(Error::Empty);
        }
        let (size, scale, x, top) = match page {
            Page::Fit => ((width, height), 1.0, 0.0, 0.0),
            Page::Paper(paper) => {
                let (short, long) = paper.size();
                let size = if width > height { (long, short) } else { (short, long) };
                let room = (size.0 - 2.0 * MARGIN, size.1 - 2.0 * MARGIN);
                let scale = (room.0 / width).min(room.1 / height).min(1.0);
                (size, scale, (size.0 - width * scale) / 2.0, MARGIN)
            }
        };
        let mut content = Content::new();
        // From the SVG's pixels, y downwards, to the page's points, y upwards.
        let k = scale * PT_PER_PX;
        content.transform([k, 0.0, 0.0, -k, x, size.1 - top]);
        self.group(&mut content, tree.root(), 1.0);
        Ok(Written { content: content.finish().into_vec(), size })
    }

    fn group(&mut self, content: &mut Content, group: &usvg::Group, opacity: f32) {
        let opacity = opacity * group.opacity().get();
        content.save_state();
        let ts = group.transform();
        if !ts.is_identity() {
            content.transform(matrix(ts));
        }
        if let Some(clip) = group.clip_path() {
            content.transform(matrix(clip.transform()));
            let mut any = false;
            clip_paths(content, clip.root(), Transform::identity(), &mut any);
            if any {
                content.clip_nonzero();
                content.end_path();
            }
            content.transform(matrix(clip.transform().invert().unwrap_or_default()));
        }
        for node in group.children() {
            match node {
                usvg::Node::Group(g) => self.group(content, g, opacity),
                usvg::Node::Path(p) => self.path(content, p, opacity),
                usvg::Node::Text(t) => self.text(content, t, opacity),
                usvg::Node::Image(image) => {
                    if let (true, usvg::ImageKind::SVG(tree)) = (image.is_visible(), image.kind()) {
                        self.group(content, tree.root(), opacity);
                    }
                }
            }
        }
        content.restore_state();
    }

    fn path(&mut self, content: &mut Content, p: &usvg::Path, opacity: f32) {
        if !p.is_visible() {
            return;
        }
        let fill = p.fill();
        let stroke = p.stroke();
        let fill_first = p.paint_order() == usvg::PaintOrder::FillAndStroke;
        let alpha = |o: Option<f32>| o.map_or(1.0, |o| o * opacity);
        self.set_alpha(
            content,
            alpha(fill.map(|f| f.opacity().get())),
            alpha(stroke.map(|s| s.opacity().get())),
        );
        if let Some(fill) = fill {
            set_fill(content, fill.paint());
        }
        if let Some(stroke) = stroke {
            set_stroke(content, stroke);
        }
        let even_odd = fill.is_some_and(|f| f.rule() == usvg::FillRule::EvenOdd);
        match (fill.is_some(), stroke.is_some()) {
            (true, true) if fill_first => {
                draw(content, p.data(), Transform::identity());
                if even_odd {
                    content.fill_even_odd_and_stroke();
                } else {
                    content.fill_nonzero_and_stroke();
                }
            }
            (true, true) => {
                draw(content, p.data(), Transform::identity());
                content.stroke();
                draw(content, p.data(), Transform::identity());
                fill_path(content, even_odd);
            }
            (true, false) => {
                draw(content, p.data(), Transform::identity());
                fill_path(content, even_odd);
            }
            (false, true) => {
                draw(content, p.data(), Transform::identity());
                content.stroke();
            }
            (false, false) => {}
        }
    }

    /// A text: each span's decoration as paths, its glyphs as text in the embedded font.
    fn text(&mut self, content: &mut Content, text: &usvg::Text, opacity: f32) {
        for span in text.layouted() {
            if !span.visible {
                continue;
            }
            let Some(fill) = &span.fill else { continue };
            let decorations = [&span.underline, &span.overline, &span.line_through];
            for line in decorations.into_iter().flatten() {
                self.path(content, line, opacity);
            }
            self.set_alpha(content, fill.opacity().get() * opacity, 1.0);
            set_fill(content, fill.paint());
            content.begin_text();
            let mut current = None;
            for glyph in &span.positioned_glyphs {
                let Ok(gid) = u16::try_from(glyph.id.0) else { continue };
                let used = self.font(glyph.font);
                let cid = used.glyphs.remap(gid);
                if !glyph.text.is_empty() {
                    used.texts.entry(cid).or_insert_with(|| glyph.text.clone());
                }
                let (name, em) = (used.name.clone(), used.units_per_em);
                if current.as_ref() != Some(&name) {
                    content.set_font(Name(name.as_bytes()), 1.0);
                    current = Some(name);
                }
                // The glyph's em square, y upwards, to the drawing: the outline transform
                // takes font units, the font is set at one em.
                let ts = glyph.outline_transform().pre_scale(em, em);
                content.set_text_matrix(matrix(ts));
                content.show(Str(&cid.to_be_bytes()));
            }
            content.end_text();
        }
    }

    fn font(&mut self, id: fontdb::ID) -> &mut UsedFont {
        let count = self.fonts.len();
        let next = &mut self.next;
        let fontdb = &self.fontdb;
        self.fonts.entry(id).or_insert_with(|| {
            let mut glyphs = subsetter::GlyphRemapper::new();
            glyphs.remap(0);
            let units_per_em = fontdb
                .with_face_data(id, |data, index| {
                    ttf_parser::Face::parse(data, index).ok().map(|f| f.units_per_em())
                })
                .flatten()
                .unwrap_or(1000);
            UsedFont {
                name: format!("F{}", count + 1),
                id: next.bump(),
                units_per_em: f32::from(units_per_em),
                glyphs,
                texts: BTreeMap::new(),
            }
        })
    }

    /// Sets the opacity of fill and stroke, through a graphics state for each pair used.
    fn set_alpha(&mut self, content: &mut Content, fill: f32, stroke: f32) {
        let key =
            ((fill.clamp(0.0, 1.0) * 1000.0) as u16, (stroke.clamp(0.0, 1.0) * 1000.0) as u16);
        let count = self.alphas.len();
        let next = &mut self.next;
        let (name, _) =
            self.alphas.entry(key).or_insert_with(|| (format!("A{}", count + 1), next.bump()));
        content.set_parameters(Name(name.as_bytes()));
    }

    fn write_alphas(&mut self) {
        for (&(fill, stroke), (_, id)) in &self.alphas {
            self.pdf
                .ext_graphics(*id)
                .non_stroking_alpha(f32::from(fill) / 1000.0)
                .stroking_alpha(f32::from(stroke) / 1000.0);
        }
    }

    /// Writes each font used: a Type0 font over a CID font with a subset of the font program,
    /// and a ToUnicode map back to the text.
    fn write_fonts(&mut self) {
        let fontdb = self.fontdb.clone();
        let mut fonts: Vec<(fontdb::ID, UsedFont)> = self.fonts.drain().collect();
        fonts.sort_by(|a, b| a.1.name.cmp(&b.1.name));
        for (id, used) in fonts {
            let written = fontdb.with_face_data(id, |data, index| {
                let face = ttf_parser::Face::parse(data, index).ok()?;
                let subset = subsetter::subset(data, index, &used.glyphs).ok()?;
                Some(FontData::of(&face, &used, subset, &fontdb, id))
            });
            let Some(Some(font)) = written else { continue };
            self.write_font(&used, font);
        }
    }

    fn write_font(&mut self, used: &UsedFont, font: FontData) {
        let cid_id = self.next();
        let descriptor = self.next();
        let file = self.next();
        let cmap_id = self.next();
        let base = format!("{}+{}", subset_tag(&font.postscript), font.postscript);
        let system =
            SystemInfo { registry: Str(b"Adobe"), ordering: Str(b"Identity"), supplement: 0 };
        self.pdf
            .type0_font(used.id)
            .base_font(Name(base.as_bytes()))
            .encoding_predefined(Name(b"Identity-H"))
            .descendant_font(cid_id)
            .to_unicode(cmap_id);
        let mut cid = self.pdf.cid_font(cid_id);
        cid.subtype(if font.cff { CidFontType::Type0 } else { CidFontType::Type2 });
        cid.base_font(Name(base.as_bytes()));
        cid.system_info(system);
        cid.font_descriptor(descriptor);
        cid.default_width(0.0);
        if !font.cff {
            cid.cid_to_gid_map_predefined(Name(b"Identity"));
        }
        cid.widths().consecutive(0, font.widths.iter().copied());
        cid.finish();
        let mut fd = self.pdf.font_descriptor(descriptor);
        fd.name(Name(base.as_bytes()))
            .flags(font.flags)
            .bbox(font.bbox)
            .italic_angle(font.italic_angle)
            .ascent(font.ascent)
            .descent(font.descent)
            .cap_height(font.cap_height)
            .stem_v(80.0);
        if font.cff {
            fd.font_file3(file);
        } else {
            fd.font_file2(file);
        }
        fd.finish();
        let data = deflate(&font.program);
        let mut stream = self.pdf.stream(file, &data);
        stream.filter(Filter::FlateDecode);
        if font.cff {
            stream.pair(Name(b"Subtype"), Name(b"OpenType"));
        }
        stream.finish();
        let mut cmap = UnicodeCmap::new(Name(b"Custom"), system);
        for (&cid, text) in &used.texts {
            cmap.pair_with_multiple(cid, text.chars());
        }
        let cmap = cmap.finish();
        self.pdf.cmap(cmap_id, &cmap).name(Name(b"Custom")).system_info(system);
    }
}

/// What a font's objects say of it, read from the font program.
struct FontData {
    postscript: String,
    cff: bool,
    program: Vec<u8>,
    /// The advance of each glyph of the subset, in thousandths of an em.
    widths: Vec<f32>,
    flags: FontFlags,
    bbox: Rect,
    italic_angle: f32,
    ascent: f32,
    descent: f32,
    cap_height: f32,
}

impl FontData {
    fn of(
        face: &ttf_parser::Face,
        used: &UsedFont,
        program: Vec<u8>,
        fontdb: &fontdb::Database,
        id: fontdb::ID,
    ) -> FontData {
        let em = f32::from(face.units_per_em());
        let to_pdf = |v: f32| v / em * 1000.0;
        let widths = used
            .glyphs
            .remapped_gids()
            .map(|old| {
                to_pdf(f32::from(face.glyph_hor_advance(ttf_parser::GlyphId(old)).unwrap_or(0)))
            })
            .collect();
        let postscript = fontdb
            .face(id)
            .map(|f| f.post_script_name.clone())
            .filter(|n| !n.is_empty())
            .unwrap_or_else(|| used.name.clone())
            .chars()
            .filter(|c| c.is_ascii_graphic() && !"[](){}<>/%#".contains(*c))
            .collect();
        let mut flags = FontFlags::SYMBOLIC;
        if face.is_italic() {
            flags |= FontFlags::ITALIC;
        }
        if face.is_monospaced() {
            flags |= FontFlags::FIXED_PITCH;
        }
        let b = face.global_bounding_box();
        FontData {
            postscript,
            cff: face.tables().cff.is_some(),
            program,
            widths,
            flags,
            bbox: Rect::new(
                to_pdf(f32::from(b.x_min)),
                to_pdf(f32::from(b.y_min)),
                to_pdf(f32::from(b.x_max)),
                to_pdf(f32::from(b.y_max)),
            ),
            italic_angle: face.italic_angle(),
            ascent: to_pdf(f32::from(face.ascender())),
            descent: to_pdf(f32::from(face.descender())),
            cap_height: to_pdf(f32::from(face.capital_height().unwrap_or(face.ascender()))),
        }
    }
}

/// The six capital letters that mark a font as a subset, the same for the same font.
fn subset_tag(name: &str) -> String {
    let mut hash: u32 = 2166136261;
    for b in name.bytes() {
        hash = (hash ^ u32::from(b)).wrapping_mul(16777619);
    }
    (0..6).map(|i| char::from(b'A' + ((hash >> (i * 5)) % 26) as u8)).collect()
}

fn matrix(ts: Transform) -> [f32; 6] {
    [ts.sx, ts.ky, ts.kx, ts.sy, ts.tx, ts.ty]
}

fn set_fill(content: &mut Content, paint: &usvg::Paint) {
    let (r, g, b) = color(paint);
    content.set_fill_rgb(r, g, b);
}

fn set_stroke(content: &mut Content, stroke: &usvg::Stroke) {
    let (r, g, b) = color(stroke.paint());
    content.set_stroke_rgb(r, g, b);
    content.set_line_width(stroke.width().get());
    content.set_line_cap(match stroke.linecap() {
        usvg::LineCap::Butt => LineCapStyle::ButtCap,
        usvg::LineCap::Round => LineCapStyle::RoundCap,
        usvg::LineCap::Square => LineCapStyle::ProjectingSquareCap,
    });
    content.set_line_join(match stroke.linejoin() {
        usvg::LineJoin::Miter | usvg::LineJoin::MiterClip => LineJoinStyle::MiterJoin,
        usvg::LineJoin::Round => LineJoinStyle::RoundJoin,
        usvg::LineJoin::Bevel => LineJoinStyle::BevelJoin,
    });
    content.set_miter_limit(stroke.miterlimit().get());
    match stroke.dasharray() {
        Some(dashes) => content.set_dash_pattern(dashes.iter().copied(), stroke.dashoffset()),
        None => content.set_dash_pattern(std::iter::empty(), 0.0),
    };
}

/// A paint's color in 0…1; gradients and patterns, which the exports do not use, by their
/// first color.
fn color(paint: &usvg::Paint) -> (f32, f32, f32) {
    let c = match paint {
        usvg::Paint::Color(c) => *c,
        usvg::Paint::LinearGradient(g) => {
            g.stops().first().map_or(usvg::Color::black(), |s| s.color())
        }
        usvg::Paint::RadialGradient(g) => {
            g.stops().first().map_or(usvg::Color::black(), |s| s.color())
        }
        usvg::Paint::Pattern(_) => usvg::Color::black(),
    };
    (f32::from(c.red) / 255.0, f32::from(c.green) / 255.0, f32::from(c.blue) / 255.0)
}

fn fill_path(content: &mut Content, even_odd: bool) {
    if even_odd {
        content.fill_even_odd();
    } else {
        content.fill_nonzero();
    }
}

/// Writes the segments of `data`, mapped by `ts`, as the current path.
fn draw(content: &mut Content, data: &path::Path, ts: Transform) {
    let map = |p: path::Point| {
        let mut p = p;
        ts.map_point(&mut p);
        (p.x, p.y)
    };
    let mut last = (0.0, 0.0);
    for segment in data.segments() {
        match segment {
            path::PathSegment::MoveTo(p) => {
                last = map(p);
                content.move_to(last.0, last.1);
            }
            path::PathSegment::LineTo(p) => {
                last = map(p);
                content.line_to(last.0, last.1);
            }
            path::PathSegment::QuadTo(c, p) => {
                let (c, p) = (map(c), map(p));
                // The cubic curve of the same shape.
                let c1 = (last.0 + 2.0 / 3.0 * (c.0 - last.0), last.1 + 2.0 / 3.0 * (c.1 - last.1));
                let c2 = (p.0 + 2.0 / 3.0 * (c.0 - p.0), p.1 + 2.0 / 3.0 * (c.1 - p.1));
                content.cubic_to(c1.0, c1.1, c2.0, c2.1, p.0, p.1);
                last = p;
            }
            path::PathSegment::CubicTo(c1, c2, p) => {
                let (c1, c2, p) = (map(c1), map(c2), map(p));
                content.cubic_to(c1.0, c1.1, c2.0, c2.1, p.0, p.1);
                last = p;
            }
            path::PathSegment::Close => {
                content.close_path();
            }
        }
    }
}

/// The paths of a clip path's group, mapped by `ts`, as one path; `any` tells whether there
/// was one.
fn clip_paths(content: &mut Content, group: &usvg::Group, ts: Transform, any: &mut bool) {
    let ts = ts.pre_concat(group.transform());
    for node in group.children() {
        match node {
            usvg::Node::Group(g) => clip_paths(content, g, ts, any),
            usvg::Node::Path(p) => {
                draw(content, p.data(), ts);
                *any = true;
            }
            usvg::Node::Text(t) => clip_paths(content, t.flattened(), ts, any),
            usvg::Node::Image(_) => {}
        }
    }
}

fn deflate(data: &[u8]) -> Vec<u8> {
    miniz_oxide::deflate::compress_to_vec_zlib(data, 6)
}

#[cfg(test)]
mod tests;
