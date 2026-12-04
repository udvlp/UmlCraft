//! Settings of traceability maps: diagrams that show what an element depends on and what
//! depends on it, followed through the model. A map stores only these settings; its topics
//! follow the model.

use serde::{Deserialize, Serialize};

use crate::id::Id;

/// Which element a traceability map starts at and how far it follows the relationships.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TraceabilityProps {
    /// The element in the middle (a weak reference: deleting it leaves an empty map).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub root: Option<Id>,
    /// How many steps away from the root the map goes, 1 to 50.
    #[serde(default = "one")]
    pub depth: u8,
    /// Show what the root depends on (left of it).
    #[serde(default = "yes")]
    pub targets: bool,
    /// Show what depends on the root (right of it).
    #[serde(default = "yes")]
    pub sources: bool,
    /// Show the diagrams an element owns, as something it depends on.
    #[serde(default = "yes")]
    pub diagrams: bool,
}

fn yes() -> bool {
    true
}

fn one() -> u8 {
    1
}

/// The deepest a traceability map goes, as in Astah.
pub const MAX_DEPTH: u8 = 50;

impl Default for TraceabilityProps {
    fn default() -> Self {
        Self { root: None, depth: 1, targets: true, sources: true, diagrams: true }
    }
}

impl TraceabilityProps {
    /// Forgets the root if it is `target`. Returns whether it did.
    pub fn unlink(&mut self, target: Id) -> bool {
        let hit = self.root == Some(target);
        if hit {
            self.root = None;
        }
        hit
    }
}
