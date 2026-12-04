# Timing diagrams

A timing diagram (`timing`) shows how the states of a few lifelines change over time, and the
messages and time limits that tie them together: a door that must open within two seconds
of a valid code, a sensor sampled every 10 ms. Read it from left to right along the time axis
at the bottom; each lifeline has a lane of its own, one below the other, with its states
listed top to bottom and a line stepping between them.

UmlCraft lays a timing diagram out by itself: lanes stack in the order they were made, and
everything else stands at a time. There are no positions to give and nothing for
`arrange_diagram` to do. Times are in ticks of the axis: `2` is the third tick (they count
from 0), `2.5` halfway from it to the next.

## The axis

- `create_diagram` with `kind: "timing"` makes the diagram inside a new interaction, with 10
  ticks numbered 0 to 9, and replies with its `ticks`.
- `ticks` sets them, on `create_diagram` or later with `update_element` on the diagram: a
  number of ticks numbered from 0 (`"ticks": 8`), or their labels (`["0", "t", "t+1"]`, `""`
  for none). Replacing the ticks moves nothing; times keep their tick numbers.
- `unit` (`ms`, `s`) with `show_unit: true` writes the unit after the labels that are
  numbers other than 0.

## Lanes and states

- `create_element` with `tool: "lifeline"` adds a lane below the others; `name`, and
  `classifier` for the class it stands for (`d4 : Dock`). The reply's `element` is the
  lifeline, its `presentation` the lane; either works as `source` and `target`.
- `states` lists the states, top to bottom (`["Locked", "Open"]`).
- `timeline` says when the lifeline changes state: a list of `{ "tick": 2, "state": "Open" }`,
  the state by name or index, each change lasting until the next. Before the first change no
  line is drawn, so start at tick 0. `"continuous": true` lets the line slope to the next
  change's state instead of stepping there.
- Both go with `create_element` or `update_element`. `timeline` replaces the whole timeline
  (`[]` clears it); renaming `states` keeps the changes to the states whose names stay.

## Messages and constraints

`connect` takes times instead of heights:

- `message`, `asyncMessage` and `reply` run from lifeline `source` at `send` to lifeline
  `target` at `receive`. Without times a message goes to the next whole tick after the last
  one and arrives half a tick later. A call's `name` may be `name(arguments)`.
- `durationConstraint` on the lifeline `source` spans `from` to `to`; `name` is the limit
  without braces (`0..2 s`). Its line runs near the bottom of the lane unless `y` gives its
  height.
- `timeConstraint` marks the lifeline `source` at `at` (`name`: `t`, `t..t+3`).

`update_element` moves them later: a message's `send` and `receive`, a duration's `from`,
`to` and `y`, a time constraint's `at`, by element or presentation. `get_diagram` lists the
`ticks`, the `lanes` with their `states` and `timeline`, the `messages` and the
`constraints`, times in ticks.

Keep a timing diagram to two to four lifelines with a handful of states each; more reads
better as a sequence or state machine diagram.

## Example

```json
{ "calls": [
  { "tool": "create_diagram", "arguments": { "kind": "timing", "name": "Door access", "ticks": 8, "unit": "s", "show_unit": true } },
  { "tool": "create_element", "arguments": { "diagram": "$0.diagram", "tool": "lifeline", "name": "user",
    "states": ["Idle", "Waiting", "Inside"],
    "timeline": [{ "tick": 0, "state": "Idle" }, { "tick": 1, "state": "Waiting" }, { "tick": 4, "state": "Inside" }] } },
  { "tool": "create_element", "arguments": { "diagram": "$0.diagram", "tool": "lifeline", "name": "door",
    "states": ["Locked", "Open"],
    "timeline": [{ "tick": 0, "state": "Locked" }, { "tick": 2, "state": "Open" }, { "tick": 6, "state": "Locked" }] } },
  { "tool": "connect", "arguments": { "diagram": "$0.diagram", "tool": "message", "source": "$1.element", "target": "$2.element", "name": "unlock(code)", "send": 1, "receive": 1.5 } },
  { "tool": "connect", "arguments": { "diagram": "$0.diagram", "tool": "reply", "source": "$2.element", "target": "$1.element", "name": "opened", "send": 2, "receive": 2.5 } },
  { "tool": "connect", "arguments": { "diagram": "$0.diagram", "tool": "durationConstraint", "source": "$2.element", "from": 2, "to": 6, "name": "0..5 s" } },
  { "tool": "connect", "arguments": { "diagram": "$0.diagram", "tool": "timeConstraint", "source": "$1.element", "at": 4, "name": "t" } }
] }
```
