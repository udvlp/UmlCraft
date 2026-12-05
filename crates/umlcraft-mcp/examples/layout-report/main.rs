//! The layout report: scores every diagram of a corpus as stored and as each layout lays it
//! out (`umlcraft_notation::quality`), and writes one self-contained HTML page with the
//! pictures and scores side by side, a summary of the totals per layout at the top.
//!
//! `cargo run -p umlcraft-mcp --example layout-report -- [out.html]`
//!
//! The page goes to `target/layout-report/index.html` unless a path is given; the summary is
//! printed too. The corpus: the arrangeable diagrams of the Velo sample, of Astah's own
//! `.asta` files (`ASTAH_HOME`, else `C:\Program Files\astah-professional`; skipped where
//! missing), an ER diagram of a Sakila-like SQL schema (in IE and in Chen) and class diagrams
//! of two source imports (Java and C# fixtures of `umlcraft-reverse`); mind maps are left out,
//! as they lay themselves out. Texts are measured with
//! `ApproxMeasure`, so the numbers do not depend on the fonts installed.

use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::path::{Path, PathBuf};

use umlcraft_model::{DiagramKind, Document, ElementKind, Id, Model, Point};
use umlcraft_notation::quality::{self, Score};
use umlcraft_notation::scene::{self, ApproxMeasure, Preview, TextMeasure};
use umlcraft_notation::{edit, layout, palette, svg, tidy};

