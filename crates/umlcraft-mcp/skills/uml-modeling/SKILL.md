---
name: uml-modeling
description: Draw and change UML diagrams, ER diagrams and structograms in UmlCraft with its MCP tools. Use when asked to model a system, sketch classes, use cases, sequences, activities, states, components, requirements or a database, or to turn code or a description into a diagram.
---

# Modeling with UmlCraft

UmlCraft keeps a project: a model tree (packages, classes, actors, …) and diagrams that show
parts of it. One element may appear on several diagrams; deleting it from the model removes it
everywhere, removing it from a diagram keeps it in the model.

## Before you start

1. Call `get_document`. It tells whether the project is the one open in the UmlCraft app
   (`live`: the user watches every change and can undo it with Ctrl+Z), which diagrams exist,
   what is selected, and the folders files may be read from and written to.
2. If the user refers to "this diagram" or "the selected class", take it from `get_document`
   (the diagram shown, the selection), not from a guess.
3. Look before you change: `list_elements` for the model tree, `get_diagram` for what a
   diagram shows and which tools its kind offers.

## Pick the diagram kind

| The question | Kind (`create_diagram`) |
|---|---|
| Which classes, attributes, operations and relationships? | `class` |
| Which objects exist at one moment, with which values? | `object` |
| Who uses the system for what? | `use_case` |
| Who calls whom, in which order? | `sequence` (see [sequence diagrams](references/sequence-diagrams.md)) |
| Who talks to whom, with numbered messages along the links? | `communication` (see [communication diagrams](references/communication-diagrams.md)) |
| Which steps, decisions and parallel flows? | `activity` |
| Which steps and decisions, in classic flowchart symbols? | `flowchart` (see [flowcharts](references/flowcharts.md)) |
| Where does data come from, which processes change it, where is it kept? | `data_flow` (see [data flow diagrams](references/data-flow-diagrams.md)) |
| Which states does one thing go through? | `state_machine` |
| When do a few things change state, and within which time limits? | `timing` (see [timing diagrams](references/timing-diagrams.md)) |
| Which parts and interfaces make up the software? | `component` |
| Which machines run which artifacts? | `deployment` |
| Which parts and ports does a class hold inside? | `composite_structure` |
| Which tables, keys and relationships? | `entity_relationship` (see [ER diagrams](references/er-diagrams.md)) |
| What must the system do, and what satisfies and verifies it? | `requirement` (SysML; see [requirement diagrams](references/requirement-diagrams.md)) |
| Which requirements are there, listed with ID and text? | `requirement_table` (SysML; see [requirement tables](references/requirement-diagrams.md)) |
| The same as SysML draws it: rates, probabilities, control operators, allocation | `activity` with `sysml` (see [SysML diagrams](references/sysml-block-diagrams.md)) |
| Which blocks make up a system, physical or not? | `block_definition` (SysML; see [SysML block diagrams](references/sysml-block-diagrams.md)) |
| Which parts, ports and connectors does a block hold inside? | `internal_block` (SysML; see [SysML block diagrams](references/sysml-block-diagrams.md)) |
| Which equations bind the values of a block? | `parametric` (SysML; see [SysML block diagrams](references/sysml-block-diagrams.md)) |
| Which functions create, read, update or delete which data? | `crud_matrix` (see [CRUD matrices](references/crud-matrices.md)) |
| Collect and sort ideas around one theme | `mind_map` (see [mind maps](references/mind-maps.md)) |
| Show what an element depends on and what depends on it | `traceability_map` (see [traceability maps](references/traceability-maps.md)) |
| How does one algorithm or method run? | a structogram (see [structograms](references/structograms.md)) |

The references hold what each kind needs beyond the steps below; read the one for the kind
you draw.

## Draw a diagram

1. `create_diagram` with `kind` and `name` (and `owner` to put it into a package).
2. `create_element` for each box, with a tool `get_diagram` lists for the kind (`class`,
   `interface`, `actor`, `useCase`, `lifeline`, `action`, `state`, `component`, `node`,
   `comment` for a note, …). No position is needed; `arrange_diagram` places them later.
   Activities start at an `initialNode` and end at an `activityFinal`, with `decision`,
   `merge`, `fork` and `join` between their actions; state machines start at an
   `initialPseudostate` and may end at a `finalState`.
