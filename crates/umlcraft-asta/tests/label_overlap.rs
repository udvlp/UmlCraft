//! Measures how much the labels of lines cover each other, lines and nodes once a diagram is
//! arranged, over the diagrams of the local examples: every label is put back where the layout
//! places it (as for a diagram drawn in UmlCraft), then the diagram is arranged. Run by hand:
//!
//! `cargo test -p umlcraft-asta --test label_overlap -- --ignored --nocapture`
//!
//! With `UMLCRAFT_LABELS_OUT` set to a folder, the SVGs of the worst diagrams go there.

mod common;

use std::path::{Path, PathBuf};

use common::{asta_files, astah_home};
use umlcraft_model::{Document, EdgeLabels, ElementKind, Id, Shape};
use umlcraft_notation::layout;
use umlcraft_notation::quality::{LabelCover, label_cover_detailed};
use umlcraft_notation::scene::{self, ApproxMeasure, Preview, Scene};

/// What the labels of `scene` cover; `general` tells the generalization lines (by
/// presentation). With `UMLCRAFT_LABELS_VERBOSE` set, prints each label that covers something.
fn cover(scene: &Scene, general: &dyn Fn(Id) -> bool) -> LabelCover {
    let (out, hits) = label_cover_detailed(scene, general, &ApproxMeasure);
    if std::env::var_os("UMLCRAFT_LABELS_VERBOSE").is_some() {
        for h in hits {
            println!(
                "    {:24} labels {:6.1} lines {:6.1} (own {:5.1}) nodes {:6.1}",
                h.text, h.labels, h.lines, h.own_line, h.nodes
            );
        }
    }
    out
}

#[test]
#[ignore = "a measurement, run by hand"]
fn labels_of_arranged_diagrams() {
    let repo = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let mut files = Vec::new();
    asta_files(&repo.join("examples"), &mut files);
    let sample = astah_home().join("Sample.asta");
    if sample.exists() {
        files.push(sample);
    }
    files.sort();
    let out_dir = std::env::var_os("UMLCRAFT_LABELS_OUT").map(PathBuf::from);
    let mut all = LabelCover::default();
    let mut by_kind: std::collections::BTreeMap<String, LabelCover> = Default::default();
    let mut worst: Vec<(f32, String, String)> = Vec::new();
    for path in &files {
        let Ok(imported) = umlcraft_asta::import(path) else { continue };
        let mut doc = Document::new(imported.model);
        let diagrams: Vec<(Id, String, umlcraft_model::DiagramKind)> = doc
            .model()
            .elements()
            .filter_map(|e| Some((e.id(), e.name().to_owned(), e.kind().as_diagram()?)))
            .filter(|(_, _, k)| layout::can_arrange(*k))
            .collect();
        for (d, name, kind) in diagrams {
            let ok = doc.edit("arrange", |tx| {
                let edges: Vec<Id> = tx
                    .model()
                    .view(d)
                    .map(|v| {
                        v.presentations()
                            .iter()
                            .filter(|p| matches!(p.shape, Shape::Edge { .. }))
                            .map(|p| p.id)
                            .collect()
                    })
                    .unwrap_or_default();
                for e in edges {
                    tx.update_presentation(d, e, |p| {
                        if let Shape::Edge { labels, .. } = &mut p.shape {
                            *labels = EdgeLabels::default();
                        }
                    })?;
                }
                layout::arrange(tx, d, None, layout::default_direction(kind), &ApproxMeasure)?;
                Ok(())
            });
            if ok.is_err() {
                continue;
            }
            let scene = scene::build(doc.model(), d, &Preview::default(), &ApproxMeasure);
            let model = doc.model();
            let general = |p: Id| {
                let element = model.view(d).and_then(|v| v.get(p)).and_then(|p| p.element);
                element.and_then(|e| model.get(e)).is_some_and(|e| {
                    matches!(e.kind(), ElementKind::Generalization(_) | ElementKind::Realization(_))
                })
            };
            let c = cover(&scene, &general);
            all.add(c);
            by_kind.entry(format!("{kind:?}")).or_default().add(c);
            let file = path.file_stem().unwrap().to_string_lossy().into_owned();
            let label = format!("{file} / {name}");
            if c.stacked > 0.0 && std::env::var_os("UMLCRAFT_LABELS_VERBOSE").is_some() {
                println!("  stacked {:7.1}  {label}", c.stacked);
            }
            if let Some(dir) = &out_dir {
                let svg = umlcraft_notation::svg::render(&scene, &ApproxMeasure);
                let safe: String =
                    label.chars().map(|c| if c.is_alphanumeric() { c } else { '_' }).collect();
                worst.push((c.total(), label.clone(), safe.clone()));
                std::fs::write(dir.join(format!("{safe}.svg")), svg).unwrap();
            } else {
                worst.push((c.total(), label, String::new()));
            }
        }
    }
    worst.sort_by(|a, b| b.0.total_cmp(&a.0));
    for (score, label, _) in worst.iter().take(15) {
        println!("{score:8.1}  {label}");
    }
    for (kind, c) in &by_kind {
        println!(
            "{kind:16} labels {:4} hit {:4}  over labels {:7.1} lines {:7.1} nodes {:7.1}  stacked lines {:7.1}",
            c.count, c.hit, c.labels, c.lines, c.nodes, c.stacked
        );
    }
    println!(
        "ALL diagrams {} labels {} hit {}  over labels {:.1} lines {:.1} nodes {:.1} markers {:.1}  score {:.1}  stacked lines {:.1}",
        worst.len(),
        all.count,
        all.hit,
        all.labels,
        all.lines,
        all.nodes,
        all.markers,
        all.total(),
        all.stacked
    );
}
