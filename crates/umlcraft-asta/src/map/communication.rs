//! Communication diagrams: Astah's collaboration with its classifier roles, the association
//! roles between them and the numbered messages along those, and how they are drawn.

use super::*;

impl Importer<'_> {
    /// Creates the interaction behind a communication diagram: a lifeline per classifier role,
    /// a link per association role and the messages in the order of their sequence numbers,
    /// each nested in the message that activates it.
    pub(super) fn communication(&mut self, owner: Id, diagram: ObjId) -> Option<Id> {
        let r = self.r;
        let collaboration = r.obj(diagram, "collaboration")?;
        let source = r.list(collaboration, "interactions").first().copied();
        let data = ElementData::new(r.name(diagram), ElementKind::Interaction);
        let interaction = self.create(owner, data, source.or(Some(collaboration)))?;
        let roles: Vec<ObjId> = r
            .list(collaboration, "ownedElementOwnership")
            .into_iter()
            .filter_map(|o| r.obj(o, "ownedElement"))
            .collect();
        for &role in roles.iter().filter(|&&o| r.class(o) == "UClassifierRoleImp") {
            let represents = r.obj(role, "base").and_then(|b| self.classifier(b));
            let data = self.data(
                role,
                ElementKind::Lifeline(LifelineProps { represents, ..Default::default() }),
                &[],
            );
            self.create(interaction, data, Some(role));
        }
        for &link in roles.iter().filter(|&&o| r.class(o) == "UAssociationRoleImp") {
            let ends: Vec<Id> = r
                .list(link, "connection")
                .into_iter()
                .filter_map(|end| r.obj(end, "type"))
                .filter_map(|role| self.ids.get(&role).copied())
                .collect();
            let [a, b] = ends[..] else {
                self.skip(link);
                continue;
            };
            let data = self.data(link, ElementKind::link(a, b), &[]);
            self.create(interaction, data, Some(link));
        }
        // Astah keeps the messages in the order they were made; their stored number tells the
        // order of the interaction.
        let mut messages = source.map(|s| r.list(s, "message")).unwrap_or_default();
        let index = |m: ObjId| -> Vec<u32> {
            r.text(m, "index").split('.').map(|n| n.trim().parse().unwrap_or(u32::MAX)).collect()
        };
        messages.sort_by_key(|&m| index(m));
        for &message in &messages {
            self.message(interaction, message);
        }
        for &message in &messages {
            let (Some(&id), Some(activator)) = (
                self.ids.get(&message),
                r.obj(message, "activator").and_then(|a| self.ids.get(&a)),
            ) else {
                continue;
            };
            let activator = *activator;
            self.update_kind(id, |kind| match kind {
                ElementKind::Message(p) => {
                    p.activator = Some(activator);
                    true
                }
                _ => false,
            });
        }
        Some(interaction)
    }

    /// A message's arrow beside the link it runs along, at its place on the link.
    pub(super) fn message_arrow(
        &mut self,
        diagram: Id,
        p: ObjId,
        presentation_of: &HashMap<ObjId, Id>,
    ) {
        let r = self.r;
        let Some(&message) = r.obj(p, "model").and_then(|m| self.ids.get(&m)) else { return };
        let link = r.obj(p, "linkPs").or_else(|| r.list(p, "servers").first().copied());
        let Some(&link) = link.and_then(|l| presentation_of.get(&l)) else {
            self.lost_presentations += 1;
            return;
        };
        let ratio = r.num(p, "pointRatio").unwrap_or(0.5) as f32;
        // Astah's `direction` says whether the arrow points from the link's first end.
        let backward = r.g.bool_field(p, "direction") == Some(false);
        let presentation = Presentation {
            id: Id::generate(),
            element: Some(message),
            shape: Shape::Arrow { link, ratio, backward, labels: Default::default() },
            style: Style::default(),
        };
        self.insert(diagram, presentation, None);
    }
}
