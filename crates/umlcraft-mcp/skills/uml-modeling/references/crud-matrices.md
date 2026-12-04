# CRUD matrices

A CRUD matrix (`crud_matrix`) answers which functions create, read, update or delete which
data. Its rows are functions (use cases, data flow processes, actions), its columns data (ER
entities, classes, data stores). Each cell holds any of the letters C, R, U and D.

## Axes

`add_to_axes` (in `create_diagram` or `update_element`) takes diagrams or elements:

- a use case, activity, flowchart or data flow diagram adds a group of rows with the
  functions it shows, under the diagram's name;
- an ER or class diagram adds a group of columns with its entities and classes;
- a single function or piece of data goes at the end of its axis.

`remove_from_axes` takes them off again (a diagram with its whole group); the model keeps
them. Group rows and columns and the totals sum up the cells they stand for; `row_groups`,
`column_groups`, `row_totals`, `column_totals` and `process_ids` switch them on and off.

## Cells

`cells` sets what a function does with data: `{ "function": id, "data": id, "access": "CR" }`.
An empty `access` clears the cell. The letters belong to the model, not to the matrix: every
matrix showing the same pair shows them. `get_diagram` lists the axes (`rows`, `columns`, each
a list of groups with their `members`) and the cells that have letters (`cells`).

## Example

```json
{ "calls": [
  { "tool": "create_diagram", "arguments": { "kind": "use_case", "name": "Shop" } },
  { "tool": "create_element", "arguments": { "diagram": "$0.diagram", "tool": "useCase", "name": "Order" } },
  { "tool": "create_element", "arguments": { "diagram": "$0.diagram", "tool": "useCase", "name": "Pay" } },
  { "tool": "create_diagram", "arguments": { "kind": "entity_relationship", "name": "Tables" } },
  { "tool": "create_element", "arguments": { "diagram": "$3.diagram", "tool": "erEntity", "name": "Customer" } },
  { "tool": "create_element", "arguments": { "diagram": "$3.diagram", "tool": "erEntity", "name": "Invoice" } },
  { "tool": "create_diagram", "arguments": { "kind": "crud_matrix", "name": "CRUD", "add_to_axes": ["$0.diagram", "$3.diagram"] } },
  { "tool": "update_element", "arguments": { "id": "$6.diagram", "cells": [
      { "function": "$1.element", "data": "$4.element", "access": "R" },
      { "function": "$1.element", "data": "$5.element", "access": "C" },
      { "function": "$2.element", "data": "$5.element", "access": "RU" }
  ] } }
] }
```
