//! Traceability maps: Astah keeps them as mind maps tagged `jude.traceability_map`, whose style
//! map names the element they start at (`refer.id`, Astah's id of it) and how far they go. The
//! topics are a cache Astah rebuilds; UmlCraft computes them from the model.

use super::*;
use umlcraft_model::TraceabilityProps;

/// The tag that makes a mind map a traceability map.
pub(super) const TRACE_TAG: &str = "jude.traceability_map";

impl Importer<'_> {
    /// A traceability map's settings from its style map, but its root, which
    /// [`Self::trace_roots`] finds once every element exists.
    pub(super) fn traceability(&self, object: ObjId) -> TraceabilityProps {
        let flag = |key: &str| self.r.style(object, key).is_none_or(|v| v.trim() != "false");
        let depth = self
            .r
            .style(object, "req.show.topic.hierarchy")
            .and_then(|v| v.trim().parse::<u8>().ok())
            .map_or(1, |d| d.clamp(1, umlcraft_model::trace::MAX_DEPTH));
        TraceabilityProps {
            root: None,
            depth,
            targets: flag("req.show.depend.to"),
            sources: flag("req.show.depend.by"),
            diagrams: flag("req.show.diagram"),
        }
    }

    /// The roots of the traceability maps: the elements whose Astah id their `refer.id` names.
    pub(super) fn trace_roots(&mut self) {
        let maps = std::mem::take(&mut self.trace_maps);
        if maps.is_empty() {
            return;
        }
        let by_astah_id: HashMap<String, Id> = self
            .ids
            .iter()
            .map(|(&obj, &id)| (self.r.text(obj, "id"), id))
            .filter(|(key, _)| !key.is_empty())
            .collect();
        for (diagram, object) in maps {
            let Some(refer) = self.r.style(object, "refer.id") else { continue };
            let Some(&root) = by_astah_id.get(refer.trim()) else { continue };
            self.update_kind(diagram, |kind| match kind {
                ElementKind::Diagram(p) => {
                    p.trace.root = Some(root);
                    true
                }
                _ => false,
            });
        }
    }
}
