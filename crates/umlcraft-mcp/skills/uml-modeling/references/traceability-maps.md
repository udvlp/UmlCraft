# Traceability maps

A traceability map (`traceability_map`) shows how one element is tied into the model: what it
depends on, left of it, and what depends on it, right of it, followed as many relationships
deep as the map asks for. Its topics are computed from the model each time it is drawn, so it
stays current by itself; there is nothing to place, connect or arrange on it.

## Settings

`create_diagram` and `update_element` take:

- `root`: the element the map starts at, any element but the project, a diagram or a
  relationship (a requirement, class, use case, component, …). Without it the map is empty.
- `depth`: how many relationships away from the root the map goes, 1 to 50 (default 1).
- `show_targets`, `show_sources`: show what the root depends on and what depends on it
  (both default to true).
- `show_diagrams`: count the diagrams an element owns as something it depends on (default
  true).

A relationship leads from the element that depends to the one it depends on: dependencies,
realizations and the requirement relations (`satisfy`, `verify`, `refine`, `trace`,
`deriveReqt`, …) from client to supplier, generalizations from the specific to the general
element, includes to the included and extends to the extended use case, and associations
toward an end marked navigable. Each element shows once, where it is first reached.

`get_diagram` lists the map's `topics`: each element with its `level` (0 for the root), the
element it hangs on (`parent`), its `side` (`depends_on` or `depended_on_by`) and the
`relation` that led there (the stereotype or the relationship's type).

## Example

```json
{ "calls": [
  { "tool": "create_diagram", "arguments": { "kind": "traceability_map", "name": "Login trace", "root": "<requirement id>", "depth": 2 } },
  { "tool": "get_diagram", "arguments": { "diagram": "$0.diagram" } }
] }
```

Use a traceability map to check coverage, for example that every requirement is satisfied
by a design element and verified by a test case.
