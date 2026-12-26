//! Exporting images and SQL.

use super::*;

pub(super) fn export_image(host: &mut dyn Host, access: &Access, args: &Value) -> Outcome {
    let path = access.check_write(Path::new(str_arg(args, "path")?), None)?;
    let template = template_arg(args)?;
    if extension(&path) == "pdf" {
        let bytes = pdf(host, args, template)?;
        write_export(&path, &bytes, args)?;
        return Ok(Reply::json(json!({ "written": path })));
    }
    if args.get("diagrams").is_some() || args.get("page").is_some() {
        return Err("`diagrams` and `page` are for a .pdf file".into());
    }
    let bytes = match (shown(host, args)?, extension(&path).as_str()) {
        (Shown::Structogram(_), _) if template.is_some() => return Err(NO_LIFELINES.into()),
        (Shown::Structogram(d), "nsd") => {
            let origin = format!("UmlCraft {}", env!("CARGO_PKG_VERSION"));
            let made = umlcraft_nsd::Provenance { author: "", date: "", origin: &origin };
            umlcraft_nsd::write(&umlcraft_nsd::content::to_file(d, &made)).into_bytes()
        }
        (Shown::Structogram(d), extension) => {
            let svg = structogram_svg(d);
            match extension {
                "svg" => svg.into_bytes(),
                // Two pixels per pixel of the structogram, as diagrams get two per unit.
                "png" => png(&svg, 2.0 * svg::SCALE)?,
                _ => return Err("a structogram goes to .svg, .png, .pdf or .nsd".into()),
            }
        }
        (Shown::Diagram(diagram), extension) => {
            let svg = drawing(host, diagram, template)?;
            match extension {
                "svg" => svg.into_bytes(),
                "png" => png(&svg, 2.0)?,
                _ => return Err("the image file needs the extension .svg, .png or .pdf".into()),
            }
        }
    };
    write_export(&path, &bytes, args)?;
    Ok(Reply::json(json!({ "written": path })))
}

const NO_LIFELINES: &str = "`lifelines_only` is for sequence diagrams, not structograms";

/// The lifelines and the frame alone, with lines of the length given if one is: what
/// `lifelines_only` and `lifeline_height` ask for.
#[derive(Clone, Copy)]
struct Template {
    length: Option<f32>,
}

fn template_arg(args: &Value) -> Result<Option<Template>, String> {
    let length = opt_num(args, "lifeline_height");
    if !bool_arg(args, "lifelines_only")?.unwrap_or(false) {
        return match length {
            Some(_) => Err("`lifeline_height` goes with `\"lifelines_only\": true`".into()),
            None => Ok(None),
        };
    }
    if length.is_some_and(|l| !(l > 0.0 && l <= sequence::MAX_LINE)) {
        let most = sequence::MAX_LINE;
        return Err(format!("`lifeline_height` is more than 0 and at most {most}"));
    }
    Ok(Some(Template { length }))
}

/// A diagram as SVG, whole or as the template asked for.
fn drawing(host: &mut dyn Host, diagram: Id, template: Option<Template>) -> Result<String, String> {
    match template {
        Some(Template { length }) => lifelines_svg(host, diagram, length),
        None => Ok(diagram_svg(host, diagram)),
    }
}

/// A PDF of the diagrams and structograms `args` names in `diagrams`, else of `diagram` or the
/// one shown: a page each, as large as the drawing or a sheet of the paper `page` names.
fn pdf(host: &mut dyn Host, args: &Value, template: Option<Template>) -> Result<Vec<u8>, String> {
    let wanted = match args.get("diagrams") {
        None => vec![args.get("diagram").cloned().unwrap_or(Value::Null)],
        Some(Value::Array(list)) if !list.is_empty() && args.get("diagram").is_none() => {
            list.clone()
        }
        Some(_) => {
            return Err("`diagrams` is a list of diagrams, given instead of `diagram`".into());
        }
    };
    let page = match opt_str(args, "page") {
        None => umlcraft_pdf::Page::Fit,
        Some(name) => umlcraft_pdf::Page::parse(name)
            .ok_or_else(|| format!("`page` is fit, a4, a3 or letter, not `{name}`"))?,
    };
    let mut svgs = Vec::new();
    let mut names = Vec::new();
    for diagram in wanted {
        let one = json!({ "diagram": diagram });
        let id =
            opt_diagram(host.document().model(), &one, "diagram", true)?.or(host.active_diagram());
        let name = id
            .and_then(|id| host.document().model().element(id).ok())
            .map(|e| e.name().to_owned())
            .unwrap_or_default();
        let (svg, name) = match shown(host, &one)? {
            Shown::Structogram(_) if template.is_some() => return Err(NO_LIFELINES.into()),
            Shown::Structogram(d) => (structogram_svg(d), d.text().join(" ")),
            Shown::Diagram(diagram) => (drawing(host, diagram, template)?, name),
        };
        svgs.push(svg);
        if !name.trim().is_empty() {
            names.push(name);
        }
    }
    let svgs: Vec<&str> = svgs.iter().map(String::as_str).collect();
    let creator = format!("UmlCraft {}", env!("CARGO_PKG_VERSION"));
    umlcraft_pdf::document(&svgs, page, fonts(), &names.join(", "), &creator)
        .map_err(|e| e.to_string())
}

