//! Timing diagrams: the states of an interaction's lifelines along a time axis. The axis and
//! its ticks belong to the diagram ([`TimingProps`]); the states a lifeline can be in and when
//! it changes between them belong to the lifeline ([`LifelineTiming`]).

use serde::{Deserialize, Serialize};

/// The time axis of a timing diagram.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TimingProps {
    /// The ticks of the axis, left to right.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub ticks: Vec<Tick>,
    /// The unit written after the tick labels that are numbers (`s`), if `unit_visible`.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub unit: String,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub unit_visible: bool,
}

/// A tick of the time axis: its label (often a number, sometimes a name such as `t`, or
/// nothing) and how far it is from the next tick.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Tick {
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub label: String,
    /// Distance to the next tick, or to the end of the axis after the last one.
    #[serde(default = "unit_width", skip_serializing_if = "is_unit_width")]
    pub width: u16,
}

/// The usual distance between two ticks, as in Astah.
pub const UNIT_WIDTH: u16 = 50;

/// The ticks a new timing diagram starts with.
pub const NEW_TICKS: usize = 10;

/// The most ticks an axis may have.
pub const MAX_TICKS: usize = 1000;

fn unit_width() -> u16 {
    UNIT_WIDTH
}

fn is_unit_width(w: &u16) -> bool {
    *w == UNIT_WIDTH
}

impl Tick {
    pub fn new(label: impl Into<String>) -> Self {
        Self { label: label.into(), width: UNIT_WIDTH }
    }
}

impl TimingProps {
    /// An axis of `n` ticks numbered from 0.
    pub fn numbered(n: usize) -> Self {
        Self { ticks: (0..n).map(|i| Tick::new(i.to_string())).collect(), ..Self::default() }
    }

    /// What tick `i` says on the axis: its label, with the unit after a number other than 0
    /// when the unit is shown.
    pub fn tick_text(&self, i: usize) -> String {
        let Some(tick) = self.ticks.get(i) else { return String::new() };
        let number = tick.label.trim().parse::<f64>().is_ok_and(|v| v.is_finite() && v != 0.0);
        if self.unit_visible && number && !self.unit.is_empty() {
            format!("{} {}", tick.label, self.unit)
        } else {
            tick.label.clone()
        }
    }
}

/// A lifeline's states on timing diagrams.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LifelineTiming {
    /// The states it can be in, top to bottom.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub states: Vec<String>,
    /// When it changes state, by tick; before the first change its state is unknown and no
    /// line is drawn. Sorted by tick, at most one change per tick.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub changes: Vec<StateChange>,
}

/// From tick `tick` on, the lifeline is in state `state` (an index into its states).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StateChange {
    pub tick: u32,
    pub state: u32,
    /// The line moves steadily to the next state until the next change, instead of staying
    /// level and stepping there.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub continuous: bool,
}

impl LifelineTiming {
    pub fn is_empty(&self) -> bool {
        self.states.is_empty() && self.changes.is_empty()
    }

    /// The change in effect at `tick`: the last one at or before it.
    pub fn at(&self, tick: u32) -> Option<&StateChange> {
        self.changes.iter().rev().find(|c| c.tick <= tick)
    }

    /// Puts the lifeline into `state` from `tick` on, until the next change. A change to the
    /// state it is in already is dropped, and so is a following change to the same state,
    /// unless one of them starts a slope.
    pub fn set(&mut self, tick: u32, state: u32, continuous: bool) {
        self.changes.retain(|c| c.tick != tick);
        self.changes.push(StateChange { tick, state, continuous });
        self.normalize();
    }

    /// Removes the change at `tick`, so the state before it goes on.
    pub fn clear(&mut self, tick: u32) {
        self.changes.retain(|c| c.tick != tick);
        self.normalize();
    }

    /// Removes state `index`, the changes to it and shifts the later states up.
    pub fn remove_state(&mut self, index: u32) {
        if (index as usize) < self.states.len() {
            self.states.remove(index as usize);
        }
        self.changes.retain(|c| c.state != index);
        for c in &mut self.changes {
            if c.state > index {
                c.state -= 1;
            }
        }
        self.normalize();
    }

    /// Moves state `from` to place `to` among the states, keeping what the changes mean.
    pub fn move_state(&mut self, from: u32, to: u32) {
        let n = self.states.len() as u32;
        if from >= n || to >= n || from == to {
            return;
        }
        let state = self.states.remove(from as usize);
        self.states.insert(to as usize, state);
        for c in &mut self.changes {
            c.state = if c.state == from {
                to
            } else if from < to && c.state > from && c.state <= to {
                c.state - 1
            } else if to < from && c.state >= to && c.state < from {
                c.state + 1
            } else {
                c.state
            };
        }
    }

