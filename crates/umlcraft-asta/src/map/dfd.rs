//! Data flow diagrams: Astah keeps them as activity diagrams whose elements carry `jude.dfd.*`
//! tagged values. Processes are subactivity states, external entities and data stores are
//! object flow states whose type names a classifier of the package (one per name, shown on
//! every diagram), anchors are final states and data flows are transitions whose guard is the
//! data.

use super::*;

/// The tagged value that marks an activity diagram as a data flow diagram.
pub(crate) const DFD_TAG: &str = "jude.dfd.diagram";
/// The diagram's notation: `DeMarco` or `Gane/Sarson`.
const NOTATION_TAG: &str = "jude.dfd.notation";

fn is_set(tags: &[(String, String)], key: &str) -> bool {
    tags.iter().any(|(k, v)| k == key && v == "true")
}

/// The external entity or data store a classifier tagged by Astah stands for.
pub(super) fn node_kind(tags: &[(String, String)]) -> Option<ElementKind> {
    if is_set(tags, "jude.dfd.kind.external_entity") {
        Some(ElementKind::ExternalEntity)
    } else if is_set(tags, "jude.dfd.kind.datastore") {
        Some(ElementKind::DataStore)
    } else {
        None
    }
}

/// Whether the tags of an activity graph and its diagram mark a data flow diagram.
pub(super) fn is_dfd(tags: &[(String, String)]) -> bool {
    is_set(tags, DFD_TAG)
}

/// The notation a data flow diagram's tags name.
pub(super) fn notation(tags: &[(String, String)]) -> DfdNotation {
    let gane = tags.iter().any(|(k, v)| k == NOTATION_TAG && v.starts_with("Gane"));
    if gane { DfdNotation::GaneSarson } else { DfdNotation::DeMarco }
}

impl Importer<'_> {
    /// Creates the processes, anchors and data flows of the data flow diagram `graph` in the
    /// package `owner`, and queues the diagram. The occurrences of external entities and data
    /// stores stand for the classifiers they show.
    pub(super) fn data_flow(&mut self, owner: Id, graph: ObjId) {
        let r = self.r;
        let vertices = r.obj(graph, "top").map(|top| r.list(top, "subvertex")).unwrap_or_default();
        for vertex in vertices {
            let tags = r.tagged_values(vertex);
            let tag = |key: &str| {
                tags.iter().find(|(k, _)| k == key).map(|(_, v)| v.clone()).unwrap_or_default()
            };
            if is_set(&tags, "jude.dfd.kind.processbox") {
                let props = DfdProcessProps {
                    identifier: tag("jude.dfd.id"),
                    operation: tag("jude.dfd.operation"),
                    detail: None,
                };
                let data = self.data(vertex, ElementKind::DfdProcess(props), &[]);
                let Some(id) = self.create(owner, data, Some(vertex)) else { continue };
                // The diagram that shows the process's inside exists once diagrams are read.
                if let Some(detail) = r.obj(vertex, "submachine").and_then(|g| r.obj(g, "diagram"))
                {
                    self.references.push((id, detail));
                }
            } else if is_set(&tags, "jude.dfd.kind.anchor") {
                let mut data = self.data(vertex, ElementKind::DfdAnchor, &[]);
                data.name.clear();
                self.create(owner, data, Some(vertex));
            } else if node_kind(&tags).is_some() {
                // Its type is a classifier in state, whose type is the shared classifier.
                let shown = r
                    .obj(vertex, "type")
                    .and_then(|t| {
                        if r.class(t) == "UClassifierInStateImp" {
                            r.obj(t, "type")
                        } else {
                            Some(t)
                        }
                    })
                    .and_then(|c| self.ids.get(&c).copied());
                match shown {
                    Some(id) => {
                        self.ids.insert(vertex, id);
                    }
                    None => self.skip(vertex),
                }
            } else {
                self.skip(vertex);
            }
        }
        for transition in r.list(graph, "transition") {
            let end = |field| r.obj(transition, field).and_then(|v| self.ids.get(&v).copied());
            let (Some(source), Some(target)) = (end("source"), end("target")) else {
                self.skip(transition);
                continue;
            };
            let both_ways = self.tag(transition, "jude.dfd.arrow.type") == "botharrow";
            let kind = ElementKind::DataFlow(DataFlowProps { source, target, both_ways });
            let mut data = self.data(transition, kind, &[]);
            // The data is the guard; Astah names the transition after it, in brackets.
            data.name =
                r.obj(transition, "guard").map(|g| r.name(g)).unwrap_or_default().trim().to_owned();
            self.create(owner, data, Some(transition));
        }
        if let Some(diagram) = r.obj(graph, "diagram") {
            self.diagrams.push((owner, diagram));
        }
    }
}
