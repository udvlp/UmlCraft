//! Imports an `.mdj` file and prints the resulting UmlCraft model as a tree:
//! `cargo run -p umlcraft-mdj --example mdj-import -- file.mdj [out.ucraft]`.

use std::path::PathBuf;

use umlcraft_model::{ElementKind, Id, Model};

fn print(model: &Model, id: Id, indent: usize) {
    let e = model.get(id).expect("element");
    let detail = match e.kind() {
        ElementKind::Diagram(_) => {
            format!(" ({} presentations)", model.view(id).map_or(0, |v| v.presentations().len()))
        }
        _ => String::new(),
    };
    println!("{}{} {:?}{detail}", "  ".repeat(indent), e.kind().type_name(), e.name());
    for &child in e.children() {
        print(model, child, indent + 1);
    }
}

fn main() {
    let mut args = std::env::args_os().skip(1);
    let path: PathBuf = args.next().expect("usage: mdj-import <file.mdj> [out.ucraft]").into();
    let imported = umlcraft_mdj::import(&path).expect("import");
    print(&imported.model, imported.model.root(), 0);
    println!("skipped: {:?}", imported.skipped);
    println!("failed: {:?}", imported.failed);
    println!("lost presentations: {}", imported.lost_presentations);
    if let Some(out) = args.next() {
        umlcraft_format::save(&imported.model, &PathBuf::from(out)).expect("save");
    }
}
