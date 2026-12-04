//! CRUD matrices: Astah keeps the axes as header cells of the matrix diagram and the letters as
//! hidden dependencies from function to data, tagged `matrix_access_type`.

use super::*;

/// The tag of a hidden dependency that holds a CRUD matrix's letters (`"CR"`).
pub(super) const ACCESS_TAG: &str = "matrix_access_type";

impl Importer<'_> {
    /// What a hidden dependency tagged with [`ACCESS_TAG`] says: the function does `access`
    /// with the data. `None` for an end that is no function or no data.
    pub(super) fn crud_access(
        &self,
        client: Id,
        supplier: Id,
        access: &str,
    ) -> Option<ElementKind> {
        let fits =
            |id: Id, f: fn(&ElementKind) -> bool| self.model.get(id).is_some_and(|e| f(e.kind()));
        (fits(client, ElementKind::is_crud_function) && fits(supplier, ElementKind::is_crud_data))
            .then(|| {
                ElementKind::CrudAccess(CrudAccessProps {
                    function: client,
                    data: supplier,
                    access: Crud::parse(access),
                })
            })
    }

    /// The axes of every CRUD matrix, now that the diagrams and elements on them exist.
    pub(super) fn crud_axes(&mut self) {
        for (diagram, object) in std::mem::take(&mut self.matrices) {
            let rows = self.crud_axis(object, "rowHeaders");
            let columns = self.crud_axis(object, "columnHeaders");
            let flag = |key: &str| self.r.style(object, key).is_none_or(|v| v == "true");
            let physical =
                self.r.style(object, "crud.header.label.kind").as_deref() == Some("physical");
            let props = CrudMatrixProps {
                rows,
                columns,
                row_groups: flag("crud.row.group.visibility"),
                column_groups: flag("crud.column.group.visibility"),
                row_totals: flag("crud.row.summary.visibility"),
                column_totals: flag("crud.column.summary.visibility"),
                process_ids: flag("crud.row.dfd.processbox.id.visibility"),
                physical_names: physical,
            };
            self.update_kind(diagram, |kind| match kind {
                ElementKind::Diagram(p) => {
                    p.crud = props;
                    true
                }
                _ => false,
            });
        }
    }

    /// One axis from its header cells: a diagram's header starts a group, the headers below it
    /// are its members; hidden headers and the total are left out.
    fn crud_axis(&self, object: ObjId, field: &str) -> Vec<CrudGroup> {
        let mut groups: Vec<CrudGroup> = Vec::new();
        let mut group_of: HashMap<ObjId, usize> = HashMap::new();
        for header in self.r.list(object, field) {
            if self.r.class(header) != "HeaderCellPresentation"
                || self.r.g.bool_field(header, "isVisible") == Some(false)
            {
                continue;
            }
            let Some(model) = self.r.obj(header, "model") else { continue };
            let Some(&id) = self.ids.get(&model) else { continue };
            let is_diagram =
                matches!(self.model.get(id).map(|e| e.kind()), Some(ElementKind::Diagram(_)));
            if is_diagram {
                group_of.insert(header, groups.len());
                groups.push(CrudGroup { diagram: Some(id), members: Vec::new() });
                continue;
            }
            let parent = self.r.obj(header, "parent").and_then(|p| group_of.get(&p).copied());
            match parent {
                Some(ix) => groups[ix].members.push(id),
                None => match groups.last_mut() {
                    Some(last) if last.diagram.is_none() => last.members.push(id),
                    _ => groups.push(CrudGroup { diagram: None, members: vec![id] }),
                },
            }
        }
        groups
    }
}
