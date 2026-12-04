# Data flow diagrams

A data flow diagram shows where data comes from, which processes change it, where it is kept
and where it goes, without saying in which order. Use it for the data of a business process
or a system; for the order of steps draw an `activity` diagram or a `flowchart`.

## Elements

| Tool | For |
|---|---|
| `dfdProcess` | a process: what is done to the data; its number goes in `identifier` (`1`, `1.2`) |
| `externalEntity` | someone or something outside the system that data comes from or goes to |
| `dataStore` | data kept for later, such as a file or a table |
| `dfdAnchor` | on a detail diagram: where a flow leaves it for the level above |
| `dataFlow` | data moving from `source` to `target`; its `name` is the data |
| `comment`, `noteAnchor` | a note and its anchor |

Every data flow has a process at one end at least: data reaches a store or an entity only
through a process. `update_element` with `both_ways: true` draws an arrowhead at either end.

External entities and data stores belong to the package, not to one diagram:
`show_element` puts an existing one on another diagram, also a second time on the same
diagram, where it is marked as a copy so that its flows need not cross the drawing.

## Levels

A context diagram has one process for the whole system. A process shown in more detail by a
diagram of its own refers to it: create that diagram, then `update_element` the process with
`detail` set to the diagram's id. Number the processes of the detail diagram below the
process they detail (`1.1`, `1.2`).

## Notation

`dfd_notation` (`create_diagram` or `update_element` on the diagram) is `de_marco` (by
default: processes as circles, data stores between two lines) or `gane_sarson` (processes as
rounded boxes with the number above and the `operation`, who performs it, below).

## Example

```json
{ "calls": [
  { "tool": "create_diagram", "arguments": { "kind": "data_flow", "name": "Withdrawal" } },
  { "tool": "create_element", "arguments": { "diagram": "$0.diagram", "tool": "externalEntity", "name": "Customer" } },
  { "tool": "create_element", "arguments": { "diagram": "$0.diagram", "tool": "dfdProcess", "name": "Check card" } },
  { "tool": "create_element", "arguments": { "diagram": "$0.diagram", "tool": "dfdProcess", "name": "Pay out" } },
  { "tool": "create_element", "arguments": { "diagram": "$0.diagram", "tool": "dataStore", "name": "Account" } },
  { "tool": "update_element", "arguments": { "id": "$2.element", "identifier": "1" } },
  { "tool": "update_element", "arguments": { "id": "$3.element", "identifier": "2" } },
  { "tool": "connect", "arguments": { "diagram": "$0.diagram", "tool": "dataFlow", "source": "$1.element", "target": "$2.element", "name": "Card, PIN" } },
  { "tool": "connect", "arguments": { "diagram": "$0.diagram", "tool": "dataFlow", "source": "$2.element", "target": "$3.element", "name": "Card OK" } },
  { "tool": "connect", "arguments": { "diagram": "$0.diagram", "tool": "dataFlow", "source": "$4.element", "target": "$3.element", "name": "Balance" } },
  { "tool": "connect", "arguments": { "diagram": "$0.diagram", "tool": "dataFlow", "source": "$3.element", "target": "$1.element", "name": "Money" } },
  { "tool": "arrange_diagram", "arguments": { "diagram": "$0.diagram" } }
] }
```
