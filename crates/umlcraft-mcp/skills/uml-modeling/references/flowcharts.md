# Flowcharts

A flowchart is an activity diagram drawn with the classic flowchart symbols: each step is an
action shown as the symbol of its kind. Use it for a program's or a business process's steps
when the readers know flowcharts better than UML; for parallel flows, objects and pins draw an
`activity` diagram instead.

## Elements

| Tool | Symbol | For |
|---|---|---|
| `flowProcess` | rectangle | a step |
| `flowPredefinedProcess` | rectangle with double sides | a step described elsewhere (a subroutine) |
| `flowManualOperation` | trapezoid | a step done by hand |
| `flowPreparation` | hexagon | setting up what follows (initialization) |
| `flowDecision` | diamond | a question; give the outgoing flows the answers as guards (`update_element` with `guard`: `yes`, `no`) |
| `flowData` | parallelogram | data going in or out |
| `flowStoredData` | curved sides | data kept for later |
| `flowDocument` | wavy bottom | a document, a report |
| `flowManualInput` | slanted top | data typed in by hand |
| `flowDisplay` | screen | output on a screen |
| `flowCard` | cut corner | a punched card |
| `flowInternalStorage` | box with lines | data in memory |
| `flowSequentialStorage` | circle on a line | data on tape |
| `flowDisk` | lying cylinder | data on a disk |
| `flowDatabase` | standing cylinder | data in a database |
| `flowServer`, `flowMachine` | icons | a server, a computer; the name goes below |
| `flowLoopStart`, `flowLoopEnd` | cut corners top / bottom | a loop with its condition at the start |
| `activityConnector` | circle | continues the chart elsewhere on the page; two connectors of the same name belong together |
| `flowOffPageConnector` | pentagon | continues the chart on another page |
| `initialNode`, `activityFinal` | dots | start and end |
| `partition` | swimlane | who does the steps inside it |

The symbols keep their width and break a long name into lines; they grow downwards to hold it.
Connect the steps with `flow`, in the order they run.

## Example

```json
{ "calls": [
  { "tool": "create_diagram", "arguments": { "kind": "flowchart", "name": "Login" } },
  { "tool": "create_element", "arguments": { "diagram": "$0.diagram", "tool": "initialNode" } },
  { "tool": "create_element", "arguments": { "diagram": "$0.diagram", "tool": "flowManualInput", "name": "Enter name and password" } },
  { "tool": "create_element", "arguments": { "diagram": "$0.diagram", "tool": "flowDecision", "name": "Valid?" } },
  { "tool": "create_element", "arguments": { "diagram": "$0.diagram", "tool": "flowDisplay", "name": "Show the start page" } },
  { "tool": "connect", "arguments": { "diagram": "$0.diagram", "tool": "flow", "source": "$1.element", "target": "$2.element" } },
  { "tool": "connect", "arguments": { "diagram": "$0.diagram", "tool": "flow", "source": "$2.element", "target": "$3.element" } },
  { "tool": "connect", "arguments": { "diagram": "$0.diagram", "tool": "flow", "source": "$3.element", "target": "$4.element" } },
  { "tool": "connect", "arguments": { "diagram": "$0.diagram", "tool": "flow", "source": "$3.element", "target": "$2.element" } },
  { "tool": "update_element", "arguments": { "id": "$7.element", "guard": "yes" } },
  { "tool": "update_element", "arguments": { "id": "$8.element", "guard": "no" } },
  { "tool": "arrange_diagram", "arguments": { "diagram": "$0.diagram" } }
] }
```
