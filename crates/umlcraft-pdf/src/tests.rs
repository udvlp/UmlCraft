use super::*;

fn fonts() -> Arc<fontdb::Database> {
    Arc::new(system_fonts())
}

const SVG: &str = r##"<svg xmlns="http://www.w3.org/2000/svg" width="200" height="100" viewBox="0 0 200 100">
<rect x="10" y="10" width="180" height="80" fill="#ffffcc" stroke="#000000" stroke-dasharray="4 2"/>
<text x="20" y="50" font-size="12" font-family="Arial, Helvetica, sans-serif">Kunde ÄÖÜ</text>
</svg>"##;

fn text(pdf: &[u8]) -> String {
    String::from_utf8_lossy(pdf).into_owned()
}

#[test]
fn a_page_fits_the_drawing() {
    let pdf = document(&[SVG], Page::Fit, fonts(), "Test", "UmlCraft").unwrap();
    let s = text(&pdf);
    assert!(s.starts_with("%PDF-"), "{}", &s[..20]);
    assert!(s.contains("/MediaBox [0 0 150 75]"), "{s}");
    assert_eq!(s.matches("/Type /Page\n").count() + s.matches("/Type /Page ").count(), 1);
}

#[test]
fn texts_embed_a_subset_of_their_font() {
    let fonts = fonts();
    if fonts.faces().next().is_none() {
        return;
    }
    let pdf = document(&[SVG], Page::Fit, fonts, "Test", "UmlCraft").unwrap();
    let s = text(&pdf);
    assert!(s.contains("/Subtype /Type0"), "no Type0 font");
    assert!(s.contains("/Identity-H"));
    assert!(s.contains("/FontFile2") || s.contains("/FontFile3"));
    assert!(s.contains("/ToUnicode"));
    // A subset, not the whole font: Arial alone is about 1 MB.
    assert!(pdf.len() < 100_000, "{} bytes", pdf.len());
}

#[test]
fn paper_turns_to_the_drawing_and_keeps_its_size() {
    let pdf = document(&[SVG, SVG], Page::Paper(Paper::A4), fonts(), "T", "U").unwrap();
    let s = text(&pdf);
    // Wider than tall: landscape.
    assert_eq!(s.matches("/MediaBox [0 0 841.89 595.28]").count(), 2, "{s}");
    assert!(s.contains("/Count 2"));
}

#[test]
fn nothing_to_write_is_an_error() {
    assert!(matches!(document(&[], Page::Fit, fonts(), "", ""), Err(Error::NoPages)));
    assert!(matches!(document(&["<svg"], Page::Fit, fonts(), "", ""), Err(Error::Svg(_))));
}

#[test]
fn pages_by_name() {
    assert_eq!(Page::parse("A4"), Some(Page::Paper(Paper::A4)));
    assert_eq!(Page::parse("fit"), Some(Page::Fit));
    assert_eq!(Page::parse("a5"), None);
}

/// Wherever fonts are installed, the generic families find one, so that no text is left out.
#[test]
fn generic_families_find_an_installed_font() {
    let fonts = system_fonts();
    if fonts.faces().next().is_none() {
        return;
    }
    for family in [fontdb::Family::SansSerif, fontdb::Family::Serif] {
        let query = fontdb::Query { families: &[family], ..fontdb::Query::default() };
        assert!(fonts.query(&query).is_some(), "{family:?}");
    }
}