/// A layout to compare: its name and what it does to a diagram of a document.
type Variant = (&'static str, fn(&mut Document, Id, &dyn TextMeasure) -> Result<(), String>);

/// The layouts compared, one column each; the first is the baseline the others' displacement
/// is measured from. EXTENSION POINT: add a layout with one line here, such as
/// `("tidy", tidy)` with `fn tidy(doc: &mut Document, diagram: Id, measure: &dyn TextMeasure)
/// -> Result<(), String>`.
const VARIANTS: &[Variant] =
    &[("stored", stored), ("tidy", tidy), ("arrange", arrange), ("arrange+tidy", arrange_tidy)];

/// The diagram as it is.
fn stored(_: &mut Document, _: Id, _: &dyn TextMeasure) -> Result<(), String> {
    Ok(())
}

/// Arrange, as the app's command and the MCP tool `arrange_diagram` run it.
fn arrange(doc: &mut Document, diagram: Id, measure: &dyn TextMeasure) -> Result<(), String> {
    let kind = diagram_kind(doc.model(), diagram).ok_or("not a diagram")?;
    let direction = layout::default_direction(kind);
    doc.edit("arrange", |tx| layout::arrange(tx, diagram, None, direction, measure))
        .map(|_| ())
        .map_err(|e| e.to_string())
}

/// Tidy, as the app's command and the MCP tool `tidy_diagram` run it.
fn tidy(doc: &mut Document, diagram: Id, measure: &dyn TextMeasure) -> Result<(), String> {
    let kind = diagram_kind(doc.model(), diagram).ok_or("not a diagram")?;
    if !tidy::can_tidy(kind) {
        return Ok(());
    }
    edit::apply(doc, "tidy", measure, |tx| tidy::tidy(tx, diagram, None, measure).map(|_| ()))
        .map(|_| ())
        .map_err(|e| e.to_string())
}

/// Arrange, then tidy what it made.
fn arrange_tidy(doc: &mut Document, diagram: Id, measure: &dyn TextMeasure) -> Result<(), String> {
    arrange(doc, diagram, measure)?;
    tidy(doc, diagram, measure)
}

fn diagram_kind(model: &Model, diagram: Id) -> Option<DiagramKind> {
    model.get(diagram)?.kind().as_diagram()
}

/// A diagram of the corpus.
struct Case {
    /// Where it comes from: `Velo`, an `.asta` file, `SQL`, `Source`.
    group: String,
    name: String,
    doc: Document,
    diagram: Id,
}

/// One layout of one diagram.
struct Outcome {
    score: Option<Score>,
    /// Mean and largest move and order changes against the first variant.
    moved: Option<(f32, f32, usize)>,
    svg: String,
    error: Option<String>,
}

fn main() {
    let workspace = Path::new(env!("CARGO_MANIFEST_DIR")).ancestors().nth(2).expect("workspace");
    let out = std::env::args_os().nth(1).map_or_else(
        || workspace.join("target").join("layout-report").join("index.html"),
        PathBuf::from,
    );
    let measure = ApproxMeasure;
    let mut notes = Vec::new();
    let mut cases = Vec::new();
    velo(&measure, &mut cases);
    astah(&mut cases, &mut notes);
    sql(&measure, &mut cases, &mut notes);
    source(&mut cases, &mut notes);

    let mut rows = Vec::new();
    for case in &cases {
        let mut outcomes: Vec<Outcome> = Vec::new();
        let base = quality::node_rects(case.doc.model(), case.diagram);
        for &(_, apply) in VARIANTS {
            let mut doc = case.doc.clone();
            let result = apply(&mut doc, case.diagram, &measure);
            let model = doc.model();
            let scene = scene::build(model, case.diagram, &Preview::default(), &measure);
            let svg = svg::render(&scene, &measure);
            let after = quality::node_rects(model, case.diagram);
            outcomes.push(match result {
                Ok(()) => Outcome {
                    score: Some(quality::score(model, case.diagram, &measure)),
                    moved: (!outcomes.is_empty()).then(|| quality::displacement(&base, &after)),
                    svg,
                    error: None,
                },
                Err(e) => Outcome { score: None, moved: None, svg, error: Some(e) },
            });
        }
        rows.push(outcomes);
    }

    let summary = summary(&cases, &rows);
    print!("{}", summary_text(&summary, &cases, &rows));
    for note in &notes {
        println!("note: {note}");
    }
    let html = page(&cases, &rows, &summary, &notes);
    if let Some(dir) = out.parent() {
        std::fs::create_dir_all(dir).expect("create the report's folder");
    }
    std::fs::write(&out, html).expect("write the report");
    println!("report: {}", out.display());
}

/// The arrangeable diagrams of `doc`, as cases of `group`. Mind maps are left out: they lay
/// themselves out (`mindmap::tidy`, after every edit), Arrange leaves them as they are.
fn add_diagrams(group: &str, doc: &Document, cases: &mut Vec<Case>) {
    let model = doc.model();
    let diagrams: Vec<(Id, String)> = model
        .elements()
        .filter(|e| {
            e.kind()
                .as_diagram()
                .is_some_and(|k| layout::can_arrange(k) && k != DiagramKind::MindMap)
        })
        .map(|e| (e.id(), e.name().to_owned()))
        .collect();
    for (diagram, name) in diagrams {
        cases.push(Case { group: group.to_owned(), name, doc: doc.clone(), diagram });
    }
}

fn velo(measure: &dyn TextMeasure, cases: &mut Vec<Case>) {
    add_diagrams("Velo", &umlcraft_mcp::sample::velo(measure), cases);
}

fn astah_home() -> PathBuf {
    std::env::var_os("ASTAH_HOME")
        .map_or_else(|| PathBuf::from(r"C:\Program Files\astah-professional"), PathBuf::from)
}

/// The `.asta` files in `dir` and its subfolders.
fn asta_files(dir: &Path, out: &mut Vec<PathBuf>) {
    let Ok(entries) = std::fs::read_dir(dir) else { return };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            asta_files(&path, out);
        } else if path.extension().is_some_and(|e| e == "asta") {
            out.push(path);
        }
    }
}

fn astah(cases: &mut Vec<Case>, notes: &mut Vec<String>) {
    let home = astah_home();
    let mut files = Vec::new();
    asta_files(&home, &mut files);
    files.sort();
    if files.is_empty() {
        notes.push(format!("no .asta files in {}: Astah's examples skipped", home.display()));
    }
    for path in files {
        match umlcraft_asta::import(&path) {
            Ok(imported) => {
                let relative = path.strip_prefix(&home).unwrap_or(&path);
                let group = relative.to_string_lossy().replace('\\', "/");
                add_diagrams(&group, &Document::new(imported.model), cases);
            }
            Err(e) => notes.push(format!("{}: {e}", path.display())),
        }
    }
}