3. `add_member` for attributes and operations, written as in a class box:
   `- name : String [0..1] = "x"`, `+ total(tax : double) : int`, an enumeration literal
   `RED`. A type that names a class of the model refers to it.
4. `connect` for relationships (`association`, `generalization`, `realization`,
   `dependency`, `include`, `extend`, `flow`, `transition`, `message`, …). Give association
   ends right away with `source_end` and `target_end` (`role`, `multiplicity` such as `0..1`
   or `*`, `navigability`, `aggregation` `shared` or `composite` at the whole). Mind the
   direction: a generalization runs from the specific
   to the general, a realization from the class to the interface, an `include` and an
   `extend` from the including or extending use case. UmlCraft refuses what UML does not
   allow; read its message and pick another relationship rather than retrying.
5. `update_element` for what comes later: association ends, abstract or static members,
   stereotypes, the guard of a flow or transition, a transition's `trigger [guard] / effect`
   (as `text`), documentation. `attribute_compartment` and `operation_compartment` false
   leave a class box's compartments out, where a convention draws no empty ones.
6. `arrange_diagram` (every kind but sequence diagrams), then `render_diagram` and look at the
   picture. Fix what reads badly: a crossing that `arrange_diagram` with `direction` `right`
   avoids, a box that belongs into a package, a missing multiplicity. On a diagram the user
   drew by hand, `tidy_diagram` instead of `arrange_diagram`: it keeps their layout and only
   lines up, evens out gaps, removes overlaps and puts the nodes on the grid.
7. `check_model` with `severity` `warning`: fix its errors and warnings (a class that does not
   implement its interface, a type written as text although the class exists, a state no
   transition reaches) before you call the model done. When the user asks you to review
   their model, start with `check_model` and explain each finding.

Use `batch` for a whole diagram or any change of several steps: it is one undo step for the
user, and nothing changes if one call fails. A string `$0.element` in a later call takes the
field `element` from the reply of call 0 (`create_diagram` replies with `diagram`,
`create_element` and `connect` with `element`):

```json
{ "calls": [
  { "tool": "create_diagram", "arguments": { "kind": "class", "name": "Orders" } },
  { "tool": "create_element", "arguments": { "diagram": "$0.diagram", "tool": "class", "name": "Order" } },
  { "tool": "create_element", "arguments": { "diagram": "$0.diagram", "tool": "class", "name": "OrderLine" } },
  { "tool": "add_member", "arguments": { "owner": "$1.element", "text": "+ total() : Money" } },
  { "tool": "connect", "arguments": { "diagram": "$0.diagram", "tool": "association", "source": "$1.element", "target": "$2.element" } },
  { "tool": "arrange_diagram", "arguments": { "diagram": "$0.diagram" } }
] }
```

The tools' own schemas name every argument; check them when unsure, as `batch` passes the
arguments on unchanged.

## Model well

- Name classes with singular nouns (`Order`, not `Orders`), operations with verbs, use cases
  as goals of the actor (`Borrow book`).
- Keep a diagram to one purpose and about a dozen boxes; split a larger model into packages
  and diagrams, and show an existing element on another diagram with `show_element` instead
  of creating a second one with the same name.
- Prefer an association with multiplicities over an attribute typed with another class when
  the relationship matters to the reader.
- Put notes (`comment`, joined with `noteAnchor`) where a constraint or decision needs words.

## Changes, undo and files

- Every change can be taken back with `undo` (and `redo`); in the app the user can also use
  Ctrl+Z. After a mistake, undo rather than repairing by hand.
- `delete_element` removes an element from the model with what it owns and its relationships;
  `remove_from_diagram` only takes it off one diagram.
- `save_file`, `open_file`, `export_image` (SVG, PNG, and `.nsd` for structograms;
  `lifelines_only` for a sequence diagram as a blank template) and `export_sql` work in the
  folders `get_document` lists. Do not save or replace the user's files unless asked; saving or
  exporting replaces another file only with `overwrite`.
- `screenshot` shows the app's whole window while it runs; `render_diagram` draws one diagram
  with or without the app and is the better check of your own work.