    /// Sorts the changes, drops those pointing at no state and those repeating the state
    /// before them, unless one of the two starts a slope.
    pub fn normalize(&mut self) {
        let n = self.states.len() as u32;
        self.changes.retain(|c| c.state < n);
        self.changes.sort_by_key(|c| c.tick);
        self.changes.dedup_by_key(|c| c.tick);
        self.changes.dedup_by(|c, last| last.state == c.state && !last.continuous && !c.continuous);
    }

    /// Removes tick `index` from the timeline: changes at it go, later ones move one back.
    pub fn remove_tick(&mut self, index: u32) {
        self.changes.retain(|c| c.tick != index);
        for c in &mut self.changes {
            if c.tick > index {
                c.tick -= 1;
            }
        }
        self.normalize();
    }

    /// Makes room for a tick inserted at `index`: changes from it on move one on.
    pub fn insert_tick(&mut self, index: u32) {
        for c in &mut self.changes {
            if c.tick >= index {
                c.tick += 1;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn timing(states: &[&str], changes: &[(u32, u32)]) -> LifelineTiming {
        LifelineTiming {
            states: states.iter().map(|s| s.to_string()).collect(),
            changes: changes
                .iter()
                .map(|&(tick, state)| StateChange { tick, state, continuous: false })
                .collect(),
        }
    }

    fn changes(t: &LifelineTiming) -> Vec<(u32, u32)> {
        t.changes.iter().map(|c| (c.tick, c.state)).collect()
    }

    #[test]
    fn setting_a_state_keeps_one_change_per_tick_and_drops_repeats() {
        let mut t = timing(&["Idle", "Busy"], &[(0, 0), (3, 1)]);
        t.set(1, 1, false);
        assert_eq!(changes(&t), [(0, 0), (1, 1)]);
        t.set(1, 0, false);
        assert_eq!(changes(&t), [(0, 0)]);
        t.set(5, 1, false);
        t.clear(0);
        assert_eq!(changes(&t), [(5, 1)]);
        assert_eq!(t.at(4), None);
        assert_eq!(t.at(9).map(|c| c.state), Some(1));
    }

    #[test]
    fn removing_and_moving_states_and_ticks_keeps_the_meaning() {
        let mut t = timing(&["A", "B", "C"], &[(0, 0), (2, 2), (4, 1)]);
        t.move_state(2, 0);
        assert_eq!(t.states, ["C", "A", "B"]);
        assert_eq!(changes(&t), [(0, 1), (2, 0), (4, 2)]);
        t.remove_state(0);
        assert_eq!(changes(&t), [(0, 0), (4, 1)]);
        t.insert_tick(1);
        assert_eq!(changes(&t), [(0, 0), (5, 1)]);
        t.remove_tick(5);
        assert_eq!(changes(&t), [(0, 0)]);
    }

    #[test]
    fn a_tick_shows_its_unit_after_numbers_other_than_zero() {
        let mut props = TimingProps::numbered(3);
        props.ticks[2].label = "t".into();
        props.unit = "ms".into();
        assert_eq!(props.tick_text(1), "1");
        props.unit_visible = true;
        assert_eq!((0..3).map(|i| props.tick_text(i)).collect::<Vec<_>>(), ["0", "1 ms", "t"]);
    }

    #[test]
    fn names_that_parse_as_infinite_or_nan_get_no_unit() {
        let mut props = TimingProps::numbered(4);
        props.unit = "ms".into();
        props.unit_visible = true;
        for (i, label) in ["inf", "NaN", "-infinity"].into_iter().enumerate() {
            props.ticks[i + 1].label = label.into();
        }
        let texts: Vec<String> = (0..4).map(|i| props.tick_text(i)).collect();
        assert_eq!(texts, ["0", "inf", "NaN", "-infinity"]);
    }

    #[test]
    fn a_slope_from_the_same_state_starts_where_it_is_set() {
        let mut t = timing(&["A", "B"], &[(0, 0), (5, 1)]);
        t.set(3, 0, true);
        let all: Vec<(u32, u32, bool)> =
            t.changes.iter().map(|c| (c.tick, c.state, c.continuous)).collect();
        assert_eq!(all, [(0, 0, false), (3, 0, true), (5, 1, false)]);
        // A level repeat still goes.
        t.set(1, 0, false);
        assert_eq!(changes(&t), [(0, 0), (3, 0), (5, 1)]);
    }
}