/// The Sakila-like schema next to this file, imported as the app does it (laid out), in IE
/// with all columns and in Chen with only the keys.
fn sql(measure: &dyn TextMeasure, cases: &mut Vec<Case>, notes: &mut Vec<String>) {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("examples/layout-report/sakila.sql");
    let bytes = std::fs::read(&path).expect("sakila.sql");
    let schema = match umlcraft_erm_sql::read(&bytes, None) {
        Ok(schema) => schema,
        Err(e) => {
            notes.push(format!("sakila.sql: {e}"));
            return;
        }
    };
    if !schema.problems.is_empty() {
        notes.push(format!("sakila.sql: {} statements not read", schema.problems.len()));
    }
    let variants = [
        ("Sakila (IE)", umlcraft_model::ErNotation::Ie, umlcraft_erm_sql::Attributes::All),
        (
            "Sakila (Chen, keys)",
            umlcraft_model::ErNotation::Chen,
            umlcraft_erm_sql::Attributes::Keys,
        ),
    ];
    for (name, notation, attributes) in variants {
        let options = umlcraft_erm_sql::Options {
            attributes,
            notation,
            file_name: Some("sakila.sql".into()),
            ..Default::default()
        };
        let mut doc = Document::new(Model::new("Sakila"));
        let root = doc.model().root();
        match doc
            .edit("import", |tx| umlcraft_erm_sql::import(tx, root, &schema, &options, measure))
        {
            Ok(import) => cases.push(Case {
                group: "SQL".into(),
                name: format!("{name}, {} tables", import.report.tables),
                doc,
                diagram: import.diagram,
            }),
            Err(e) => notes.push(format!("sakila.sql ({name}): {e}")),
        }
    }
}

/// Class diagrams of source imports: the classes of a package shown in a row, as the app's
/// Show contents puts them.
fn source(cases: &mut Vec<Case>, notes: &mut Vec<String>) {
    use umlcraft_reverse::SourceLanguage;
    let fixtures = Path::new(env!("CARGO_MANIFEST_DIR")).join("../umlcraft-reverse/tests/fixtures");
    let imports = [
        (SourceLanguage::Java, "java/associations", "shop"),
        (SourceLanguage::CSharp, "csharp/inheritance", "Inheritance"),
    ];
    for (language, dir, package) in imports {
        let mut doc = Document::new(Model::new("Source"));
        let paths = [fixtures.join(dir)];
        if let Err(e) = umlcraft_reverse::import_into(&mut doc, language, &paths, "import") {
            notes.push(format!("{dir}: {e}"));
            continue;
        }
        let model = doc.model();
        let Some(owner) = model
            .elements()
            .find(|e| e.name() == package && matches!(e.kind(), ElementKind::Package))
            .map(|e| e.id())
        else {
            notes.push(format!("{dir}: no package {package}"));
            continue;
        };
        let name = format!("{} {dir}", language.name());
        let made = doc.edit("show", |tx| {
            let d = edit::create_diagram(tx, owner, DiagramKind::Class, &name)?;
            palette::show_contents(tx, d, owner, Point::new(40.0, 40.0))?;
            Ok(d)
        });
        match made {
            Ok(diagram) => cases.push(Case { group: "Source".into(), name, doc, diagram }),
            Err(e) => notes.push(format!("{dir}: {e}")),
        }
    }
}

/// Totals of one variant over the diagrams it laid out.
#[derive(Default)]
struct Totals {
    diagrams: usize,
    errors: usize,
    total: f32,
    overlaps: usize,
    crossings: usize,
    bends: usize,
    through: usize,
    labels_covering: usize,
    orthogonal: f32,
    straight_axis: f32,
    order_changes: usize,
}

impl Totals {
    fn add(&mut self, o: &Outcome) {
        let Some(s) = &o.score else {
            self.errors += 1;
            return;
        };
        self.diagrams += 1;
        self.total += s.total();
        self.overlaps += s.node_overlaps;
        self.crossings += s.crossings;
        self.bends += s.bends;
        self.through += s.lines_through_nodes;
        self.labels_covering += s.labels_covering;
        self.orthogonal += s.orthogonal_share;
        self.straight_axis += s.straight_axis_share;
        self.order_changes += o.moved.map_or(0, |m| m.2);
    }

