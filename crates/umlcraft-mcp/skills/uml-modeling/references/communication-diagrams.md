# Communication diagrams

A communication diagram shows the same interaction as a sequence diagram, but laid out as a
network: the participants are boxes, the links between them are lines, and each message is a
small numbered arrow beside the link it travels along. Use it when who talks to whom matters
more than the exact order in time.

## Elements

| Tool | For |
|---|---|
| `lifeline` | a participant, named `role : Class` or just `role` |
| `link` | a connection between two participants that messages travel along |
| `message`, `asyncMessage`, `reply` | a message from `source` to `target` |
| `comment`, `noteAnchor` | a note and its anchor |

`connect` with a message tool draws the link between the two lifelines if there is none yet,
so links are only needed for participants that never exchange a message. A message from a
lifeline to itself runs along a loop on that lifeline.

## Numbering

Messages are numbered in the order they are created: `1`, `2`, `3`. A message sent while
handling another one is nested in it: set `activator` to the outer message
(`update_element` with `activator`: the outer message's id) and it is numbered `1.1`, `1.2`, …
below it. An empty `activator` takes the nesting away.

## Example

```json
{ "calls": [
  { "tool": "create_diagram", "arguments": { "kind": "communication", "name": "Checkout" } },
  { "tool": "create_element", "arguments": { "diagram": "$0.diagram", "tool": "lifeline", "name": "cart" } },
  { "tool": "create_element", "arguments": { "diagram": "$0.diagram", "tool": "lifeline", "name": "order" } },
  { "tool": "create_element", "arguments": { "diagram": "$0.diagram", "tool": "lifeline", "name": "stock" } },
  { "tool": "connect", "arguments": { "diagram": "$0.diagram", "tool": "message", "source": "$1.element", "target": "$2.element", "name": "place()" } },
  { "tool": "connect", "arguments": { "diagram": "$0.diagram", "tool": "message", "source": "$2.element", "target": "$3.element", "name": "reserve(items)" } },
  { "tool": "update_element", "arguments": { "id": "$5.element", "activator": "$4.element" } },
  { "tool": "connect", "arguments": { "diagram": "$0.diagram", "tool": "message", "source": "$1.element", "target": "$2.element", "name": "confirm()" } },
  { "tool": "arrange_diagram", "arguments": { "diagram": "$0.diagram" } }
] }
```

This numbers the messages `1: place()`, `1.1: reserve(items)` and `2: confirm()`.
