# UmlCraft

A UML modeling tool written in Rust with [GPUI](https://gpui.rs), built from scratch. It opens
and writes `.asta` project files, opens StarUML's `.mdj` files and imports Java, C#, C++ and
Python source code. Developed
and maintained by Ulf Haueisen ([@udvlp](https://github.com/udvlp)).

![UmlCraft with the sample project's state machine diagram](assets/screenshot.png)

New to UmlCraft? [Getting started](GETTING-STARTED.md) explains in a quarter of an hour how
it works and why it is not a drawing program ([auf Deutsch](GETTING-STARTED.de.md),
[en français](GETTING-STARTED.fr.md)).

## Download

Releases for Windows (x64 and arm64: installer and `.zip`), macOS (universal) and Linux (x64
and arm64: `.deb`, `.rpm`, AppImage and `.tar.gz`; x64 only: Arch package, Flatpak and Snap)
are on the [releases page](https://github.com/udvlp/UmlCraft/releases).
On Arch Linux, `sudo pacman -U` installs the release's `.pkg.tar.zst`;
`packaging/arch/PKGBUILD` builds the same package from source.
On macOS, Homebrew installs it from UmlCraft's own tap: `brew install --cask udvlp/tap/umlcraft`.
On NixOS, the flake builds UmlCraft from source: `nix run github:udvlp/UmlCraft`, or
`nix profile install github:udvlp/UmlCraft`; a NixOS configuration adds the flake's
`overlays.default` and then `pkgs.umlcraft`. It needs a Vulkan driver
(`hardware.graphics.enable = true`). With Nix on another distribution, the app does not see
that system's drivers and needs Nix's own, for example through nixGL.
The Windows and macOS builds are signed, the macOS build also notarized by Apple. What changed
between releases is in the [changelog](CHANGELOG.md).

## Diagrams

| Diagram | What it covers |
| --- | --- |
| Class | Classes, interfaces (also as a circle), enumerations, data types, packages and subsystems, actors of the model as stick figures; attributes, operations and template parameters with bounds and defaults; associations with roles, multiplicities, navigability, aggregation, qualifiers and static ends; generalization, realization, dependency; association classes, joined to their association by a dashed line; constraints (`{age > 0}`) on attributes, operations and lines, a line's labels dragged together as in Astah; constraints between two associations such as `{xor}`, a dashed line between the middles of their lines; generalizations sharing one triangle (shared style, vertical or horizontal), and realizations of one interface alike; «boundary», «control» and «entity» classes as their robustness icons; containment lines (⊕) to nested classes; bound templates such as `Box<Holder, 20>`, also drawn as bound classes with their «bind» line |
| Object | Objects `name : Class` with a slot for every attribute of the class, inherited ones included; links with roles, navigability and aggregation, as instances of associations. They are drawn on class diagrams; an object diagram is a class diagram whose ribbon starts with Object and Link |
| Use case | Actors, use cases with extension points, system boundary, include and extend with condition, notes on lines |
| Sequence | Lifelines (one whose type is an actor drawn as a stick figure, one whose type is a «boundary», «control» or «entity» class as its icon if wanted), synchronous, asynchronous, reply, create (the new lifeline with a bar for its constructor), destroy, self, found and lost messages (one click on the lifeline; drag the dot to change length and side; lost ones start as replies), activation bars (a caller's lasts as long as its call), message numbers, combined fragments (alt, opt, loop, par, …) with operands and guards, interaction uses, state invariants (a longer condition wraps, the box grows with it), terminations (the × that ends a lifeline), duration constraints (`{d..3*d}`, dragged from one message to another) and time constraints (`{t..t+3}`, one click on a message), whose labels can be dragged away from their line |
| Activity | Actions, call behavior actions (calling another activity), send signal, accept event and accept time event actions, initial and final nodes, decision, merge, fork and join, object nodes (also in a state, `Order [filled]`, with ordering, upper bound, stream, effect and control), input and output pins on the border of their action (also control and exception pins), activity parameter nodes on the frame, connectors, flows with guards, partitions (also nested), put in another order by dragging a lane past its neighbor |
| State machine | States with stereotypes, entry, do, exit and internal transitions, composite states, orthogonal states with regions one below the other or side by side, final states, initial, choice, junction, fork, join and history pseudostates, submachine states standing for another state machine (`include / Machine`), entry and exit points on the border of a state or the frame, stub states in submachine states, transitions labeled `trigger [guard] / effect`, typed in one go. A state dragged into another state or region becomes part of it, and that state grows around it |
| Component and deployment | Components, artifacts and nodes with their icons, objects and instances, deployments |
| Composite structure | The inside of a class or component: parts `name : Type [m]` drawn in it, ports on the border of the class and of typed parts, connectors between parts and ports, realizations and dependencies from ports to interfaces, which can be drawn as a circle or, when required, as a socket. A part dragged over its class's border takes the border along, and ports stay on their border when it moves or changes size |
| Entity-relationship | Chen, IE (crow's feet) or IDEF1X, switched per diagram, which converts it and keeps the entities in place. IE and IDEF1X: tables with the primary key above a divider and the other columns below, foreign key columns marked `(FK)`, types and lengths optional, logical or physical names; identifying, non-identifying and many-to-many lines from parent to child that copy the parent's key into the child, cardinalities as crow's feet or IDEF1X dots, subtypes with their symbol and discriminator. Chen notation: entities (also weak and associative), attributes with keys and partial keys, derived, multivalued and composite attributes, relationships (binary, n-ary, identifying, with attributes) and IS-A (total, disjoint or overlapping); one line tool that makes what its ends call for; `[min,max]` cardinalities on the lines, the maximum a number or a letter for many (`[0,n]`, `[0,m]`, `[1,q]`), read look-across or, switched per diagram, as `(min,max)` at the entity or as Chen's ratios (`1 : n`), set from the context menu or edited in place, total participation as a double line; database properties of entities, attributes and relationships (physical name, type, length, not null, default, unique, numbered by the database, `ON DELETE`/`ON UPDATE`). Arranged automatically like the UML diagrams; Astah's ER diagrams are imported from and exported to `.asta` |
| Requirement (SysML) | Requirements with their identifier and text (`Id = …`, `text = …`, broken into lines to the box's width as in Astah and edited in place or in the properties panel), test cases, packages and notes, in a `req` frame; containment (a circled plus at the container, which also nests the requirement in the model), «deriveReqt», «copy», «satisfy», «verify», «refine» and «trace», each allowed only between what SysML allows: «verify» from a test case, «satisfy» and «refine» from classes, use cases and other model elements dragged onto the diagram from the model tree. Imported from and exported to `.asta` |
| Flowchart | Process, predefined process, manual operation, preparation, decision, data, stored data, document, manual input, display, card, internal and sequential storage, disk, database, server and computer, loop start and end, connectors on and off the page, start, end, swimlanes and notes, connected by flows with guards. A symbol keeps its width and breaks its name into lines as in Astah. Imported from `.asta`; exported as an activity diagram with the same symbols, as Astah's API cannot mark a diagram as a flowchart |
| Communication | Lifelines as boxes (or their robustness icons), links between them and numbered messages as small arrows beside the link they travel along: synchronous, asynchronous and replies, also from a lifeline to itself; a message sent while another is handled is numbered below it (`2.1`). Drawing a message draws its link if there is none. Imported from `.asta`; Astah's API cannot draw them, so the export reports them as dropped |
| Requirement table (SysML) | The requirements of a package, its subpackages too if wanted, in rows of ID, name and text, the text broken into lines. The rows follow the model: a new requirement shows up, a deleted one goes away. Columns, order (as in the model, nested requirements below their parent, or by ID, name or text) and how many levels of nesting are listed are set per table. A click on a row selects the requirement, whose ID, name and text are edited in place or in the properties panel. Imported from `.asta`; Astah's API cannot make them, so the export reports them as dropped |
| Block definition (SysML) | Blocks, constraint blocks with their equations and parameters, value types, enumerations, interfaces and packages in a `bdd` frame; composition, association, generalization, realization and dependency. Exported to `.asta` as a class diagram |
| Internal block (SysML) | The inside of a block, whose border is the `ibd` frame when the diagram belongs to it: parts, value properties, ports, connectors and binding connectors, placed as on composite structure diagrams. Exported to `.asta` as a composite structure diagram |
| Use case, sequence, state machine, activity (SysML) | UML's diagrams in a frame with SysML's header, such as `act [activity] Ride [Overview]`, also switched on and off for an existing diagram in the properties panel. Activities add control operators, «allocate» partitions, «continuous» and «discrete» flows, rates of flows and object nodes, probabilities of flows, and show «noBuffer», «overwrite» and «optional» on object nodes. Exported to `.asta` as UML's, rates and probabilities reported as dropped |
| Parametric (SysML) | The equations of a block in a `par` frame: constraint properties as rounded boxes showing the equations of their constraint block, its parameters on their border, and «equal» binding connectors to the block's values. Exported to `.asta` as a composite structure diagram |
| CRUD matrix | Use cases, data flow processes and actions in rows against ER entities, classes and data stores in columns, with what each function creates, reads, updates or deletes. Diagrams or single elements dragged from the model tree onto the matrix become its rows or columns, grouped under their diagram; the group rows and columns and the totals sum up their cells. A cell's letters are typed in place and belong to the model, so every matrix showing the pair shows them. Imported from `.asta`; Astah's API cannot make them, so the export reports them as dropped |
| Mind map | A central topic with main topics to its left and right, subtopics, floating topics, dashed links between topics and clouds around a branch, laid out automatically with a color per branch. Insert adds a subtopic, Enter a topic after the selected one, Space folds it; a topic dragged onto another moves there. Topics are drawings, not model elements. Imported from `.asta` with Astah's layout and exported to it; Astah names a mind map after its central topic, and folding and notes on mind maps are reported as dropped |
| Traceability map | What one element depends on, left of it, and what depends on it, right of it, followed through dependencies, realizations, requirement relations, generalizations, includes, extends and navigable associations as deep as the map goes, laid out like a mind map. The map stores only where it starts and its settings; its topics follow the model by themselves. An element dragged from the model tree onto the map becomes its start. Imported from `.asta`; the export reports them as dropped |
| Timing diagram | The states of an interaction's lifelines along a time axis: one lane per lifeline with its states top to bottom and the line through the state it is in at each tick, stepping or sloping to the next, messages between the lanes at points in time, duration constraints between two times and time constraints at one. Ticks have labels of their own (numbers, names or nothing) and an optional unit. A double-click on a state row sets that state from the tick there on (with Shift, the line moves gradually to the next change); a right-click on a lane offers its states and inserting or removing ticks; messages are dragged from lane to lane. Imported from `.asta`, where lifeline names stand upright (UmlCraft writes them across); Astah's API only reads timing diagrams, so the export reports them as dropped |
| Data flow | Processes (numbered, referring to the diagram that details them), external entities, data stores and anchors, connected by data flows named after their data, one way or both. DeMarco (circles) or Gane/Sarson (rounded boxes with number and operation, entities as two boxes, stores open on the right), switched per diagram. External entities and data stores belong to the package and can be shown on several diagrams, also twice on one, marked as a copy. Imported from `.asta`; Astah's API cannot make them, so the export reports them as dropped |

Diagrams imported from `.asta` files keep their layout, sizes and colors. The properties panel
sets per class box what it shows of its members (stereotypes, visibility, types, initial
values, parameters and their directions, the members of chosen visibilities), per box or
line the color of its name and of the line, and per box its fill, e.g. to set off what a
diagram showed before from what is new. Files and exports keep the colors as chosen; the dark
theme draws a dark counterpart of each, of the same hue and as far from the default.

## Files

- **Open `.asta` files** (File › Import .asta project, or simply open the file): Astah project
  files with the model, all UML diagram kinds above, ER, requirement, communication and data flow diagrams, requirement tables, CRUD matrices, mind maps, traceability maps, timing diagrams and flowcharts, positions, sizes, waypoints, line styles, notes,
  free texts and lines, and colors. Anything UmlCraft cannot represent yet is skipped and reported.
- **Open StarUML's `.mdj` files** (File › Import › StarUML project (.mdj), or simply open the
  file): the model with packages, classes, interfaces, enumerations, data types, actors, use
  cases, components, nodes, artifacts and objects, their members, relationships, constraints
  and tags, and class, package, object, use case, component and deployment diagrams with
  positions, sizes, waypoints, line styles, notes and colors. Labels on lines are placed anew.
  Sequence, state machine, activity and StarUML's other diagram kinds are skipped and
  reported.
- **Import Mermaid** (File › Import › Mermaid file or Mermaid from the clipboard): class,
  state, sequence, ER and requirement diagrams, flowcharts and mind maps from Mermaid code, as AI
  assistants and wikis write it, into the open project and laid out by UmlCraft. A Markdown
  file brings each of its Mermaid blocks. Styling, subgraphs, namespaces and concurrent
  regions are left out and listed.
- **Export to `.asta`** (File › Export › .asta project …): writes `.asta` files through the
  official API of an installed Astah; without one the menu item explains what is missing. What
  the API cannot express is reported. See
  [docs/architecture.md](docs/architecture.md#asta-export).
- **Images** (File › Export › Diagram as SVG … / Diagram as PNG …): the open diagram. SVG keeps
  real text; PNG is rasterized at twice the canvas size. Edit › Clipboard › Copy as image
  (Ctrl+Shift+C) puts both on the clipboard: Word and PowerPoint paste the SVG as a vector
  image, other programs the PNG.
- **Blank template** (File › Export › Sequence diagram as blank template): only the lifelines
  of the open sequence diagram and its frame, as SVG, PNG or PDF, to complete by hand on a
  worksheet or in an exam. The heads stay where they are in the diagram; the length of the lines
  can be set, and the frame's bottom edge follows.
- **PDF** (File › Export › Diagram as PDF … / All diagrams as PDF …): the open diagram, or
  every diagram and structogram of the project one per page in the order of the model tree,
  with real text (fonts embedded as subsets) and vector lines. Pages are A4, Letter in the US
  and Canada, turned to the drawing's shape; a larger drawing is scaled down to fit.
- **Structograms** (Edit › New diagram › Structogram, Import › Structogram (.nsd) …, Export ›
  Structogram as .nsd …, and the source import): Nassi-Shneiderman diagrams as
  [Structorizer](https://structorizer.fisch.lu) draws them are part of the project and saved in
  the `.ucraft` file with the UML diagrams. They open in the main window like a diagram, drawn
  line for line as Structorizer draws them (syntax highlighting off), and export as SVG or PNG.
  They are edited as in Structorizer, from the ribbon's Structogram tab: insert elements before
  or after the selection, edit text and comment in the properties panel, cut, copy, paste,
  drag, colour, disable and delete them, add and remove branches; undo and redo share one
  history with the diagrams. Structorizer's `.nsd` files (3.32-35) are imported and exported
  with their content and changed parser keywords; opening one starts a new project with it.
  Methods of Java, C#, Python or C++ files become structograms without types, with
  assignments as `x := 42 + a`, conditions as `a > 0?` and returns as `return x`; what has no
  place in a structogram (`continue`, labels …) is listed. New structograms and imported
  methods use the keywords of a language (German `solange ?`, `für i := 1 bis n`, `gib x`;
  French `tant que ?`, `pour i <- 1 à n`, `renvoyer x`; or Structorizer's English ones), as
  chosen in the settings; by default as the user interface.
- **SQL dumps as ER diagrams** (File › Import SQL dump as ER diagram …): dumps of MySQL,
  MariaDB, PostgreSQL and SQLite (`mysqldump`, `mariadb-dump`, `pg_dump` in plain format,
  `sqlite3 FILE .dump` or `.schema`) become laid
  out ER diagrams in the open project, each in a package named after the database: tables
  become entities, junction tables relationships, foreign keys relationships with their
  cardinalities, with all attributes, keys only or none, in Chen, IE or IDEF1X notation;
  foreign key columns are kept as columns of their tables, as are `CHECK` conditions,
  indexes, domains and enumerated types, counted columns (`AUTO_INCREMENT`, identity,
  `serial`), virtual generated columns and the `ON DELETE`/`ON UPDATE` of foreign keys. Tables without a primary key and statements that
  could not be read are listed.
- **ER diagrams as SQL** (File › Export › ER diagram as SQL …): `CREATE TABLE` statements
  for MySQL/MariaDB, PostgreSQL or SQLite with primary keys, types, defaults, `CHECK`s, comments,
  indexes and foreign keys with their actions, counted and generated columns, domains and
  enumerated types; many-to-many relationships become
  tables of their own, subtypes take the key of their supertype. A diagram imported from a
  dump gives the same model when its SQL is imported again, also in another dialect, whose
  types it translates.

## Importing source code

File › Import imports source code (Source code › Java, C#, C++ or Python, each with Files …
or Folder …). After reading the files it lists their methods: those ticked get a
structogram under their class, linked to the operation (none are ticked at first; with none,
only the classes are imported). Importing again renews the structograms it made, deletes those
no longer ticked or whose method is gone, and keeps those edited by hand.

The Java import reads declarations from `.java` sources
into the open project: packages, classes, interfaces, enumerations,
records and annotation types with attributes, operations, template parameters, supertypes and
Javadoc. Library types become placeholders at their package path (`java › util › List`), and
fields typed by a model type become associations (`*`, `{ordered}`, `{unique}`, a qualifier for
map keys). Method bodies are skipped, files with syntax errors are reported, and importing again
updates the model instead of duplicating it. The whole import is one undo step; a project of
6,300 files takes about ten seconds.

The C# import does the same for `.cs` sources: namespaces,
classes, interfaces, structs, enumerations and records with fields, methods, constructors,
operators, template parameters with their `where` bounds, base classes and interfaces, and
`///` documentation. Auto-properties become attributes, properties with bodies and indexers
become accessor operations as .NET names them (`get_Count`, `set_Count`), and partial classes
become one class. Library types become placeholders at their namespace path
(`System › Collections › Generic › List`), and `Order?` becomes an association end `0..1`. Of
`#if` … `#else`, only the first branch is read.

The C++ import reads headers and sources (`.h`, `.hpp`,
`.cpp`, `.cc` …): namespaces, classes, structs, unions and enumerations with fields, member
functions, constructors, destructors, operators, template parameters, base classes, and `///`,
`//!` and `/** */` documentation. Pure virtual functions are abstract, `const` ones queries;
members defined outside their class (`void Order::ship() {}`) join the class, filling in
parameter names and documentation the header leaves out, and typedefs and `using` aliases are
replaced by what they stand for. Standard containers and smart pointers make associations
(`std::vector<Line>` `*`, `std::unique_ptr<T>` `1`, a raw pointer `0..1`). Of `#if`/`#ifdef`
… `#else`, only the first branch is read; macros are not expanded, so files that use them in
declarations (`class API Order`) are reported and left out.

The Python import reads `.py` and `.pyi` files:
every file is a module in the package of its folders (those with an `__init__.py`), with its
classes, their annotated attributes and the attributes `__init__` assigns to `self`, methods
without `self`, docstrings, and template parameters from `Generic[T]` or `class Box[T]:`.
`Protocol` classes become interfaces, `Enum` classes enumerations, `ABC` classes abstract;
`@staticmethod`, `@classmethod`, `@abstractmethod` and `@final` set their flags, and all
decorators are kept as a tagged value. What has no annotation gets no type and no association;
`list[Line]`, `dict[str, Line]`, `Optional[Line]` and `Line | None` make associations. Names
resolve through imports, relative imports and what a package's `__init__.py` imports; the
whole CPython standard library imports in one go.

## Editing

The window has its own title bar with Save, Undo, Redo, the ribbon's tabs, the search, About
and Settings, and below it the ribbon. File, the first tab, opens a page of its own over the
window: project
information, new, open (with the recently used projects), save, save as, import, export,
settings, about and exit; Back or Escape closes it. All importing and exporting is there,
the source import too. The other tabs are Edit (clipboard with copy as image, delete, align,
line style, layout), View (zoom, hand, panels, theme, language, interface size from 80 to
200 percent) and, last, the open diagram's kind (its tools; for a structogram its elements and
the `.nsd` export). Below the ribbon, model tree, diagram and properties sit side by side as
panels of their own; the inner edges of tree and properties can be dragged to resize them, and
two buttons in the title bar hide them and show them again (Ctrl+B, Ctrl+Shift+B). A double
click on a ribbon tab folds the ribbon to its tabs; in a narrow window its buttons show icons
only. Errors and notices
show as toasts at the bottom right. A new project starts empty, without a diagram.

Ctrl+P, or the search field in the title bar, finds any element or diagram by
name (letters in order are enough, `cstm` finds `Customer`) and goes there: a diagram opens,
an element is selected on the open diagram or the first one showing it and scrolled into
view. Ctrl+Shift+P does the same for commands: every button and menu item of the ribbon and
of the File page, with its shortcut beside it.

Edit › Check › Check model (Ctrl+Shift+M) lists below the diagram what is wrong with the
model or worth a look, and keeps the list up to date while you edit; a click on a finding
goes to its element. Errors: two elements of the same name in one package or class, an
operation declared twice, an abstract operation in a class that is not abstract, a class that
does not implement an operation of its interface or an abstract one it inherits. Warnings: an
element without a name, a type written as text although the class exists in the model, an
activity or state machine without a start, nodes and states no flow or transition reaches,
flows out of a decision without a guard. Hints: attributes and parameters without a type,
enumerations without literals, actors and use cases without relationships, classes on no
diagram, class names starting with a lowercase letter. The buttons in the list's header hide
errors, warnings or hints.

The wheel scrolls the diagram, Ctrl+wheel and two fingers on a touchpad zoom, and the middle
or the right button held down pans it; the right button released without moving opens the
context menu. With the hand, beside the zoom at the bottom, the left button pans too, until
the arrow next to it, a tool or Escape goes back to selecting.

Inline editing by double-click with a parser for `+ name : Type [0..*] = init` and
`+ op(p : T) : R`; a properties panel for everything else. A new box opens its name for typing
as soon as it is placed. A double click below the members of
a compartment, Add attribute/operation/literal in the context menu, or the buttons beside the
box under the mouse open an empty row for a new member, and Enter opens the next one. An arrow
handle beside classes, actors, use cases and objects, and beside lifelines and activation bars,
draws a line or message when dragged onto another element; a menu offers the kinds that fit.
A right click on a member selects it, offers its type (the basic types the model already uses, then its classes), moves it up or down (Alt+Up, Alt+Down, in the model tree too) and deletes just that member;
the properties panel splits an attribute into name, type, multiplicity and initial value. Role
names (`# buyer {ordered}`) and multiplicities are edited by double-click on their label or
near the end of the association. Change kind in a relationship's context menu
turns an association, generalization, realization or dependency into another of these, the
line's source becoming the specific end or the client. A selected lifeline's end can be dragged
to make it longer, and an extend's context menu adds an extension point to the extended use
case. Undo and redo for every change, copy,
cut and paste (as a copy or as the same elements), rubber-band and multiple selection, alignment,
front and back (Ctrl+Shift+] / Ctrl+] / Ctrl+[ / Ctrl+Shift+[), waypoints, zoom to fit, drag
and drop within the model tree and from the tree onto the canvas. A package's Show contents on
diagram puts its classes on the open diagram, arranged; a class just drawn and named like an
existing one shows that one.
The model tree lists the contents of packages sorted: packages, diagrams, then elements by
kind and name. A new diagram goes into the package selected or right-clicked in the tree,
else into the model itself; packages are made only on purpose. A package's context menu offers
the diagrams in groups and new elements in a menu of their own. Del deletes the element
selected in the tree from the model, a package with all it holds; Undo brings it back.
Automatic layout: new lines are routed around the nodes at right angles and follow when their
nodes move, until their route is edited by hand (on use case and composite structure diagrams they start straight);
Route lines (Ctrl+Shift+R) does that for the selected lines or the whole diagram. Arrange automatically (Ctrl+Shift+L) lays out every
diagram but sequence and composite structure diagrams in layers, top to bottom or left to right: generals above
their specifics (on class, object, component and deployment diagrams associations pull their
classes close instead of stacking them, data types and enumerations go next to the classes
whose attributes they type, and the ends of almost straight lines are put in line, whichever
of these layouts scores best), activities along their flows with partitions kept as columns, state
machines along their transitions with each region on its own, actors beside the system
boundary; with a selection only that, pushing other nodes aside. Tidy up (Ctrl+Shift+T, next
to it on the ribbon and in the context menu) keeps the layout the user made and corrects it:
nodes on the 10 px grid, what is almost lined up in rows and columns lined up, lines that are
almost straight made straight, almost equal gaps made equal and overlaps removed with the
least movement, then the right-angled lines routed again; for the selection or the whole
diagram, on every kind but sequence and timing diagrams.
Free texts and lines on every diagram (Text and Line tools): texts edited in place, lines
dashed or with arrowheads, their ends dragged one by one. SVG pictures dragged onto a diagram
or inserted with Edit › Picture. Light, dark or system theme, German,
English and French. Members show their visibility right before the name (`- name`); UmlCraft's
visibility column lines up all names of a compartment instead. Per class box, the properties
panel hides its attributes or operations, those of a visibility or single ones (they stay in
the model), stereotypes, the members' visibility, attribute types,
initial values, parameters, parameter types or return types. Abstract classes show
`{abstract}` below their italic name, or «abstract» above it; read-only attributes can end in
`{readOnly}`. Stereotypes and keywords read `<<include>>` or, in UML's guillemets, `«include»`.
Theme, language, the column, how abstract classes are marked, `{readOnly}`, the guillemets and
the keywords of structograms are chosen in the settings (the gear in the title bar, or Ctrl+,).

## AI assistants (MCP)

`umlcraft-cli`, installed next to UmlCraft, is an MCP server: AI clients such as Claude Code,
Claude Desktop or Cursor use it to read and draw UML models. Register it once with the clients
installed:

```bash
umlcraft-cli mcp setup
```

It may open and save projects and images in the Documents folder;
`--automation-write-root DIR` names other folders to read and write instead,
`--automation-read-root DIR` folders it may only read (each more than once, as in the
storytold Craft apps), `--dry-run` shows the changes first. A relative path is taken from
the first write folder. Without any folder the server still edits the open project but
opens, saves and exports no file. On macOS the
program is `/Applications/UmlCraft.app/Contents/MacOS/umlcraft-cli`.

While UmlCraft runs, the assistant works in the open project: every change shows up at once,
named "AI: …" in the undo history, and Ctrl+Z takes it back. Without the app it works on a
project of its own, which it can save. It creates diagrams, elements, lines and members,
renames, moves and deletes, gives lines their route by hand, moves, stretches and joins
activation bars, writes notes, adds extension points to use cases and gives an «extend» its
condition and extension points, gives lifelines a class or actor as their type (an actor's
lifeline is a stick figure), joins two associations with a constraint such as `{xor}`, puts
messages into fragments with their operands, turns Mermaid code into diagrams, writes and
rewrites structograms, arranges diagrams, renders them as images to look at, and exports PNG,
SVG and PDF (several diagrams in one file, a page each; a sequence diagram also as a blank
template of its lifelines). Several changes can make one undo step. The server speaks MCP 2026-07-28 as well as
the earlier versions, and brings a skill, `uml-modeling`, which clients that know skills over
MCP (Claude Code) load when a task needs it: which diagram suits which question and how to
build each kind with the tools. While the app runs, it can also take a
screenshot of the UmlCraft window (on Windows), also when other windows cover it or it is
minimized; it sizes the window and can move it beyond the screens, where it keeps drawing but
nobody sees it, sets theme, language, zoom and selection (in a structogram an element by its
path, which the properties panel then edits), and opens the sample project, so
that screenshots need no one at the screen. The app accepts connections from this computer only, with a token only the user
can read. The Flatpak, Snap and AppImage packages contain no `umlcraft-cli`; a server from the
Linux tarball, `.deb`, `.rpm` or Arch package reaches the Flatpak app (it shares the network and
`$XDG_RUNTIME_DIR/umlcraft` for that).

`umlcraft-cli export` writes diagrams as images without an AI client, e.g. in a build script,
the same files the MCP server exports:

```bash
umlcraft-cli export project.ucraft --diagram "Class diagram" --out class.svg
umlcraft-cli export project.ucraft --all --out-dir images --format png
umlcraft-cli export project.ucraft --all --out diagrams.pdf --page a4
```

`--diagram` takes a diagram's name or id (a structogram's title too, which may also go to
`.nsd`); `--all` writes one file per diagram and structogram, named after it, or with
`--out` a `.pdf` one page each. `--page` (`fit`, `a4`, `a3`, `letter`) sets the PDF's paper. Diagrams are
drawn with the app's settings (column, guillemets, …), as by the MCP server.

`umlcraft-cli check project.ucraft` runs the model check and prints a finding a line; it
fails when the model has errors, so a build or a teacher's script can stop there:

```text
error: Shop: class `order` does not implement operation `pay` of `Payable` [unimplemented-operation]
hint: Shop: class `order` starts with a lowercase letter [lowercase-name]
```

`--severity error|warning` leaves out less severe findings, `--json` prints the reply of the
MCP tool `check_model`.

## Not yet supported

- Composite structure diagrams in the `.asta` export: Astah places port names itself; the
  diagram frame, lines between two interfaces and untyped parts of components are left out
- More than two regions per state in the `.asta` export, because the API divides a state only
  once
- Entry and exit points and stub states in the `.asta` export, because the API cannot create
  them (they are imported); a submachine state whose state machine has no diagram is exported
  as a plain state
- Duration and time constraints in the `.asta` export, because the API cannot create them
  (they are imported)
- Constraints between two associations (`{xor}`) in the `.asta` export
- In activity diagrams: value pins (Astah has none), expansion and interruptible
  regions, exception handlers, and signals as model elements of their own (a send signal or
  accept event action names its signal); pins not shown on a diagram are left out of the
  `.asta` export
- Of ER models, the domains (their
  datatype is kept), entity types and indexes
- On SysML's activity diagrams: interruptible regions, parameter sets and allocation as a
  relationship
- On SysML's block diagrams: item flows, flow properties and the direction of ports, units of
  value types as a property of their own, separate compartments for parts, references and
  values, and the `.asta` import of these diagrams from Astah SysML
- ER diagrams in Chen notation are exported to `.asta` in IE notation, as Astah has no Chen;
  relationships of more than two entities or with attributes of their own, `UNIQUE` and
  disjoint or overlapping subtypes are left out of the export
- Component and deployment diagrams are exported to `.asta` as class diagrams, because the API
  has no editors for them
- Containment lines in the `.asta` export, which the API cannot draw (they are imported)
- Generalizations sharing one triangle in the `.asta` export, because the API cannot set the
  shared style (they are imported); each line keeps its course over the common line
- Realizations sharing one triangle in the `.asta` export, because Astah has no shared style
  for realizations; each line keeps its course over the common line
- Constraints of a class itself are kept but not drawn, as in Astah
- Places of constraint labels on lines in the `.asta` export where they moved apart or sit on
  another line than an association, because Astah moves a line's constraint labels together and
  takes their place only on associations (they are imported)
- In the Python import: attributes assigned outside `__init__`, `@property` as an attribute,
  functions and variables outside classes (functions get structograms, but no element of the
  model)
- In the C# import: modifiers such as `virtual`, `override` or `async` as tagged values,
  attributes, events and delegates
- In the C++ import: `virtual`, `override`, `inline` and the access of base classes as tagged
  values, macros, and functions and variables outside classes (functions get structograms,
  but no element of the model)
- Code generation

## Privacy

UmlCraft works offline and sends nothing anywhere, with one exception that you choose: the
check for new versions.

- **When:** at its first start UmlCraft asks whether it may look for new versions. Only if you
  agree does it ask GitHub, at start and at most once a day. You can change your answer in
  Settings › Updates. The button "Check for updates" in About UmlCraft asks once, whenever you
  click it. UmlCraft downloads a new version only when you click "Update" in the title bar or
  "Install now" in About UmlCraft.
- **What is sent:** a request to `api.github.com` for the latest release of UmlCraft. Like any
  connection, it shows GitHub your IP address and the time. The request names UmlCraft and its
  version (`User-Agent: UmlCraft/<version>`). Nothing about you, your computer or your projects is
  sent. If you download a new version, UmlCraft fetches it and the release's checksums from
  `github.com` and its download servers, with requests that likewise name only UmlCraft and its
  version. UmlCraft keeps only the date of the last check and the version found, in its settings
  file on your computer.
- **Who receives it:** GitHub, Inc. (USA), certified under the EU-US Data Privacy Framework.
  What GitHub does with the data is described in the
  [GitHub General Privacy Statement](https://docs.github.com/en/site-policy/privacy-policies/github-general-privacy-statement).
- **Why and on what basis:** to tell you about new versions, with your consent (Art. 6(1)(a)
  GDPR). You can withdraw it at any time in the settings. Requests made before stay lawful.
- **Responsible:** Ulf Haueisen, c/o Heinrich-Kleyer-Schule, Kühhornshofweg 27, 60320 Frankfurt
  am Main, Germany, <app@umlcraft.com>. This is where post about UmlCraft reaches me. The
  Heinrich-Kleyer-Schule does not provide UmlCraft and is not responsible for it. You have the
  rights of the GDPR, among them access, erasure and complaint to a supervisory authority.
  UmlCraft itself stores nothing about you that could be accessed or erased. For what GitHub
  stores, ask GitHub.

## Build and run

```bash
cargo run -p umlcraft-app
```

```bash
cargo test --workspace
```

On Windows, `pwsh -File tools\install-local.ps1` builds a release and installs it for the
current user with the installer (needs Inno Setup 7), so it starts from the Start menu.

On Debian/Ubuntu, GPUI needs some system libraries first:
`bash packaging/linux/install-build-deps.sh`. On NixOS, `nix develop` opens a shell with Rust
and those libraries.

UmlCraft builds with the latest stable Rust, which `rust-version` in `Cargo.toml` names; the
`msrv` job on CI checks it, and the flake takes that version from rust-overlay, so it does not
wait for nixpkgs.

## Releasing

1. Set the version in `Cargo.toml` (`workspace.package.version`), add the release to
   [CHANGELOG.md](CHANGELOG.md) and to the `<releases>` of
   `packaging/linux/com.umlcraft.app.metainfo.xml`, and commit.
2. Tag and push: `git tag v0.1.0 && git push origin v0.1.0`.
3. The [release workflow](.github/workflows/release.yml) checks that the tag and the metainfo
   match the version, builds the Windows `.zip` and installer for x64 and arm64 (Inno Setup 7,
   `packaging/windows/umlcraft.iss`, each tried out by installing and uninstalling it on a
   runner of its processor, `packaging/windows/try-setup.ps1`), the Linux `.tar.gz`, `.deb`,
   `.rpm` and `.AppImage` for x64 and arm64 (deb and rpm tried out with apt and dnf in a
   container), the `.pkg.tar.zst` (Arch, tried out with pacman), `.flatpak` and `.snap` for
   x64, and the macOS `.dmg`, adds the third-party license notices (`cargo about`, configured
   in `about.toml`) and creates a draft release. Each processor builds natively on a GitHub
   runner of its own; the Linux packages of one processor are all made from its one binary;
   their files are in `packaging/linux`.
4. Review the draft on GitHub, put a "What's new" section in front of its text and publish it.

Running the workflow by hand (Actions › Release › Run workflow) only builds the packages and
keeps them as workflow artifacts. The builds take their compiled dependencies from a cache of
`main`, which [release-cache.yml](.github/workflows/release-cache.yml) fills every night and by
hand (Actions › Release cache › Run workflow); a tag's run cannot keep a cache for the next
one.

## Structure

| Crate | Purpose |
| --- | --- |
| `crates/umlcraft-model` | Metamodel, diagrams/presentations, `Op`, `Document`/`Tx` (undo/redo) |
| `crates/umlcraft-format` | `.ucraft` files: JSON, stably sorted, versioned |
| `crates/umlcraft-notation` | UML notation without UI: scene, hit testing, palettes, connection rules |
| `crates/umlcraft-check` | Model check: rules a model should keep, reported as findings |
| `crates/umlcraft-asta` | Import of Astah `.asta` files; reads and writes their object graphs |
| `crates/umlcraft-mdj` | Import of StarUML `.mdj` files |
| `crates/umlcraft-mermaid` | Mermaid code read as calls of the MCP tools |
| `crates/umlcraft-pdf` | Drawings as PDF: SVG converted to PDF paths and text with subset fonts |
| `crates/umlcraft-asta-export` | Export to `.asta` through an installed Astah and its API |
| `tools/asta-export` | The Java tool behind the `.asta` export |
| `crates/umlcraft-reverse` | Source import (Java, C#, C++, Python): tree-sitter front-ends, a language-neutral IR, resolution and merging into the model |
| `tools/jdk-types` | The Java tool that writes the table of JDK types used by the Java import |
| `crates/umlcraft-nsd` | Structorizer's `.nsd` structograms: model, reading and writing, layout, drawing, SVG, editing |
| `crates/umlcraft-nsd-code` | Methods of source files as structograms (Java, C#, Python, C++; tree-sitter) |
| `tools/nsd-metrics` | The Java tool that writes the text metrics `umlcraft-nsd` lays structograms out with |
| `crates/umlcraft-erm-sql` | ER diagrams from SQL dumps of MySQL, MariaDB, PostgreSQL and SQLite, and SQL from them |
| `crates/umlcraft-mcp` | MCP server: tools on a project, the protocol, the bridge to the running app |
| `crates/umlcraft-cli` | `umlcraft-cli`: the MCP server for AI clients and its setup, image export |
| `crates/umlcraft-screenshot` | The app window as an image, for the MCP server's `screenshot` (Windows) |
| `crates/umlcraft-app` | GPUI application (`gpui-kit` 1.2) |

Details: [docs/architecture.md](docs/architecture.md). Commands and project rules for
contributors: [CONTRIBUTING.md](CONTRIBUTING.md).

## License

UmlCraft is licensed under either of

- Apache License, Version 2.0 ([LICENSE-APACHE](LICENSE-APACHE))
- MIT license ([LICENSE-MIT](LICENSE-MIT))

at your option.

Unless you explicitly state otherwise, any contribution intentionally submitted for inclusion in
UmlCraft by you, as defined in the Apache-2.0 license, shall be dual licensed as above, without any
additional terms or conditions.

UmlCraft is an independent project and is not affiliated with Change Vision, Inc., the maker of
Astah. "Astah" is a trademark of Change Vision, Inc.