    fn mean(&self, sum: f32) -> f32 {
        if self.diagrams == 0 { 0.0 } else { sum / self.diagrams as f32 }
    }
}

/// Totals per variant over all diagrams (`""`) and per group of the corpus.
type Summary = BTreeMap<(String, usize), Totals>;

fn summary(cases: &[Case], rows: &[Vec<Outcome>]) -> Summary {
    let mut out = Summary::new();
    for (case, outcomes) in cases.iter().zip(rows) {
        for (v, o) in outcomes.iter().enumerate() {
            out.entry((String::new(), v)).or_default().add(o);
            out.entry((group_of(case), v)).or_default().add(o);
        }
    }
    out
}

/// The summary's group of a case: the `.asta` files count as one.
fn group_of(case: &Case) -> String {
    match case.group.as_str() {
        "Velo" | "SQL" | "Source" => case.group.clone(),
        _ => "Astah".into(),
    }
}

const SUMMARY_HEAD: [&str; 12] = [
    "variant",
    "diagrams",
    "errors",
    "total",
    "overlaps",
    "crossings",
    "bends",
    "through nodes",
    "labels covering",
    "orthogonal",
    "straight axis",
    "order changes",
];

fn summary_cells(name: &str, t: &Totals) -> [String; 12] {
    [
        name.to_owned(),
        t.diagrams.to_string(),
        t.errors.to_string(),
        format!("{:.0}", t.total),
        t.overlaps.to_string(),
        t.crossings.to_string(),
        t.bends.to_string(),
        t.through.to_string(),
        t.labels_covering.to_string(),
        format!("{:.0}%", 100.0 * t.mean(t.orthogonal)),
        format!("{:.0}%", 100.0 * t.mean(t.straight_axis)),
        t.order_changes.to_string(),
    ]
}

fn summary_text(summary: &Summary, cases: &[Case], rows: &[Vec<Outcome>]) -> String {
    let mut s = String::new();
    let row = |cells: &[String]| {
        let mut line = format!("{:<34}", cells[0]);
        for c in &cells[1..] {
            let _ = write!(line, " {c:>9}");
        }
        line + "\n"
    };
    for (case, outcomes) in cases.iter().zip(rows) {
        let mut line = format!("{:<60}", format!("{} / {}", case.group, case.name));
        for (&(name, _), o) in VARIANTS.iter().zip(outcomes) {
            let value = o.score.map_or_else(|| "error".into(), |s| format!("{:.0}", s.total()));
            let _ = write!(line, " {name} {value:>6}");
        }
        s += &line;
        s.push('\n');
    }
    s.push('\n');
    let head: Vec<String> = SUMMARY_HEAD.iter().map(|h| (*h).to_owned()).collect();
    s += &row(&head);
    for ((group, v), totals) in summary {
        let name = if group.is_empty() {
            VARIANTS[*v].0.to_owned()
        } else {
            format!("  {group}: {}", VARIANTS[*v].0)
        };
        s += &row(&summary_cells(&name, totals));
    }
    s
}

fn escape(s: &str) -> String {
    s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;")
}

fn percent(share: f32) -> String {
    format!("{:.0}%", 100.0 * share)
}

