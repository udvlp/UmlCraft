//! Moving boxes in front of or behind others. A view's presentations are drawn in their order,
//! so the order is the depth: later ones lie in front. Lines are drawn over all boxes whatever
//! their place, and a sequence diagram draws its combined fragments over everything else, see
//! through; the diagram's own frame stays at the back.

use umlcraft_model::{Id, Model, Op, Result, Tx};

use crate::scene::{self, TextMeasure};

/// Where the selected presentations go.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ZOrder {
    /// In front of everything.
    Front,
    /// In front of the next box in front of it that it overlaps.
    Forward,
    /// Behind the next box behind it that it overlaps.
    Backward,
    /// Behind everything but the diagram's frame.
    Back,
}

/// Moves the presentations `ids` of `diagram` as `order` says, keeping their order among
/// themselves. Only boxes count as what they move past; a box with nothing to move past stays.
pub fn reorder(
    tx: &mut Tx<'_>,
    diagram: Id,
    ids: &[Id],
    order: ZOrder,
    measure: &dyn TextMeasure,
) -> Result<()> {
    let model = tx.model();
    let view = model.view_of(diagram)?;
    let mut moving: Vec<Id> = view
        .presentations()
        .iter()
        .map(|p| p.id)
        .filter(|id| ids.contains(id) && !is_frame(model, diagram, *id))
        .collect();
    if moving.is_empty() {
        return Ok(());
    }
    let drawn = scene::build_geometry(model, diagram, measure);
    let rect = |id: Id| drawn.node(id).map(|n| n.rect);
    // The first place a presentation may go: in front of the diagram's frame.
    let floor = |model: &Model| {
        let view = model.view(diagram);
        view.and_then(|v| v.presentations().iter().position(|p| p.element == Some(diagram)))
            .map_or(0, |i| i + 1)
    };
    // Moving forward, the frontmost goes first, so that the others pass it in turn; backward,
    // the backmost.
    if matches!(order, ZOrder::Front | ZOrder::Forward) {
        moving.reverse();
    }
    let mut placed: Vec<Id> = Vec::new();
    for id in moving {
        let model = tx.model();
        let view = model.view_of(diagram)?;
        let Some(index) = view.presentations().iter().position(|p| p.id == id) else { continue };
        // A step forward or back passes a box it overlaps that is not moving along.
        let overlaps = |i: usize| {
            let other = view.presentations()[i].id;
            match (rect(id), rect(other)) {
                (Some(a), Some(b)) => !ids.contains(&other) && a.intersects(&b),
                _ => false,
            }
        };
        let last = view.presentations().len() - 1;
        let target = match order {
            ZOrder::Front => Some(last - placed.len()),
            ZOrder::Back => Some(floor(model) + placed.len()),
            ZOrder::Forward => (index + 1..=last).find(|&i| overlaps(i)),
            ZOrder::Backward => (floor(model)..index).rev().find(|&i| overlaps(i)),
        };
        placed.push(id);
        match target {
            Some(to) if to != index => {
                tx.apply(Op::ReorderPresentation { diagram, id, index: to })?;
            }
            _ => {}
        }
    }
    Ok(())
}

/// Whether `presentation` is `diagram`'s own frame (a sequence diagram's `sd` frame).
fn is_frame(model: &Model, diagram: Id, presentation: Id) -> bool {
    model
        .view(diagram)
        .and_then(|v| v.get(presentation))
        .is_some_and(|p| p.element == Some(diagram))
}

#[cfg(test)]
mod tests {
    use umlcraft_model::sample::order_system;
    use umlcraft_model::{Document, Id, Rect, Shape};

    use super::{ZOrder, reorder};
    use crate::scene::ApproxMeasure;

    /// The boxes of the class diagram, back to front.
    fn boxes(doc: &Document, d: Id) -> Vec<Id> {
        let view = doc.model().view(d).unwrap();
        view.presentations()
            .iter()
            .filter(|p| matches!(p.shape, Shape::Node { .. }))
            .map(|p| p.id)
            .collect()
    }

    #[test]
    fn boxes_move_to_the_front_and_back_and_past_the_ones_they_overlap() {
        let (mut doc, ids) = order_system();
        let d = ids.class_diagram;
        let start = boxes(&doc, d);
        assert!(start.len() >= 3);
        let [a, b, c] = [start[0], start[1], start[2]];
        // `a` and `b` overlap; `c` lies far away.
        doc.edit("place", |tx| {
            tx.set_bounds(d, a, Rect::new(0.0, 0.0, 100.0, 60.0))?;
            tx.set_bounds(d, b, Rect::new(50.0, 30.0, 100.0, 60.0))?;
            tx.set_bounds(d, c, Rect::new(600.0, 600.0, 100.0, 60.0))
        })
        .unwrap();
        let order = |doc: &mut Document, ids: &[Id], z: ZOrder| {
            doc.edit("order", |tx| reorder(tx, d, ids, z, &ApproxMeasure)).unwrap();
            let all = boxes(doc, d);
            let at = |id: Id| all.iter().position(|&p| p == id).unwrap();
            (at(a), at(b), at(c))
        };
        let (ia, ib, _) = order(&mut doc, &[a], ZOrder::Forward);
        assert!(ia > ib, "a passed b, which it overlaps");
        let (ia, ib, _) = order(&mut doc, &[a], ZOrder::Backward);
        assert!(ia < ib);
        // Nothing overlaps `c`: a step does nothing.
        let before = boxes(&doc, d);
        order(&mut doc, &[c], ZOrder::Forward);
        order(&mut doc, &[c], ZOrder::Backward);
        assert_eq!(boxes(&doc, d), before);
        let last = boxes(&doc, d).len() - 1;
        let (ia, ib, _) = order(&mut doc, &[a, b], ZOrder::Front);
        assert_eq!((ia, ib), (last - 1, last), "both in front, in their order");
        let (ia, ib, _) = order(&mut doc, &[b, a], ZOrder::Back);
        assert_eq!((ia, ib), (0, 1));
        doc.model().check().unwrap();
    }

    #[test]
    fn the_frame_of_a_sequence_diagram_stays_at_the_back() {
        let (mut doc, ids) = order_system();
        let d = ids.sequence_diagram;
        let view = doc.model().view(d).unwrap();
        let frame = view.presentations().iter().find(|p| p.element == Some(d)).unwrap().id;
        let last = view.presentations().last().unwrap().id;
        doc.edit("order", |tx| reorder(tx, d, &[last, frame], ZOrder::Back, &ApproxMeasure))
            .unwrap();
        let view = doc.model().view(d).unwrap();
        assert_eq!(view.presentations()[0].id, frame);
        assert_eq!(view.presentations()[1].id, last);
    }
}
