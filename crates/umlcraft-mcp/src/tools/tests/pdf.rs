//! `export_image` to PDF. With the environment variable `UMLCRAFT_PDF_DIR` set to a folder,
//! the PDF is also written there to look at.

use super::*;

#[test]
fn diagrams_and_structograms_become_pages() {
    let mut host = Headless::new();
    let class = run(&mut host, "import_mermaid", json!({ "text": super::mermaid::CLASS }));
    let sequence = run(&mut host, "import_mermaid", json!({ "text": super::mermaid::SEQUENCE }));
    let tree = json!({ "title": "total(n)", "body": [
        { "kind": "instruction", "text": "s := 0" },
        { "kind": "while", "text": "while i < n", "body": [
            { "kind": "instruction", "text": "s := s + i" }] }] });
    let structogram = run(&mut host, "create_structogram", json!({ "structogram": tree }));
    let dir = std::env::temp_dir().join(format!("umlcraft-mcp-pdf-{}", std::process::id()));
    let path = dir.join("all.pdf");
    let pages = json!([
        class["diagrams"][0]["diagram"],
        sequence["diagrams"][0]["diagram"],
        structogram["id"],
    ]);
    let args = json!({ "diagrams": pages, "page": "a4", "path": path });
    let any = Access::any();
    ok(call(&mut host, &any, "export_image", &args));
    let pdf = std::fs::read(&path).unwrap();
    let text = String::from_utf8_lossy(&pdf);
    assert!(text.starts_with("%PDF-"));
    assert!(text.contains("/Count 3"), "three pages");
    assert!(text.contains("(Animals, Mermaid, total"), "the title names the diagrams");
    if let Some(out) = std::env::var_os("UMLCRAFT_PDF_DIR") {
        std::fs::write(Path::new(&out).join("all.pdf"), &pdf).unwrap();
    }

    // One diagram, the page as large as it; the shown one without `diagram`.
    let one = dir.join("one.pdf");
    ok(call(&mut host, &any, "export_image", &json!({ "path": one })));
    let pdf = std::fs::read(&one).unwrap();
    assert!(String::from_utf8_lossy(&pdf).contains("/Count 1"));
    if let Some(out) = std::env::var_os("UMLCRAFT_PDF_DIR") {
        std::fs::write(Path::new(&out).join("one.pdf"), &pdf).unwrap();
    }

    // `page` and `diagrams` only for a PDF; an unknown paper is refused.
    let access = any;
    let svg = json!({ "page": "a4", "path": dir.join("a.svg") });
    assert!(call(&mut host, &access, "export_image", &svg).is_error);
    let a5 = json!({ "page": "a5", "path": dir.join("a5.pdf") });
    assert!(call(&mut host, &access, "export_image", &a5).is_error);
    let both =
        json!({ "diagram": structogram["id"], "diagrams": pages, "path": dir.join("b.pdf") });
    assert!(call(&mut host, &access, "export_image", &both).is_error);
    std::fs::remove_dir_all(&dir).unwrap();
}

/// Astah's sample project, if Astah is installed: every diagram one page of one PDF.
#[test]
fn astahs_sample_project_becomes_one_pdf() {
    let sample = Path::new(r"C:\Program Files\astah-professional\Sample.asta");
    if !sample.exists() {
        return;
    }
    let model = umlcraft_asta::import(sample).unwrap().model;
    let mut host = Headless::with(umlcraft_model::Document::new(model), None);
    let document = run(&mut host, "get_document", json!({}));
    let ids: Vec<Value> =
        document["diagrams"].as_array().unwrap().iter().map(|d| d["id"].clone()).collect();
    let dir = std::env::temp_dir().join(format!("umlcraft-mcp-sample-pdf-{}", std::process::id()));
    let path = dir.join("sample.pdf");
    let args = json!({ "diagrams": ids, "page": "a4", "path": path });
    ok(call(&mut host, &Access::any(), "export_image", &args));
    let pdf = std::fs::read(&path).unwrap();
    assert!(String::from_utf8_lossy(&pdf).contains(&format!("/Count {}", ids.len())));
    if let Some(out) = std::env::var_os("UMLCRAFT_PDF_DIR") {
        std::fs::write(Path::new(&out).join("sample.pdf"), &pdf).unwrap();
    }
    std::fs::remove_dir_all(&dir).unwrap();
}