/// The score of one layout as table rows.
fn score_table(o: &Outcome) -> String {
    let Some(s) = &o.score else {
        return format!("<p class=\"error\">{}</p>", escape(o.error.as_deref().unwrap_or("")));
    };
    let mut rows: Vec<(&str, String)> = vec![
        ("total", format!("{:.1}", s.total())),
        ("nodes / lines", format!("{} / {}", s.nodes, s.lines)),
        ("node overlaps", s.node_overlaps.to_string()),
        ("crossings", s.crossings.to_string()),
        (
            "bends (per line, max)",
            format!("{} ({:.2}, {})", s.bends, s.bends_per_line, s.max_bends),
        ),
        ("lines through nodes", s.lines_through_nodes.to_string()),
        ("labels covering", format!("{} of {}", s.labels_covering, s.labels)),
        ("orthogonal", percent(s.orthogonal_share)),
        ("straight on an axis", percent(s.straight_axis_share)),
        ("within 20° of an axis", s.near_axis_share.map_or("–".into(), percent)),
        ("line length (mean, cv)", format!("{:.0}, {:.2}", s.mean_length, s.length_cv)),
        ("size", format!("{:.0} × {:.0}", s.width, s.height)),
        ("aspect", format!("{:.2}", s.aspect)),
        ("area per node", format!("{:.0}", s.area_per_node)),
    ];
    if let Some((mean, max, changes)) = o.moved {
        rows.push(("moved (mean, max)", format!("{mean:.0}, {max:.0}")));
        rows.push(("order changes", changes.to_string()));
    }
    let mut out = String::from("<table class=\"score\">");
    for (k, v) in rows {
        let _ = write!(out, "<tr><th>{}</th><td>{}</td></tr>", escape(k), escape(&v));
    }
    out + "</table>"
}

fn page(cases: &[Case], rows: &[Vec<Outcome>], summary: &Summary, notes: &[String]) -> String {
    let mut h = String::from(
        "<!DOCTYPE html>\n<html lang=\"en\"><head><meta charset=\"utf-8\">\
         <title>UmlCraft layout report</title><style>\
         body{font-family:system-ui,sans-serif;margin:24px;color:#222}\
         table{border-collapse:collapse}\
         .summary td,.summary th{border:1px solid #ccc;padding:3px 8px;text-align:right}\
         .summary td:first-child,.summary th:first-child{text-align:left}\
         .case{margin:32px 0;border-top:2px solid #888;padding-top:8px}\
         .variants{display:flex;gap:24px;align-items:flex-start;overflow-x:auto}\
         .variant{flex:1 1 0;min-width:320px}\
         .variant svg{max-width:100%;height:auto;border:1px solid #ddd}\
         .score th{text-align:left;font-weight:normal;color:#555;padding-right:12px}\
         .score td{text-align:right}\
         .error{color:#b00}\
         </style></head><body>\n<h1>Layout report</h1>\n",
    );
    let _ = writeln!(
        h,
        "<p>{} diagrams; texts measured with <code>ApproxMeasure</code>. Totals are \
         <code>Score::total</code> (lower is better).</p>",
        cases.len()
    );
    for note in notes {
        let _ = writeln!(h, "<p class=\"error\">{}</p>", escape(note));
    }
    h += "<table class=\"summary\"><tr>";
    for head in SUMMARY_HEAD {
        let _ = write!(h, "<th>{}</th>", escape(head));
    }
    h += "</tr>\n";
    for ((group, v), totals) in summary {
        let name = if group.is_empty() {
            format!("<b>{}</b>", escape(VARIANTS[*v].0))
        } else {
            format!("{} – {}", escape(group), escape(VARIANTS[*v].0))
        };
        let cells = summary_cells("", totals);
        let _ = write!(h, "<tr><td>{name}</td>");
        for c in &cells[1..] {
            let _ = write!(h, "<td>{}</td>", escape(c));
        }
        h += "</tr>\n";
    }
    h += "</table>\n";
    for (case, outcomes) in cases.iter().zip(rows) {
        let kind = diagram_kind(case.doc.model(), case.diagram)
            .map_or_else(String::new, |k| format!(" ({k:?})"));
        let _ = write!(
            h,
            "<div class=\"case\"><h2>{} / {}{}</h2><div class=\"variants\">",
            escape(&case.group),
            escape(&case.name),
            escape(&kind)
        );
        for (&(name, _), o) in VARIANTS.iter().zip(outcomes) {
            let svg = o.svg.split_once("?>").map_or(o.svg.as_str(), |(_, rest)| rest);
            let _ = write!(
                h,
                "<div class=\"variant\"><h3>{}</h3>{}{}</div>",
                escape(name),
                svg,
                score_table(o)
            );
        }
        h += "</div></div>\n";
    }
    h + "</body></html>\n"
}
