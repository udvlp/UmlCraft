# Requirement diagrams

A requirement diagram (SysML) shows what a system must do and how requirements relate to each
other, to the model elements that satisfy them and to the test cases that verify them. It is
drawn in a frame `req [package] Name [Name]`.

## Elements

- `requirement`: a box «requirement» with the name, then `Id = …` and `text = …` below a
  line. Set both with `update_element`, `identifier` (e.g. `REQ-1`) and `text`; the text is
  broken into lines to the box's width and the box grows downwards to hold it.
- `testCase`: a box «testCase» that verifies requirements; it has an `identifier` too.

Name requirements by what they are about (`Response time`, `Login`), and write the text as one
testable statement: "The system shall answer a search within 2 s."

## Relationships

All run from the dependent element to the requirement it depends on; UmlCraft refuses the
other direction.

| Tool | From | To | Meaning |
|---|---|---|---|
| `containment` | requirement | requirement it contains | the second is part of the first; it moves into it in the model tree (circled plus at the container) |
| `deriveReqt` | derived requirement | requirement it comes from | refines a requirement into a more specific one |
| `copyReqt` | copy | original requirement | the same text reused elsewhere |
| `satisfy` | class, block, component, use case, … | requirement | the design element meets the requirement |
| `verify` | test case | requirement | the test shows the requirement is met |
| `refine` | use case, activity, … | requirement | describes the requirement more precisely |
| `trace` | requirement | requirement | a general link without more meaning |

Containment also works between test cases. A class or use case drawn for `satisfy` or `refine`
comes from another diagram with `show_element`, or is created on this one with its own tool
(`get_diagram` lists them).

## Example

```json
{ "calls": [
  { "tool": "create_diagram", "arguments": { "kind": "requirement", "name": "Shop" } },
  { "tool": "create_element", "arguments": { "diagram": "$0.diagram", "tool": "requirement", "name": "Checkout" } },
  { "tool": "update_element", "arguments": { "id": "$1.element", "identifier": "REQ-1", "text": "Customers can pay for the items in their cart." } },
  { "tool": "create_element", "arguments": { "diagram": "$0.diagram", "tool": "requirement", "name": "Card payment" } },
  { "tool": "update_element", "arguments": { "id": "$3.element", "identifier": "REQ-1.1", "text": "Customers can pay by credit card." } },
  { "tool": "connect", "arguments": { "diagram": "$0.diagram", "tool": "containment", "source": "$1.element", "target": "$3.element" } },
  { "tool": "create_element", "arguments": { "diagram": "$0.diagram", "tool": "testCase", "name": "Pay by card" } },
  { "tool": "connect", "arguments": { "diagram": "$0.diagram", "tool": "verify", "source": "$6.element", "target": "$3.element" } },
  { "tool": "arrange_diagram", "arguments": { "diagram": "$0.diagram" } }
] }
```

## Requirement tables

A diagram of kind `requirement_table` lists the requirements of its package (and of the
packages inside it) in rows of ID, name and text. It has no tools: the rows follow the model,
so create and change the requirements on a requirement diagram or with `update_element`, and
the table shows them. `get_diagram` returns the rows in their order (`rows`, each with
`element`, `identifier`, `name`, `text` and its nesting `depth`). `create_diagram` and
`update_element` take its settings: `table_columns` (`["id", "name", "text"]` by default),
`table_order` (`structure`, nested requirements below their parent, or `id`, `name`, `text`,
each also `_descending`), `subpackages` and `levels` (0 lists all levels of nesting).

```json
{ "tool": "create_diagram", "arguments": { "kind": "requirement_table", "name": "Shop requirements", "table_order": "id" } }
```
