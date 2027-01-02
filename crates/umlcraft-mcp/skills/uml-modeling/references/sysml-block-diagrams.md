# SysML diagrams

This is about SysML's three diagrams of blocks; what SysML makes of UML's use case, sequence,
state machine and activity diagrams is further down.

Three diagrams describe a system made of blocks. Blocks are classes «block», constraint blocks
classes «constraint», value types data types «valueType», so the tools for classes work on them.

| Kind | Shows |
|---|---|
| `block_definition` (`bdd`) | blocks, constraint blocks and value types and how they relate |
| `internal_block` (`ibd`) | the inside of one block: parts, ports and connectors |
| `parametric` (`par`) | the equations of one block and the values they bind |

Give `internal_block` and `parametric` diagrams the block as `owner`: the block is then already
on the diagram as its frame, and `create_element` puts what is inside its border into it. In a
package, draw a `block` first and the parts inside it.

## Elements

- `block`, `constraintBlock`, `valueType`: boxes. A constraint block's equations are its
  `constraints` (`update_element`, without braces), its parameters the ports it owns.
- `part`, `valueProperty`: attributes of the block drawn around them. Type them with
  `update_element` and the member `text`, e.g. `engine : Engine`.
- `constraintProperty`: the use of a constraint block. It takes the first constraint block
  there is, else a new one; another one is set like the type of a part (`law : Newton`).
- `port`: on the border of a block or of a typed part. `constraintParameter`: on the border of a
  constraint property; it belongs to the constraint block, so every use of it has it.

## Relationships

- `composition`: from the whole to the part. It does not make a part on internal block
  diagrams; draw that one there.
- `connector`: between parts and ports. `bindingConnector`: «equal», between a value and a
  parameter.

These two kinds of inside diagrams are not arranged automatically: give `x` and `y`.

## Diagrams SysML takes from UML

`create_diagram` with `"sysml": true` draws a `use_case`, `sequence`, `state_machine` or
`activity` diagram as SysML's, in a frame with SysML's header such as
`act [activity] Ride [Ride]`; `update_element` changes it later. Elements and relationships are
UML's. Activity diagrams add:

- `controlOperator`: an action «controlOperator» that starts and stops others.
- `allocatePartition`: a partition «allocate», named after the block that does what is in it.
- `continuousFlow`, `discreteFlow`: flows «continuous» and «discrete».
- `rate` on flows, object nodes, pins and activity parameters, `probability` on flows out of a
  decision (`update_element`).
- The stereotypes `continuous`, `discrete`, `noBuffer`, `overwrite` and `optional` on object
  nodes, pins and activity parameters (`update_element` with `stereotypes`).

```json
{ "calls": [
  { "tool": "create_diagram", "arguments": { "kind": "activity", "name": "Brake", "sysml": true } },
  { "tool": "create_element", "arguments": { "diagram": "$0.diagram", "tool": "allocatePartition", "name": "Controller", "x": 40, "y": 60 } },
  { "tool": "create_element", "arguments": { "diagram": "$0.diagram", "tool": "controlOperator", "name": "Watch the wheels", "x": 70, "y": 130 } },
  { "tool": "create_element", "arguments": { "diagram": "$0.diagram", "tool": "decision", "name": "", "x": 130, "y": 250 } },
  { "tool": "create_element", "arguments": { "diagram": "$0.diagram", "tool": "objectNode", "name": "pressure", "x": 90, "y": 350 } },
  { "tool": "create_element", "arguments": { "diagram": "$0.diagram", "tool": "action", "name": "Release", "x": 360, "y": 244 } },
  { "tool": "create_element", "arguments": { "diagram": "$0.diagram", "tool": "action", "name": "Press", "x": 360, "y": 350 } },
  { "tool": "connect", "arguments": { "diagram": "$0.diagram", "tool": "flow", "source": "$2.element", "target": "$3.element" } },
  { "tool": "connect", "arguments": { "diagram": "$0.diagram", "tool": "flow", "source": "$3.element", "target": "$4.element" } },
  { "tool": "connect", "arguments": { "diagram": "$0.diagram", "tool": "flow", "source": "$3.element", "target": "$5.element" } },
  { "tool": "connect", "arguments": { "diagram": "$0.diagram", "tool": "continuousFlow", "source": "$4.element", "target": "$6.element" } },
  { "tool": "update_element", "arguments": { "id": "$8.element", "probability": "0.9" } },
  { "tool": "update_element", "arguments": { "id": "$9.element", "probability": "0.1" } },
  { "tool": "update_element", "arguments": { "id": "$10.element", "rate": "50/s" } },
  { "tool": "update_element", "arguments": { "id": "$4.element", "stereotypes": ["overwrite"], "rate": "50/s" } }
] }
```

## Example of blocks

```json
{ "calls": [
  { "tool": "create_diagram", "arguments": { "kind": "block_definition", "name": "Vehicle" } },
  { "tool": "create_element", "arguments": { "diagram": "$0.diagram", "tool": "block", "name": "Car" } },
  { "tool": "create_element", "arguments": { "diagram": "$0.diagram", "tool": "block", "name": "Engine" } },
  { "tool": "connect", "arguments": { "diagram": "$0.diagram", "tool": "composition", "source": "$1.element", "target": "$2.element" } },
  { "tool": "create_element", "arguments": { "diagram": "$0.diagram", "tool": "constraintBlock", "name": "Newton" } },
  { "tool": "update_element", "arguments": { "id": "$4.element", "constraints": ["F = m * a"] } },
  { "tool": "arrange_diagram", "arguments": { "diagram": "$0.diagram" } },
  { "tool": "create_diagram", "arguments": { "kind": "internal_block", "name": "Drive", "owner": "$1.element" } },
  { "tool": "create_element", "arguments": { "diagram": "$7.diagram", "tool": "part", "name": "engine", "x": 60, "y": 90 } },
  { "tool": "update_element", "arguments": { "id": "$8.element", "text": "engine : Engine" } },
  { "tool": "create_element", "arguments": { "diagram": "$7.diagram", "tool": "part", "name": "gearbox", "x": 300, "y": 90 } },
  { "tool": "connect", "arguments": { "diagram": "$7.diagram", "tool": "connector", "source": "$8.element", "target": "$10.element" } },
  { "tool": "create_diagram", "arguments": { "kind": "parametric", "name": "Motion", "owner": "$1.element" } },
  { "tool": "create_element", "arguments": { "diagram": "$12.diagram", "tool": "valueProperty", "name": "mass", "x": 50, "y": 100 } },
  { "tool": "create_element", "arguments": { "diagram": "$12.diagram", "tool": "constraintProperty", "name": "law", "x": 300, "y": 100 } },
  { "tool": "create_element", "arguments": { "diagram": "$12.diagram", "tool": "constraintParameter", "name": "m", "on": "$14.element" } },
  { "tool": "connect", "arguments": { "diagram": "$12.diagram", "tool": "bindingConnector", "source": "$13.element", "target": "$15.element" } }
] }
```