/// Writes an export to `path`, creating its folder; a file that is there already only with
/// `overwrite`, so that a call cannot replace a document by mistake. The bytes go to a file
/// beside it that then takes its place, so that a hard link to a file elsewhere is replaced
/// rather than written through.
pub(super) fn write_export(path: &Path, bytes: &[u8], args: &Value) -> Result<(), String> {
    let overwrite = bool_arg(args, "overwrite")?.unwrap_or(false);
    if !overwrite && path.exists() {
        return Err(format!(
            "{} exists; give `\"overwrite\": true` to replace it, or another path",
            path.display()
        ));
    }
    if let Some(folder) = path.parent() {
        std::fs::create_dir_all(folder).map_err(|e| format!("{}: {e}", folder.display()))?;
    }
    crate::host::write_replacing(path, bytes)
}

pub(super) const DIALECTS: [(&str, Dialect); 4] = [
    ("mysql", Dialect::MySql),
    ("mariadb", Dialect::MariaDb),
    ("postgres", Dialect::Postgres),
    ("sqlite", Dialect::Sqlite),
];

pub(super) fn export_sql(host: &mut dyn Host, access: &Access, args: &Value) -> Outcome {
    let (diagram, kind) = diagram_arg(host, args, "diagram")?;
    if kind != DiagramKind::EntityRelationship {
        return Err(format!("{diagram} is not an ER diagram"));
    }
    let model = host.document().model();
    let dialect = pick(args, "dialect", &DIALECTS)?
        .or_else(|| umlcraft_erm_sql::imported_dialect(model, diagram))
        .unwrap_or(Dialect::MySql);
    let out = umlcraft_erm_sql::ddl(model, diagram, dialect).map_err(|e| e.to_string())?;
    let left_out: Vec<String> = out
        .left_out
        .iter()
        .map(|l| match l {
            LeftOut::Multivalued { table, attribute } => {
                format!("{table}.{attribute}: multivalued, no column")
            }
            LeftOut::NoKey { table, target } => {
                format!("{table} → {target}: {target} has no primary key, no foreign key")
            }
            LeftOut::Check { table, check } => {
                format!("{table}: CHECK ({check}) cannot be written in this dialect")
            }
            LeftOut::Generated { table, column } => {
                format!("{table}.{column}: generated in the other dialect, a plain column here")
            }
            LeftOut::AutoIncrement { table, column } => {
                let counts = if dialect == Dialect::Sqlite {
                    "SQLite only counts a column that is the whole key"
                } else {
                    "MySQL only counts a column that leads the key or is unique"
                };
                format!("{table}.{column}: {counts}, so this one does not count")
            }
            LeftOut::Default { table, column, default } => {
                format!(
                    "{table}.{column}: `{default}` has no counterpart in this dialect, left out"
                )
            }
        })
        .collect();
    let mut reply = json!({
        "dialect": dialect.name(),
        "tables": out.tables,
        "foreign_keys": out.foreign_keys,
        "left_out": left_out,
    });
    match opt_str(args, "path") {
        Some(path) => {
            let mut path = PathBuf::from(path);
            if extension(&path) != "sql" {
                path.as_mut_os_string().push(".sql");
            }
            let path = access.check_write(&path, None)?;
            write_export(&path, out.sql.as_bytes(), args)?;
            reply["written"] = json!(path);
        }
        None => reply["sql"] = json!(out.sql),
    }
    Ok(Reply::json(reply))
}
