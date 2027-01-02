# Changelog

What changed from release to release. The [README](README.md) describes what UmlCraft can do
today.

## Unreleased

- **SysML block diagrams**: block definition diagrams with blocks, constraint blocks and value
  types, internal block diagrams with parts, ports and connectors, and parametric diagrams that
  bind the values of a block to the parameters of its equations. MCP clients create them as
  `block_definition`, `internal_block` and `parametric`. Projects are saved in file format 11,
  which older versions of UmlCraft refuse to open.
- **SysML use case, sequence, state machine and activity diagrams**: in a frame with SysML's
  header (`act [activity] Ride [Overview]`), which the properties panel switches on and off.
  Activities add control operators, «allocate» partitions, continuous and discrete flows, and
  rates and probabilities. Partitions and activity nodes now show SysML's stereotypes.
- **New diagram** groups the kinds of diagrams by family, UML, SysML, data and processes, and
  others, in the ribbon as in the model tree. SysML lists its nine diagrams, those it takes
  from UML too; its package diagram is a class diagram.

## 0.31.3 – 2026-12-31

- **Linux**: a further update of the D-Bus libraries closes two more security flaws
  (RUSTSEC-2026-0740 and RUSTSEC-2026-0741) through which another program on the same computer
  could cut UmlCraft off from the desktop's services, use up its memory or crash it.

## 0.31.2 – 2026-12-28

- **Linux**: an updated D-Bus library closes a security flaw (RUSTSEC-2026-0724) through which
  another program on the same computer could cut UmlCraft off from the desktop's services, such as
  file dialogs and screen readers.
- **Libraries**: the user interface library (GPUI Kit 1.2) and the other libraries are up to date.

## 0.31.1 – 2026-12-27

- **Sequence diagram as blank template** (File › Export): only the lifelines, their heads and
  dashed lines, and the frame, where they are in the diagram, as SVG, PNG or PDF, for worksheets
  and exams on which learners draw the messages themselves. The length of the lines can be set,
  and the frame's bottom edge follows. The MCP tool `export_image` takes `lifelines_only` and
  `lifeline_height` for it.
- **MCP**: `move_node` keeps the top edge of a node when `y` is left out, as it does with `x`,
  so that a lifeline can be given a new `height` alone.
- **Data types** have a tool on class diagrams and stand in the model tree's New menu, with an
  icon of their own; so far they came only from imports (#133). MCP clients draw them with the
  tool `dataType`.
- **Order of members**: attributes, operations and enumeration literals move up and down with
  Alt+Up and Alt+Down or from their context menu, on the diagram and in the model tree (#132).
- **Linux**: the close button in the title bar asks about unsaved changes, as Exit does; before,
  it closed the window and lost them (#132).

## 0.31.0 – 2026-12-23

- **French**: the texts new in 0.30.0 (model check, quick search, Mermaid and StarUML import,
  PDF export) are translated.
- **macOS**: the tooltips of the search field and the zoom name the Mac's shortcuts (⌘P, ⌘0)
  instead of Ctrl.
- **Accessibility**: the fields of the properties panel and the menu half of split ribbon
  buttons have names for screen readers.
- **Interface size**: from 80 to 200 percent, in the settings and in the ribbon's View tab.
  Texts, buttons, panels and dialogs grow with it; the diagram keeps its own zoom.
- **Model tree**: the menu of a package offers new diagrams in four groups (structure, behavior,
  data and processes, requirements and ideas) and new elements in a menu of their own, each
  with its icon, instead of one long list. Del deletes the element selected in the tree, a
  package with all it holds.
- **SQLite**: File › Import SQL dump as ER diagram … reads SQLite's SQL (`sqlite3 FILE .dump`
  or `.schema`, or a script written by hand), and ER diagrams are exported as SQL for SQLite.
  Types, conditions and defaults are translated between SQLite, MySQL/MariaDB and PostgreSQL;
  what a database has nothing for is listed. The MCP tool `export_sql` takes the dialect
  `sqlite`.
- **Hand**: beside the zoom below the diagram an arrow and a hand choose what the left button
  does: select and draw, or move the view, which helps on a touchpad. The hand is on the View
  tab too; Escape, the arrow or any tool lays it down.
- **More room for the diagram**: the model tree and the properties can be hidden, with the
  buttons in the title bar, on the View tab or with Ctrl+B and Ctrl+Shift+B, and the ribbon's
  tabs have moved up into the title bar. In a narrow window the title bar leaves out what is
  found elsewhere, and the panels get narrower instead of covering the diagram.
- **Fixed**: after a name typed on the diagram was confirmed with Enter, shortcuts and the
  first click on a tab or a button of the title bar did nothing.

## 0.30.0 – 2026-12-22

- **Model check**: Edit › Check › Check model (Ctrl+Shift+M) lists below the diagram what is
  wrong with the model: errors such as two classes of the same name in a package or a class
  that does not implement its interface, warnings such as elements without a name, types
  written as text although the class exists, states no transition reaches and decisions
  without guards, and hints such as attributes without a type or classes on no diagram. The
  list follows every change, a click goes to the element, and its header hides errors,
  warnings or hints. AI clients get the same from the MCP tool `check_model`, scripts from
  `umlcraft-cli check`, which fails when the model has errors.
- **PDF export**: File › Export › Diagram as PDF … writes the open diagram or structogram,
  All diagrams as PDF … every diagram and structogram of the project, one per page in the
  order of the model tree. Text stays text (searchable, with the fonts embedded), lines stay
  sharp at any zoom. Pages are A4, or Letter where that is the paper in use; a drawing larger
  than the page is scaled down to fit. The MCP tool `export_image` writes PDF too, of one or
  several `diagrams`, on a page that fits the drawing or on A4, A3 or Letter, and so does
  `umlcraft-cli export --format pdf` (`--all --out book.pdf` puts all diagrams into one file).
- **Linux**: PNG and PDF images keep their texts where neither Arial nor Times New Roman is
  installed; they are drawn with a similar font such as Liberation Sans or DejaVu Sans.
- **Quick search and command palette**: Ctrl+P (or the search field in the title bar) finds
  every element and diagram of the project by name and goes there: a diagram opens, an
  element is selected on a diagram that shows it and scrolled into view. Ctrl+Shift+P finds
  every command of the ribbon and the File page by name and runs it, with its shortcut shown
  beside it.
- **Mermaid import**: Mermaid code becomes diagrams in the open project, from a file
  (`.mmd`, or the Mermaid blocks of a Markdown file) or from the clipboard (File › Import):
  class diagrams with members, annotations, relations and notes, state machines with
  composite states, choices and notes, sequence diagrams with `alt`, `loop`, `opt`, `par`,
  `critical` and `break`, ER diagrams in IE notation, requirement diagrams with their ids,
  texts and SysML relations, flowcharts and mind maps. UmlCraft lays
  them out; what it does not read is listed after the import. AI clients get the same as the
  MCP tool `import_mermaid`, and `connect` takes an `operand` to put a message into a branch
  of a fragment.
- **MCP**: A substate shown with `show_element` is drawn in front of its composite state.
- **StarUML import**: StarUML projects (`.mdj`) open as new projects, from File › Import or
  by opening the file: the model and its class, package, object, use case, component and
  deployment diagrams with their layout, notes and colors. What UmlCraft cannot take over
  yet, such as sequence, state machine and activity diagrams, is listed after the import.
- **Downloads for Arm**: Windows 11 on Arm gets an installer and a `.zip` of its own
  (`windows-arm64`), Linux on arm64 a `.deb`, `.rpm`, AppImage (`aarch64`) and `.tar.gz`.
  They run natively instead of emulated; the update in the app fetches the package for the
  processor UmlCraft was built for. Arch, Flatpak and Snap stay x64 only.
- **GPUI**: UmlCraft is built on the official GPUI 0.3.0 and GPUI Component 1.0 (through
  gpui-kit 1.0).

## 0.29.1 – 2026-12-13

- **MCP**: `create_element` and `update_element` take `attribute_compartment` and
  `operation_compartment` for classes, interfaces, enumerations and data types: false leaves
  the compartment out, as the properties panel's flags do, for conventions that draw no
  empty compartments.
- **MCP and CLI**: SVG images from `export_image` and `umlcraft-cli export` are written in
  fine units like the app's export, so the letters stay evenly spaced in programs such as
  Word. The image keeps its size.

## 0.29.0 – 2026-12-12

- **State machines**: a transition label whose guard, trigger or effect holds a `/` or
  brackets (`[a/b > 1] / x = y / 2`, `after(1/2 s)`, `ev(a[1])`) keeps its trigger, guard
  and effect apart when edited, instead of splitting at the first `/` or `[`.
- **Colors, multiplicities and cardinalities** with a leading `+` (`#+f+f+f`, `+1..*`,
  `[0,+2]`) are refused like other malformed values, instead of being read as numbers.
- **Parameters**: a parameter without name and type but with a direction (`in`, `out`,
  `inout`) shows that direction in the operation (`f(in , x)`), and the operation can be
  edited in place again. Before, it read `f(, x)`, which was refused when edited.
- **MCP**: `update_element` refuses where a topic goes (parent, index, side, floating) for
  other elements on a mind map, such as comments, as it refuses folding, clouds and colors
  there, instead of ignoring them.
- **Code to structograms**: C# conversion operators are offered each under a name of its own
  (`op_Implicit_int`, `op_Explicit_decimal`), as in C++; two in one class no longer share a
  file.
- **Timing diagrams**: adding a tick to a time axis that has as many as it can have says so
  in the status bar instead of doing nothing.
- **Code to structograms**: a function declared inside a C++ function (`int helper(int);`,
  `void log();`) no longer shows as an object made there (`helper := int(int)`); it is left
  out like other declarations without a value.
- **Code to structograms**: C++ conversion operators (`operator bool()`, `explicit operator
  int()`) are offered, each under a name of its own (`op_Implicit_bool`, `op_Explicit_int`).
- **Code to structograms**: functions of a C++ class without a name no longer land in a class
  with an empty name (`shop::`). A class named by its `typedef` (`typedef struct { … }
  Point;`) is offered under that name; other unnamed classes are left out, as the class
  import leaves them out.
- **Code to structograms**: a comment in an otherwise empty block (`if (x) { /* TODO */ }`,
  an empty `catch`) is kept on an empty instruction. In Python, comments at the start of a
  block or function body are kept too.
- **Structograms**: pasting a structogram that is nested too deeply pastes nothing, instead
  of its whole file text as one instruction. Text with old Mac line ends (CR only) is pasted
  as several lines.
- **Tidy up** no longer hangs when two packages, components or other containers are drawn
  on the same bounds, or when a substate is drawn around its own state. Containers on the
  same bounds count as neighbors and are moved apart; a substate stays in its state, which
  grows around it.
- **Arrange** no longer hangs when measuring a text fails while it tries several ways of
  laying out a diagram.
- **Routed lines** no longer meet a class at the height of one of its compartment
  separators when a short Z-shaped route is made a straight line.
- **Typing is no longer lost** when a project opened in the background finishes loading:
  a name typed into the properties or on the diagram without Enter counts as a change, so
  UmlCraft asks about unsaved changes first, and nothing typed into the old project is
  written into the new one.
- **Text typed on a diagram** is kept when another diagram is shown before Enter, for
  example when an AI client opens or creates a diagram through MCP: it goes to the diagram
  it was typed on, as its own undo step.
- **Save As** no longer saves another project under the chosen name when a project was
  opened or created while the file dialog was open; nothing is saved then.
- **Properties after a language switch**: every list (sort, navigability, aggregation,
  notations, ER keys, cardinalities and actions, …) shows the new language, not only those
  of the element selected at the switch.
- **Communication diagrams**: deleting a link, or removing it from the diagram, takes the
  message arrows along it too, and undo brings both back. Before, the arrows stayed in the
  project, drawn nowhere.
- **Damaged project files** (from a merge or a hand edit) are refused with an error when
  they hold mind map topics that branch off each other, off themselves or off a missing
  topic, or message arrows, timing messages and time constraints whose link or lane is
  missing. Before, such a file opened, and drawing its mind map hung UmlCraft.
- **Pasted lines keep their look**: right-angled and curved lines, line colors and
  constraints moved by hand come back as they were copied, not as straight default lines.
  A shared generalization or realization tree stays shared where the pasted lines make a
  tree of their own; where they would make a second tree at a node that has one already,
  they are pasted as separate lines.
- **Paste as reference** draws the copied lines to elements the diagram shows already, from
  the node there; lines that are on the diagram already are not drawn twice.
- **Paste as reference** puts lifelines only on the communication and timing diagrams of
  their own interaction.
- **Pasted containers stay behind** what they hold: a package or other container pasted
  with the elements inside it is drawn behind them, whatever order they were selected in.
- **Timing diagrams**: removing a tick moves the messages and constraints after it back by
  exactly one tick. Before, a message at 2.5 went to 2 instead of 1.5 when tick 1 was
  removed. Times between the removed tick and the next one go to where the removed tick
  was, so nothing changes order.
- **Timing diagrams**: a slope set from a state the lifeline is already in starts at the
  tick it is set on, not at the earlier change to that state.
- **Timing diagrams**: inserting a tick on an axis of 1000 ticks, the most there can be,
  changes nothing. Before, the last tick was dropped and everything still moved on by one.
- **Timing diagrams**: tick names such as `inf` or `NaN` no longer get the unit after them
  as numbers do.
- **MCP**: a lifeline's `timeline` with a tick past the longest axis there can be is
  refused, also for a lifeline on no timing diagram. Before, a very large tick was stored as
  a small one.
- **MCP**: `save_file` replaces another file that exists only with `overwrite`, as the
  exports do; saving to the project's own file needs no flag.
- **MCP**: a choice given in other letters than the tool lists it, such as `"Down"` for
  `direction`, is refused with the choices there are. Before, it was ignored.
- **MCP**: `screenshot`, `set_window` and `set_view` check their arguments as the other tools
  do: a misspelt or wrong one is refused instead of doing nothing.
- **MCP**: `create_element` makes a mind map topic folded, with a cloud or in a color when
  asked, floating topics too; on other elements `folded`, `cloud` and `color` are refused.
  Before, they were ignored.
- **MCP**: a message can no longer be made the `activator` of itself or of a message that
  activates it.
- **MCP**: `render_diagram` keeps a diagram with a node very far away to its budget of
  pixels. Before, it could take gigabytes of memory and end the app.
- **MCP**: when the app was killed and another program took its port, the server gives up on
  it after 2 s instead of making every call wait for minutes.
- **MCP**: a relative path given to a server with `--allow-any-path` and no folder is taken
  from the folder the server runs in, also when the app carries out the call.
- **`umlcraft-cli mcp setup`** makes the folders it registers when they are missing, so the
  server starts. An argument that is not valid Unicode is reported as an error instead of
  ending the program.
- **Sequence diagrams**: a lifeline whose name runs over several lines is edited where it is
  drawn. Messages stay below its taller head, a termination's cross sits where its line
  ends, a destroyed lifeline's cross at the end of the destroy message's bar, and the
  diagram's frame keeps its margin below it. Before, these went by a head of one line.
- **Sequence diagrams**: the label of a found message placed right of its lifeline stays on
  one line. Before, it was broken into one word per line.
- **Sequence diagrams**: a message label exactly as wide as the free stretch of its line can
  no longer crash UmlCraft while it draws the diagram.
- **State machine diagrams**: a state with an entry or exit point on its border keeps its
  size when it is dragged. Before, it grew by a bit with every drag.
- **State machine diagrams**: a state whose regions were deleted down to one, or all, is
  divided the way chosen next time. Before, it kept the direction of its first division.
- **State machine diagrams**: a state moved into another one shown twice on the diagram is
  drawn in front of both, so neither hides it.
- **Texts with Windows line breaks** (pasted, or from imported files) in free texts, use
  case names and ER entities, attributes and relationships are as wide as with plain line
  breaks. Before, every line got a space at its end, and boxes sized to their text grew.
- **Sequence diagrams**: a click on a state invariant selects it, also where a message
  passes beneath it.
- **Timing diagrams**: a lifeline dragged from the model tree shows only on the timing
  diagrams of its own interaction, as on sequence and communication diagrams.
- **Operations typed in place**: an `out` or `inout` parameter without name and type
  (`f(out )`) keeps its direction when the operation is edited again; a default with a
  comparison (`f(a : bool = x<y, b : int)`) no longer swallows the parameters after it;
  new template parameters (`f<T, U>(a)`) are added after the existing ones, in the order
  typed.
- **Attributes typed in place**: `a : T []`, with a space before the brackets, is an array
  of `T`, as `a : T[]` is. Before, it was refused.
- **Traceability maps** show every element within their depth, each where the fewest steps
  reach it. Before, an element reached first by a longer way could hide what lies beyond
  it.
- **Traceability maps**: an element whose name runs over several lines shows its first line
  as part of the name, not as the relationship's keyword, and it can be clicked to edit
  there.
- **Communication diagrams**: messages whose activators make a cycle get sequence numbers;
  the cycle's first message in the interaction is numbered as one without an activator.
  Before, they showed no number.
- **CRUD matrices**: typing or clearing a cell sets exactly the letters typed, also where an
  imported project holds several accesses for one function and data. Before, letters of the
  others stayed in the cell.
- **`.asta` import**: a communication diagram in a package stays in that package. Before, it
  was moved to the top of the project.
- **`.asta` import**: a flow without a guard keeps brackets in its name, as in `items[]`.
  Before, they were dropped.
- **SQL import** reads `ALTER TABLE … MODIFY` and `CHANGE`, as phpMyAdmin exports them: a
  column counted by `AUTO_INCREMENT` there is counted in the diagram too, and a renamed or
  moved column keeps its keys and indexes.
- **SQL import from MySQL** matches column names without regard to case, as MySQL does: a
  key or foreign key written `KUNDE_ID` for the column `Kunde_Id` is found.
- **SQL import**: a column with `ON DELETE SET DEFAULT` keeps its default, an index created
  with `USING BTREE` before `ON` keeps its name, a table no longer takes the comment of one of
  its MySQL partitions, and keys and comments of PostgreSQL partitions (`PARTITION OF`) are
  no longer reported as statements about unknown tables.
- **SQL import from PostgreSQL** finds enumerated types and domains whose names are quoted,
  have a schema in front or are used as arrays (`public."Role"`, `ticket_status[]`, as
  pg_dump writes them for Prisma projects). The export writes these types again.
- **SQL export**: an array with a size (`numeric(8,2)[]`) keeps the size before the brackets,
  foreign keys to a `serial` key are plain integers, a condition drawn for PostgreSQL may end
  a string with a backslash, and a line break in the diagram's name stays inside the comment
  at the top.
- **C++ and C# import**: a comment that starts on an `#if`, `#else` or `#endif` line and ends
  on a later line no longer makes the file fail to import.
- **C++ import**: a parameter that is a function pointer keeps its type, as in
  `cb : void (*)(int)`, also without a name. Before, its type was the function's return type,
  so `apply(int (*)(int))` and `apply(int)` became one operation on a new import. A
  `typedef` of a function type (`typedef void Handler(int);`) stands for `void(int)`, not
  for `void`.
- **Python import**: a module docstring after a comment (a `#!` line or an encoding comment)
  is no longer counted as a statement left out.
- **Source import**: a type declared with one kind and then with another in the same import
  (`class Color;` in one header, `enum class Color` in the next) counts as created in the
  summary, not as updated.

## 0.28.3 – 2026-12-09

- **Zoom in with Ctrl and the plus key** on keyboards where plus has a key of its own
  (German and others); before, only Ctrl+= zoomed in, which is Ctrl+Shift+0 there.
- **Stereotypes** of a class, interface or enumeration stand on a row each, below the
  keyword, instead of in one row separated by commas.
- **Interfaces as circle or socket** sit 2 px further up and left: their box is 20 × 20
  instead of 24 × 24, so lines meet them where they do in imported `.asta` files.
- **Activity diagrams**: actions, call behavior actions and object nodes have a 2 px outline.
- **Sequence diagrams**: a state invariant is drawn in front of the messages and their
  labels.
- **Actors on class diagrams**: an actor of the model can be shown on a class diagram and
  associated with classes there; the `.asta` import keeps such actors.
- **`.asta` import**: free texts keep their fill color (the notes of data flow diagrams); a
  class diagram that shows only objects is opened as an object diagram, with the object
  tools; tidying an imported sequence diagram no longer reorders the model.
- **MCP**: `update_element` draws an interface as a circle (`icon`) or socket (`socket`);
  `initialize` agrees on protocol version 2025-11-25.

## 0.28.2 – 2026-12-08

- **Arch Linux**: each release carries a package for pacman
  (`UmlCraft-<version>-linux-x64.pkg.tar.zst`), and `packaging/arch/PKGBUILD` builds UmlCraft
  from a release's source for the AUR.
- **Roles and multiplicities** stay at their own end of a line again. Since 0.28.0 they
  could move along a short line to its other end or all to one side: where the usual place
  touched the room around an arrowhead, or where another line passed close by (a
  constraint's dashed line, an attribute's line in an ER diagram). Now only lines with
  labels of their own that meet the same node make them give way.
- Dependencies updated, among them serde_json 1.0.157 (RUSTSEC-2026-0649, RUSTSEC-2026-0650).

## 0.28.1 – 2026-12-06

- **Arrange after dragging**: with a single node selected that holds nothing, as it is after
  every drag, Arrange lays out the whole diagram, so a class dragged onto another no longer
  stays there. With several nodes selected the others give way to the arranged selection and
  then to each other, each no further than it must, instead of being pushed onto their
  neighbors; a class the selection lies in gives way too instead of growing around it.

## 0.28.0 – 2026-12-06

- **Tidy up** (Home › Layout, the context menu, Ctrl+Shift+T, MCP `tidy_diagram`): corrects
  the layout instead of replacing it. Nodes go onto the 10 px grid, what is almost lined up
  in rows and columns is lined up, lines that are almost straight become straight, almost
  equal gaps become equal and overlapping nodes move apart with the least movement; what
  lies left of, above or next to what stays so. Containers grow where something reaches out
  of them, nodes stay in their swimlanes, right-angled lines are routed again. For the
  selection or the whole diagram, on every kind but sequence and timing diagrams; tidying
  twice changes nothing.
- **Arrange, class-like diagrams**: on class, object, component and deployment diagrams only
  generalizations and realizations stack classes; associations, links and compositions pull
  their ends close beside each other, data types and enumerations go next to the classes
  whose attributes they type, objects of one class stand in a row, so do the subclasses of
  one class and the classes realizing one interface, lines that run almost
  straight become straight and wide empty rows and columns close up. Interfaces drawn as a
  ball stand beside what provides them, and what a package or node holds turns toward what
  it is connected to outside. Arrange tries this layout and the layered one, each also
  tidied up, and keeps the best; on the other kinds it tries the layers with and without
  tidying up. Large diagrams arrange faster.
- **Arrange, ER diagrams**: in Chen a relationship sits on the line between its two entities
  instead of in a column of its own, so the picture is no longer a long chain of columns;
  IS-A subtypes stand in a row below. In IE and IDEF1X referenced tables come before the
  tables that refer to them, a junction table between its two parents, tables line up in
  rows and columns, and lines run at right angles with the crow's feet on the facing sides.
  Arrange tries several placements (one that folds long chains, one across the direction,
  the earlier layered one) and keeps the best; arranging again gives the same picture.
- **Arrange and labels**: labels moved by hand (also in imported Astah files) go back to
  their automatic places on the lines Arrange routes anew, where the old offsets no longer
  fit the new route.
- **Lines and labels**: routed lines keep off labels placed by hand and leave room for the
  roles and multiplicities of lines routed before them; lines at one side of a node are
  spread by the width of their labels; a role or multiplicity goes to the free side of its
  line, away from other lines close by. Lines route about four times faster, avoid crossing
  lines that stay, and short jogs are straightened out; a line to an interface drawn as a
  ball is routed as a plain line.
- **Shared realizations**: the realizations of one interface can share one triangle, their
  dashed lines joining on a common line, as generalizations to one class already can
  (context menu › Shared style, MCP `update_element` `shared_style`); Arrange gives them
  the shared style as it does generalizations. An element has one shared tree, so sharing
  its realizations makes shared generalizations to it separate lines again; an interface
  drawn as a circle has none. Astah has no such style: the
  `.asta` export writes them as separate lines that keep their course.
- **Layout scores**: a score per diagram (overlaps, crossings, bends, lines through nodes,
  covered labels, straight lines, spread of line lengths, aspect ratio, area) and a report
  that compares stored, tidied and arranged layouts on a corpus of diagrams, the measure for
  the coming work on automatic layout.

## 0.27.2 – 2026-12-04

- **Editing in place**: a name or member being edited is written right where it is drawn, in
  the diagram's font and size, without a box of its own around it, so the text no longer
  shrinks or jumps when editing starts. While a new attribute, operation or ER column is
  typed, its box grows by one row downward; an existing row opens with the cursor at its end
  (#115).
- **Structograms**: every line of an alternative's condition keeps 2 px from both diagonals,
  measured at right angles to them, so a line no longer sits on a shallow diagonal over a wide
  `then` column; where moving the line is not enough, the alternative gets wider (#118).

## 0.27.1 – 2026-12-04

- **Pictures on diagrams**: an SVG file dragged onto a diagram, or chosen with Edit › New ›
  Picture, becomes a picture there, at its own size up to 300 on its longer side. It moves,
  resizes, copies and stacks like a box, and goes into the SVG and PNG export and onto the
  clipboard as an image. Projects with pictures are saved in format version 10; the `.asta`
  export leaves pictures out and says so.
- **Front and back**: Edit › Arrange › Order, the context menu and Ctrl+Shift+] / Ctrl+] /
  Ctrl+[ / Ctrl+Shift+[ bring the selected boxes to the front, one step forward past the next
  box they overlap, one step back, or to the back. An interaction use sent to the back lets
  the lifelines run over it; a sequence diagram's frame stays behind everything.
- **A package's classes on a diagram**: Show contents on diagram in the model tree's menu of
  a package (or the project) puts its classes, interfaces, enumerations and data types that
  the open diagram does not show yet below what it shows, with their relationships, and
  arranges them; they stay selected for moving and can be rearranged by hand.
- **A new class named like an existing one shows that one**: a class just drawn and still
  empty that gets the name of exactly one class (interface, enumeration, data type) of the
  project the diagram does not show yet, for instance one imported from source code, is
  replaced by that class, with its members and its relationships to what the diagram shows.
- **Return values in sequence diagrams**: a call and the reply that answers it share one
  return value. The call shows it after its name (`total() : sum`), the reply reads as the
  value, and it can be changed or deleted on either, in place (`total() : sum`) or in the
  properties panel. A call without a reply shows its own return value.
- **Messages from and to the frame**: a message drawn from a lifeline to the diagram's frame
  goes out as a lost message ending on the frame, one drawn from the frame to a lifeline comes
  in as a found message, on the side where the line was dropped. A lost reply that answers a
  found message goes back out where the found message came in.
- **Deleting an activation bar** deletes the messages that start, leave or reach it, and the
  bars the calls among them started on other lifelines, with everything on those in turn.
- **Scrolling stays on the diagram**: the mouse wheel, the touchpad and panning stop where a
  quarter of the view, or all of a smaller diagram, still shows it, so the diagram can no
  longer get lost off the screen.

## 0.27.0 – 2026-12-04

- **Requirement diagrams (SysML)**: requirements with an identifier and a text, which the box
  shows as `Id = …` and `text = …` broken into lines to its width, and test cases, in a `req`
  frame. Containment nests one requirement in another (a line with a circled plus at the
  container); «deriveReqt», «copy», «satisfy», «verify», «refine» and «trace» connect only
  what SysML allows, e.g. «verify» from a test case and «satisfy» from a class or use case
  dragged onto the diagram. Identifier and text are edited in place or in the properties
  panel. The diagrams are saved in `.ucraft` files (format version 8), imported from and
  exported to `.asta`, and drawn by the MCP server, whose `uml-modeling` skill explains them;
  the sample project has one.
- **Flowcharts**: activity diagrams drawn with the classic flowchart symbols, from process,
  decision, data, document and database to manual input, display, loop limits, off-page
  connectors and the server and computer icons, 20 in all, plus start, end, connectors and
  swimlanes. A symbol keeps its width and breaks a long name into lines, as in Astah. The
  model tree shows each step's symbol. Flowcharts are saved in `.ucraft` files (format
  version 9), imported from `.asta` and exported to it as activity diagrams with the same
  symbols (the export reports that), and drawn by the MCP server, whose `uml-modeling` skill
  explains them; the sample projects have one.
- **Communication diagrams**: lifelines as boxes or robustness icons, links between them and
  numbered messages drawn as small arrows beside their link, synchronous, asynchronous or
  replies, also from a lifeline to itself. A message sent while another one is handled is
  numbered below it (`2.1`); drawing a message draws the link if there is none yet.
  Communication diagrams are saved in `.ucraft` files (format version 9), imported from
  `.asta` (Astah's API cannot draw them, so the export leaves them out and says so) and drawn
  by the MCP server, whose `uml-modeling` skill explains them; the Velo sample has one.
- **Data flow diagrams**: processes with their number, external entities, data stores and
  anchors, connected by data flows named after the data, in DeMarco's or Gane and Sarson's
  notation, switched in the ribbon or the properties. A process names the diagram that shows
  its inside; external entities and data stores can be shown on several diagrams and twice on
  one, marked as a copy. Every flow has a process at one end. Data flow diagrams are saved in
  `.ucraft` files (format version 9), imported from `.asta` (the export leaves them out and
  says so, as Astah's API cannot make them) and drawn by the MCP server, whose `uml-modeling`
  skill explains them; both sample projects have one.
- **Requirement tables (SysML)**: the requirements of a package, and of its subpackages if
  wanted, in rows of ID, name and text. The rows follow the model by themselves; which columns
  show, the order (as in the model or by ID, name or text) and how many levels of nested
  requirements are listed are set in the properties panel. A click on a row selects the
  requirement, whose ID, name and text are edited in place. Requirement tables are saved in
  `.ucraft` files (format version 9), imported from `.asta` (the export leaves them out and
  says so, as Astah's API cannot make them) and listed by the MCP server's `get_diagram`;
  both sample projects have one.
- **CRUD matrices**: use cases, data flow processes and actions against ER entities, classes
  and data stores, with what each function creates, reads, updates or deletes. Dragging a use
  case, activity, data flow, ER or class diagram from the model tree onto the matrix adds its
  elements as a group of rows or columns; group rows and columns and the totals sum up their
  cells. The letters are typed into a cell and belong to the model, so all matrices showing
  the pair agree. CRUD matrices are saved in `.ucraft` files (format version 9), imported from
  `.asta` with their letters (the export leaves them out and says so) and built by the MCP
  server (`add_to_axes`, `cells`); both sample projects have one.
- **Mind maps**: a central topic with main topics to its left and right, subtopics, floating
  topics, dashed links between topics and clouds around a branch. The map lays itself out as
  in Astah: each branch in its own color, main topics on curved bands, deeper ones on thin
  curves; dragging a topic onto another moves it there, across the central topic switches
  its side. The Topic tool adds a subtopic to the topic clicked (a floating topic on the
  empty canvas); Insert adds a subtopic to the selected topic, Enter one after it, Space folds
  it. Mind maps are saved in `.ucraft` files (format version 9), imported from `.asta` with
  Astah's layout, branch colors, clouds and links, exported to it (folding and notes on a
  mind map are reported as dropped; Astah names the map after its central topic) and built by
  the MCP server (`topic`, `topicLink`); both sample projects have one.
- **Traceability maps**: what an element depends on, left of it, and what depends on it,
  right of it, followed through dependencies, realizations, requirement relations,
  generalizations, includes, extends and navigable associations as many steps deep as the
  map is set to (1 to 50), each element shown once, laid out like a mind map with the
  relationship above each element. The map keeps only where it starts and what it shows, so
  it follows every change to the model; the properties set its depth and sides. Traceability
  maps are saved in `.ucraft` files (format version 9), imported from `.asta` (the export
  leaves them out and says so) and built by the MCP server (`root`, `depth`); both sample
  projects have one.
- **Timing diagrams**: the states of an interaction's lifelines along a time axis, one lane
  per lifeline, with the line through the state it is in stepping or sloping from tick to
  tick, messages between the lanes at points in time, duration constraints between two times
  and time constraints at one. The ticks carry their own labels and an optional unit;
  inserting or removing a tick moves what comes after it. A double-click on a state row
  sets that state from the tick there on (Shift: gradually), the lane's context menu sets
  states and inserts or removes ticks, and the message tools drag from lane to lane, the
  duration constraint tool along a lane. A lifeline keeps its states on every timing diagram
  of its interaction. Timing diagrams are saved in `.ucraft` files
  (format version 9), imported from `.asta` with Astah's ticks, states, colors, messages and
  constraints (the export leaves them out and says so; lifeline names are written across
  instead of upwards) and built by the MCP server (`ticks`, `states`, `timeline`, `send`,
  `receive`); both sample projects have one.

## 0.26.2 – 2026-12-01

- **Signed and notarized macOS builds**: the app and the disk image carry a Developer ID
  signature and Apple's notarization ticket, so macOS opens UmlCraft without calling it damaged
  or from an unidentified developer, and no `xattr` command is needed any more.

## 0.26.1 – 2026-12-01

- **Signed Windows builds**: the installer, its uninstaller and both programs, also those in the
  portable zip, carry a code signature with a timestamp (Certum open source code signing), so
  Windows names the publisher instead of an unknown one.

## 0.26.0 – 2026-12-01

- **GPUI**: UmlCraft is built on GPUI 0.3.15 and GPUI Component 0.12 (through gpui-kit 0.12),
  with Rust 1.100.1 and the latest compatible versions of its other dependencies.

## 0.25.4 – 2026-11-28

- **Ribbon**: the groups shrink one at a time from the right, as in Office, instead of all
  together: in a narrower window a class diagram's notes lose their labels first, then its
  relationships, while its elements keep theirs. Where a group on the left had to give up its
  labels, the groups to its right take theirs back if they fit, so an activity diagram's notes
  stay labelled beside its many elements. Last, a group folds into one button named after it,
  which opens its buttons as a menu.
- **Windows zip**: it is now `UmlCraft-<version>-windows-x64-portable.zip`, with `umlcraft.exe`
  at its top instead of in a folder, as the launcher of the Craft apps expects.
- **MCP**: the server speaks MCP 2026-07-28, in which clients no longer open a session but
  name the protocol version in every request; it answers `server/discover`. Clients of the
  earlier versions work as before.
- **MCP skill**: the server brings a skill, `uml-modeling`, which clients that know skills
  over MCP (Claude Code) load when a task needs it: which diagram for which question, how to
  build each kind step by step, and more on sequence diagrams, structograms and ER diagrams.
- **MCP**: a tool argument of the wrong type, such as `"key": "primary"` where `true` is
  meant, or a value its list does not offer, is refused with a message saying what is wanted;
  before, the tool went on as if it were missing.
- **Sequence diagrams**: a fragment put around the first messages keeps below the lifelines'
  heads, the messages going down to make room for its tab and guard; it reached over the
  heads. An activation bar that starts among the messages put into a fragment and ran on
  below them now ends inside it, and what followed gets a bar of its own: the frame grew over
  the messages after it.

## 0.25.3 – 2026-11-27

- **Ribbon labels** go one step at a time when the window gets narrower: first a group's large
  buttons become small ones with their labels beside them, then the small buttons lose their
  labels, and only then does the ribbon show icons alone. A class diagram's ribbon, with its
  many tools, keeps its labels in a window about 1280 px wide.

## 0.25.2 – 2026-11-27

- **Structograms**: a line of an alternative's condition that would touch a diagonal moves
  clear of it, as happens with several lines over branches of very different widths, and a
  narrow branch column is wide enough that the diagonal passes above its `T` or `F` (#113).
- **MCP**: `move_node` with `height` on a lifeline sets how far down the lifeline runs, as
  dragging its end does, though not above its last message; its head keeps its size (#114).

## 0.25.1 – 2026-11-27

- **Ribbon labels** show whenever they fit: the ribbon measures them in the user interface's
  font instead of estimating them by their length, so French labels no longer fold the ribbon
  to icons in a window wide enough for them.

## 0.25.0 – 2026-11-27

- **French**: the user interface and the structogram keywords (`pour i <- 1 à 10 pas 2`,
  `tant que`, `jusqu'à`) are available in French, and so are the Windows installer and the
  Linux desktop entry. A counting loop keeps `<-` after its variable, because Structorizer
  recognises only that.
- **Languages** come from the files in `locales/`. A new language is a new file; the settings,
  the language menu of the View tab and the system-language detection pick it up. Structogram
  keywords are the `structogram:` section of the same file. A new text needs only German and
  English; another language shows it in English until it is translated.
- **View tab**: the language button is a menu, like the theme's: the system's language or one
  of the files.
- **Keywords**: matching folds case beyond ASCII, so capitals with accents are recognised.
- **MCP**: `keywords` in structogram JSON is a language code (`de`, `en`, `fr`). `english` and
  `german` are still accepted as input. `new_document` with `sample` also works without the
  app.
- **ER diagrams**: the rounded corners of a narrow table stay within its width.
- **Image export** writes through a temporary file, so a failed export leaves no half-written
  image.

## 0.24.2 – 2026-11-25

Fixes from a review of the whole code base.

- **Crashes**: an index condition in an ER entity with umlauts or other non-ASCII letters, a
  damaged project file, and an `enum` type with stray parentheses in a SQL export no longer
  end the program. Very large or deeply nested files are refused instead of filling the memory.
- **Paste**: relationships are drawn only between the pasted copies, never between the
  originals.
- **Properties**: a multi-line field (a note's text, constraints, an entity's indexes and
  checks) keeps what is being typed when the project changes meanwhile.
- **Opening a project again** starts the diagram fresh, without a leftover drag, open menu or
  inline editor.
- **Settings of two windows**: saving writes only what this window changed, so the other
  window's changes stay.
- **Renamed structograms** show their new name in the model tree.
- **Sequence diagrams**: dragging a create message no longer lengthens an actor-style lifeline,
  room made below keeps a message to itself on its bar, and moving an element in the model
  tree tidies the diagram.
- **Parameters**: an `out` or `inout` parameter without a name keeps its direction.
- **Chen IS-A**: an entity already in the hierarchy can no longer be made its own subtype.
- **Source import**: a C++ forward declaration in another file no longer drops a class's
  associations; Python reads `class Box[T: Comparable]` with `Comparable` as the bound of `T`,
  and a class field declared after `__init__` is no longer listed twice.
- **SQL import**: a column named `period` is kept.
- **SQL export**: backslashes in CHECK conditions are carried over correctly between MySQL and
  PostgreSQL, `CREATE SCHEMA` also covers schemas that hold only domains or enum types, a
  `numeric` without precision becomes `decimal(65,30)` in MySQL, enum type names stay within
  the name limit and apart from each other, and a text default containing "on update" is no
  longer split.
- **Code to structograms**: a `break` followed by a comment ends its `case` branch.
- **SVG and PNG images**: the image takes in all of a node's drawing (cubes, template boxes,
  double lines); ellipses and qualifier boxes use the line color, and double lines keep their
  corners close at sharp turns.
- **Astah files**: links of association classes, parts whose association is drawn elsewhere
  and notes anchored to messages are imported; the export writes through a fresh temporary
  file.
- **MCP server**: a failed `batch` keeps the redo history, a transition's `guard` wins over
  its text, and `--allow-path=DIR` and relative `--in` paths work.

## 0.24.1 – 2026-11-24

- **Details start folded in the model tree**: after opening a project or the sample, only the
  project and its packages are unfolded; a class with its members and structograms, an IS-A
  with its specializations, a relationship with its participations, a component with its
  parts and an interaction with its diagram and lifelines are folded. One folded or unfolded
  by hand stays so until another project is opened.
- **Dark theme for the panels**: the window around the panels and the title bar are a dark
  grey, the panels a lighter one, the diagram a shade between them with a grid that shows;
  the diagram no longer has the same color as the window. The line around the panels is a
  little clearer, in the light theme too.
- **Single attributes and operations hidden on a diagram**: the properties panel of a class box
  lists its attributes and operations, and one not ticked is left out of that box only; it
  stays in the model and on other diagrams. Members Astah hides one by one in `.asta` files
  are now hidden on import too, and the Astah export hides them again.
- **Wrapped members in the visibility column**: a member's continued lines start under its
  name, not under the visibility symbol, and the box keeps its width.
- **Images closer around the drawing**: SVG and PNG exports and Copy as image leave only a
  hairline of margin instead of 10, so a pasted diagram no longer stands apart from the text.
- **Borders of rhombi, triangles and filled arrowheads in SVG**: they have their own line
  width, so an image scaled for another program, such as Word, draws them as full lines
  instead of broken hairlines.

## 0.24.0 – 2026-11-23

- **Diagram in a panel of its own**: the diagram no longer lies under the ribbon, model tree
  and properties; it sits between tree and properties as a white panel with the grid. In the
  light theme the window around the panels and the title bar are a light grey, the panels an
  almost white grey with a thin line around them, without shadows.
- **Tabs above the ribbon, File as a page**: the ribbon's tabs sit above it, the open one
  underlined. File, the first tab, replaces the title bar's File menu and opens a page over
  the window with the project's information, new, open with the recently used projects,
  save, import and export; Back or Escape returns to the diagram. The ribbon's group captions
  are smaller and open no menu any more.
- **No Tools tab**: importing and exporting are only on the File page. The source import of
  Java, C#, C++ and Python moved to File › Import, each language with an icon of its own and
  the choice of files or a folder; Copy as image moved to Edit › Clipboard.
- **New structogram only with the other diagrams**: File no longer offers it, since it adds to
  the open project instead of starting a new one; Edit › New diagram › Structogram and the
  model tree's menu do.
- **Classes start folded in the model tree**: an element holding only its own parts (a class
  with its attributes and operations, an entity with its attributes, an operation with its
  parameters) is shown folded; one folded or unfolded by hand stays so.
- **Edit instead of Home, View before the diagram**: the ribbon's first tab after File is
  called Edit (Bearbeiten), View follows it, and the open diagram's tab comes last, so that
  Edit and View keep their place when a diagram opens or closes.
- **A short menu bar on macOS**: it keeps the app menu (About UmlCraft, Settings, Quit) and
  Undo, Redo, Cut, Copy, Paste and Select All; everything else is in the ribbon and on the
  File page, as on Windows and Linux.

## 0.23.1 – 2026-11-21

- **Line handle in ER diagrams**: entities, relationships, attributes and IS-A triangles show
  the handle for drawing a line when the mouse is over them, as classes do.
- **Lining up while moving**: a moved element snaps to other elements when it comes close,
  center to center and edge to edge, and dashed guides show what it lines up with. An entity
  and a relationship whose centers line up are joined by a straight line. Tools › Settings
  switches it off.
- **Folders to read and folders to write for AI assistants**: `umlcraft-cli mcp` takes
  `--automation-read-root` (folders it may only read) and `--automation-write-root` (folders
  it may read and write), as the storytold Craft apps do. `mcp setup` writes them;
  `--allow-path` still works as a folder to read and write. A relative path is taken from the
  first write folder, in the app as on the command line. A project opened from a folder that
  may only be read is not saved back there, exports no longer write through a hard link to a
  file elsewhere, and on Windows device names such as `NUL` are refused.
- **Layer check**: `cargo xtask layers` checks that the crates depend only downwards and that
  only the app knows the user interface; the tests run it too.

## 0.23.0 – 2026-11-21

- **Fill colors**: the properties panel sets a box's fill color, next to the colors of its name
  and line, e.g. to set off in grey what a diagram showed before from what is new.
- **Own colors in the dark theme**: fill, font and line colors now show in the dark theme as
  well, as a dark counterpart of the same hue that keeps texts readable. Files and exports keep
  the colors as chosen.
- **Line breaks in names**: names of boxes, lifelines and lines, and a state's activities and
  internal transitions, are drawn on as many lines as they have; boxes grow to hold them, and
  the editor on the diagram opens with several lines. The `.asta` export writes the breaks as
  spaces.
- **Chen ratios in ER diagrams**: a Chen diagram can show each cardinality as Chen's ratio
  (`1`, `n`, `m`, or a number) instead of `[min,max]`. Typing `1`, `n` or `m` sets the maximum,
  and the context menu offers them. Any letter may be the maximum of a cardinality (`[0,p]`),
  meaning many as `n` and `m` do.
- **ER cardinalities on very short lines** stay beside their line instead of running past the
  relationship.
- **Artifacts inside artifacts**: an artifact drawn inside another belongs to it, moves with it,
  and *Arrange* lays it out inside.
- **Properties of the diagram**: with nothing selected, the properties panel shows the active
  diagram's settings.
- **Command line export**: `umlcraft-cli export project.ucraft --diagram NAME --out FILE` writes
  a diagram or structogram as SVG, PNG or `.nsd`; `--all --out-dir DIR` writes each one.
- **MCP**: tools take a diagram's name as well as its id; `create_element` keeps an `x` or `y`
  given alone; `save_file` makes missing folders in an allowed folder. An MCP server outside the
  Flatpak now reaches the Flatpak app.
- UmlCraft builds with Rust 1.100 and the latest dependencies.

## 0.22.0 – 2026-11-16

- **Actors in sequence diagrams**: a lifeline whose type is an actor is drawn as a stick figure
  with `name : Actor` below it; messages, bars and fragments work on it as on any lifeline.
  Choosing an actor as the type turns the head into the figure, a switch in the properties
  turns it back into a box.
- **Constraints between associations**: a new class diagram tool joins two associations with a
  dashed line between the middles of their lines, labeled `{xor}` at first, for "either the one
  or the other, never both". The `.asta` export leaves it out.
- **MCP**: lifelines take a class or actor as `classifier`, an actor's lifeline becoming a stick
  figure; `connect` with `constraint` joins two associations.

## 0.21.9 – 2026-11-16

- **Stereotypes in guillemets**: a setting writes stereotypes and keywords as UML does,
  `«include»`, `«interface»`, `«create»`, instead of `<<include>>`, on the canvas and in exported
  images. Off by default, as in Astah.
- **Extension points inside the use case**: a use case with extension points is wide and high
  enough that "extension points" and every point stand inside its ellipse, also with a short
  name.
- **MCP: use cases and notes**: AI assistants add extension points to a use case, give an
  «extend» its condition and extension points, and write the text of a note. `get_diagram`
  lists the extension points of use cases and the text of notes.

## 0.21.8 – 2026-11-15

- **New objects fit their content**: an object placed on a diagram is as wide as its name and
  slots need, like a class, and grows when a value gets longer. One given a size by hand keeps
  it.
- **MCP: line routes**: AI assistants can give a line its waypoints, the points where it
  leaves and enters its nodes and its line style, or hand it back to the router, when they draw
  it or later; `get_diagram` tells each line's route. A recursive relationship can run around
  its entity this way.
- **MCP: activation bars**: assistants see each bar with its id, move and stretch it, and
  remove it. A bar stretched over the next bars of its lifeline takes them in, so a lifeline
  can keep one bar from its first message to its last.
- **MCP: arguments are checked**: a tool refuses an argument it does not know instead of
  ignoring it.

## 0.21.7 – 2026-11-15

- **Lines that leave a node side by side do not cross**: where two routed lines leave the same
  side of a node and cross where they part, they swap their ends. This also holds for a line
  that is rerouted after a move and a line that stays as it is. A line that runs straight
  keeps running straight.
- **No detours left behind**: a routed line that went around a node drops the detour once that
  node has moved out of its way.
- **Line ends clear of compartment separators**: a line end that slides along a class or object
  to lengthen a stretch no longer stops at the height of a compartment separator.
- **Activation bars in combined fragments**: a message drawn below a fragment starts a bar of
  its own instead of going on with a bar inside the fragment and pulling the fragment down
  around itself. In an `alt`, a reply in one case no longer ends the bar for the other case,
  so a lifeline that answers in both cases keeps one bar.
- **ER attributes clear of other lines**: Arrange puts an attribute where its line to its owner
  crosses no other line.
- **Cardinalities where lines meet close together**: a cardinality may go further along its
  line, to where lines that meet a node close together have run apart, instead of standing
  beyond a neighbouring line.

## 0.21.6 – 2026-11-14

- **Message names in the room between lifelines**: a message name moved off a lifeline its
  arrow crosses stands in the middle of the room beside it, clear of an activation bar on that
  lifeline too.
- **Cardinalities at lines that run apart**: a cardinality stays between its line and a line
  that leaves the same side of the node at an angle, instead of moving under the cardinality of
  a third line at the corner.
- **Roles of loops**: the role of a line that bends shortly before its node stands at the node
  for every length of the last stretch.

## 0.21.5 – 2026-11-14

- **Multiplicities and cardinalities beside their own line**: a cardinality on a short line
  between rhombus and entity stays beside that line instead of moving below the entity. Where
  two lines meet a class close together, their multiplicities go to the outer sides, not
  between the lines or beyond the other line, where they read as that line's; no label has
  another line running through it. A second line between the same rhombus and
  entity that arrives from another side, such as a loop over the top, leaves the labels of the
  first right at their line. Labels keep off the tips of a rhombus.
- **Lines clear of compartment separators**: routed lines leave and enter classes and objects
  a little above or below a compartment separator, never at its height, where they looked like
  the separator running on. Where two boxes overlap only narrowly, a straight line runs
  through the overlap instead of bending around.
- **Labels at short line ends and at corners of a node**: the role of a line that bends shortly
  before its node stands beside the stretch that meets the node, not past the bend. A line at
  another side of a node no longer moves the cardinality of a line beside the corner.
- **No hooks at line ends**: routed lines end with a clearly visible last stretch where there
  is room: the bend before a node moves away from it, so a triangle no longer sits right after
  a bend and a line with one bend no longer enters its target as a short stub.
- **Guards and message names keep off lifelines**: the guard of an operand starts right of the
  lifeline and activation bar it would run into, and a fragment an AI client wraps around a
  message leaves room for the guard above the message's name. A message name that fits between
  two lifelines stands beside the lifeline its arrow crosses, not on it. A name about as long
  as its arrow ends before the arrowhead, and a longer one stands a little higher.
- **Complete arrowheads under message names**: the background of a message name no longer
  covers a corner of the arrowhead, and the whole tab of a combined fragment is opaque, so no
  activation bar shows inside it.
- **The same look with and without the app**: a session of an AI client without the app draws
  diagrams as the app's settings say: the visibility of members in a column of its own with a
  minus as wide as the plus, «abstract» above the name, `{readOnly}`. The new tool
  `set_display` sets these, in the app as its settings, and `get_document` reports them.
- **Lifeline heads fit their names**: the head of a lifeline grows to both sides for a long
  name such as `e:EchoClientVerbindung`, as a class box grows for its contents; it keeps at
  least its usual width.
- **Lifelines end together**: a message drawn below the end of the lifelines lengthens all of
  them to the same height, not only the two it connects.
- **Readable message names**: message names, return values and the labels of combined
  fragments stand on the background, so that lifelines and activation bars passing beneath no
  longer run through them.
- **Signals**: an asynchronous message named without parentheses, such as `START`, shows none,
  and the next one may follow closely at the height it was drawn at; the bars of the ones
  before end in time. AI clients turn the parentheses of any message off with
  `"arguments": null`.
- **Replies below fragments**: a reply an AI client draws without a height goes below a
  fragment that the bar it ends only reaches into, instead of into it.
- **Roles keep their distance**: a long role at the end of a short line keeps a gap to the class
  it names instead of touching it, and two roles or multiplicities at one class no longer stand
  side by side without a gap. Roles and cardinalities of ER lines keep off the rhombus and the
  entity when these are moved close together.
- **No bend right before an arrowhead**: routed lines no longer bend just before the arrowhead,
  triangle or diamond at their end, where the bend ran into it.

## 0.21.3 – 2026-11-14

- **`ja` and `nein` in German structograms**: an alternative in a structogram with German
  keywords labels its branches `ja` and `nein`, as German schoolbooks do, instead of
  Structorizer's `T` and `F`. Structograms with English keywords keep `T` and `F`. The branch
  columns are wide enough that the diagonals of the head pass above the longer labels, also over
  an empty `nein` branch.
- **Recursive relationships follow their nodes**: when the relationship or the entity of a
  recursive relationship is moved or resized, its two lines keep running apart beside the
  straight way between them instead of bending back to where they were drawn.
- **Aligned states behave as dragged ones**: a state aligned into another one makes it grow
  around it, and lines that now cross a state's border lose their bends. A state an AI client
  resizes lets go of the substates that no longer lie in it, as in the app.
- **Room for transition labels**: arranging a state machine diagram leaves enough room between
  the states for the labels of their transitions, a guard on its own line included, so that no
  label lies on a state or on another line. The label of an initial transition starts after
  the dot. A state whose side more labelled lines reach than it has room for grows taller, and
  routed transitions that leave or enter a node side by side keep as far apart as their labels
  need.
- **Names stay with their lines**: a line's name no longer moves to a spot closer to another
  line than to its own, where it read as the other line's.
- **Regions for AI clients**: `update_element` divides a state into regions
  (`"regions": 2`, with `"side_by_side": true` next to each other), and `get_diagram` lists
  each region with its bounds, so that substates can be created in one.
- **Simple states**: a state machine diagram with simple states (a checkbox in the diagram's
  properties; `simple_states` on `create_diagram` or `update_element`) draws a state without
  activities, internal transitions or substates as its name alone, centered, without the line
  below it.
- **Lines spread apart around nodes**: where routed lines that run side by side are spread
  apart, a line no longer joins lines it only meets at a bend of its own, and each line keeps
  clear of the nodes it passes and its ends stay on their sides, so that a line no longer runs
  through a state that lies between its ends and two lines no longer end up on top of each
  other.
- **Fragments around create messages**: a fragment around a create message keeps the messages
  that follow below its frame, as for any other message.
- **Use cases go into the system boundary**: a use case an AI client creates without a place
  on a diagram with one system boundary goes into it, below the use cases it holds, and the
  boundary grows to hold it.
- **Arranged use cases stay inside**: arranging a use case diagram sizes the system boundary
  around the use cases as drawn, and a use case that only another one includes or extends
  stands next to it.
- **Created elements by one name**: every tool that creates an element names it `element` in
  its reply, also `create_model_element`, `wrap_in_fragment`, `add_operand`, `add_member`,
  `add_state_member` and `create_structogram`.

## 0.21.2 – 2026-11-13

- **Calls drawn further down**: a message an AI client draws at a given height from a
  lifeline that was called and has not answered yet belongs to that call, however far below
  it lies: it is numbered within it and starts no second activation, and a fragment around it
  leaves the reply outside.
- **Fragments below loops to self**: putting the messages after a message to self into a
  fragment keeps the frame below its loop and the activation it starts. The text of a long
  message to self stands right of the activation it leaves instead of across it.
- **Replies to self**: a reply placed close below a call to self leaves the activation that
  call started at its full height, so it reads as returning from there into the outer one.
- **Names of parallel lines**: where two lines run side by side between the same two
  elements, such as opposite transitions, each name stands on the outer side of its own line
  instead of between the two, where it read as the other line's.
- **ER diagrams arrange from left to right**: Arrange lays out ER diagrams from left to right
  unless told otherwise, entity, relationship, entity, as drawn at school; AI clients that ask
  for `"direction": "down"` get the former layout, and the SQL import keeps it. Arranged to
  the right, the lines between entities and relationships run straight.
- **Recursive relationships**: the second line between a relationship and the same entity
  is drawn beside the first instead of on top of it, so each role stays next to its own
  cardinality.
- **Routed lines reach the rhombus**: a line routed at right angles ends on the outline of a
  relationship rhombus (or of an attribute's ellipse or an IS-A's triangle) instead of
  stopping at the box around it.

## 0.21.1 – 2026-11-11

- **Loops beside other lines**: a new loop goes to a corner whose sides other lines leave
  free, also when it is drawn rather than arranged. At the left corners a loop comes back
  through the left side, so two loops at the bottom (or top) of a box end on different sides.
  Their roles and multiplicities stand beside their own ends, a short one inside its loop.
- **Lines beside a generalization tree**: arranging keeps other lines off the lines of a
  generalization tree, neither crossing them nor running close beside them, and their ends
  clear of the triangle. An association beside such a tree keeps its role and multiplicity on
  its outer side, at its end, instead of next to another class.
- **Specialized actors side by side**: arranging a use case diagram puts the actors that
  specialize the same actor next to each other below it, each with its own line up to it.
- **Created lifelines follow their message**: when a fragment put around messages moves them
  down, the head of a lifeline a create message makes moves along, and the frames no longer
  reach over the reply that follows.
- **Message texts clear of bars**: a message text that would lie on the activation bar of a
  lifeline its line crosses moves to where the line is free.
- **AI clients** show only the slots of an object that have a value with
  `empty_slots: false`.
- **The AppImage** is named after its architecture, `UmlCraft-0.21.1-x86_64.AppImage`. The
  release also carries it under its former name, so that older versions still update.

## 0.21.0 – 2026-11-11

- **The AppImage starts on more systems**: it brings the xkbcommon libraries along, which a
  desktop without them (e.g. Wayland only) lacked.
- **New diagram** lists the diagram kinds and the structogram in alphabetical order of their
  names in the language shown, without a separator before the structogram.
- **AI clients keep to their folders**: a path that leaves an allowed folder with `..` after a
  folder that does not exist yet is refused on Linux and macOS too, and folders given to
  `--allow-path` are made absolute, so that they mean the same wherever the client starts the
  server. `--connect PORT` takes the token from the app's announcement; `--token` is gone,
  as other users of the computer could read it on the command line. A connection has five
  seconds and 64 KiB to show the token, and at most 16 may wait for that at once; those that
  showed it stay as long as their client runs, however many.
- **`mcp setup` keeps the clients' settings**: a configuration it cannot read or that is no
  JSON object is left as it is instead of being replaced, it is written in one go, and an
  existing Claude Code entry is replaced only when the new one could not be added.
- **Deeply nested structograms**: a `.nsd` file nested deeper than 200 levels is refused
  with a message instead of crashing UmlCraft.
- **Regions stay put**: when a state with regions grows to the left or upwards around a
  substate, the lines between its regions keep their place.
- **Updates**: the downloaded package is checked once more right before it is started, and
  held so that nothing can replace it meanwhile.
- **Messages in your language**: refused edits (an element already on the diagram, lines
  that cannot connect, typing errors in attributes and operations …) are told in German or
  English instead of in English after a German introduction.
- **Lines between the same states** are routed together, but moving a node no longer
  reroutes the lines of its neighbours to other nodes.
- **Several loops on one node**: a second association or transition from a node to itself
  goes to the next corner, clockwise from the top right one, instead of on top of the first;
  arranging the diagram puts loops that lie on each other apart.
- **No package along with a new diagram**: a diagram made at the top of the model goes right
  into it instead of into a new package of its own name. Packages are made on purpose, in
  the model tree or with the Package tool; a diagram made in one stays there.
- **Use case diagrams arranged as in textbooks**: the use cases of a system boundary stand
  one below the other, those of one actor next to each other; the actors stand left and
  right of the boundary, level with their use cases, a specialized actor below its general
  one, and their lines run straight.
- **Arranging from left to right** leaves room for long roles and multiplicities between the
  boxes, and puts boxes without lines in one row instead of a column.
- **Arranging keeps generalizations apart** that were chosen to be drawn separately instead
  of joining them into a shared tree again.
- **Roles keep to their own line**: on a loop the role and multiplicity of each end stay
  beside that end, and on lines that run side by side between the same two boxes they go to
  the outer side.
- **Objects** are as large as they are drawn, so that links between them stay straight after
  arranging.
- **Messages with arguments**: typing `name(a, b)` for a message takes what is in the
  parentheses as its arguments instead of as part of its name.
- **Replies** moved below the end of their activation make it longer instead of stopping at
  its end.
- **Combined fragments** put around messages keep clear of the messages above and below
  them, and a fragment inside another one stands inset from its edges.
- **Associations between two actors or two use cases** are no longer offered.
- **AI clients**:
  - make object diagrams, and see them as such instead of as class diagrams;
  - set the role, multiplicity, navigability and aggregation of association ends,
    `abstract` and `static`, the class of an object and the values of its slots;
  - turn message numbers, return values and the frame of sequence diagrams on and off;
  - put a reply where `y` says;
  - draw a line the palette would not offer with `allow_invalid`, for exercises in finding
    mistakes;
  - measure texts like Arial without the app, so that arranged diagrams look the same with
    and without it.

## 0.20.0 – 2026-11-07

- **AI clients select in structograms**: `select` takes a `path`, named as for
  `edit_structogram` (`body.1.then.0`), and selects that element of the structogram shown;
  the structogram's own id selects it as a whole, an empty list clears the selection. The
  properties panel then edits what is selected, as after a click.
- **Empty `finally` by click**: a click into the bottom band of a try without a `finally`
  selects the empty `finally`, so that elements can be pasted or inserted into it.
- **Internal transitions inline**: double-clicking an internal transition in a state opens
  it with its text (`trigger [guard] / effect`) instead of an empty field.
- **Names right after placing**: a new class, object or other box opens its name for typing
  as soon as it is placed.
- **Regions**: dividing a small state into regions enlarges it so that each region has
  room, and a selected region is outlined by itself rather than by its whole state.
- **States moved into composite states** drop the bends of their transitions to and from
  outside, which otherwise ran from where the state was before.
- **Swimlanes** move only sideways and within their row. Dropped past a neighbour's middle, a
  lane takes its place, and the lanes close up in the new order, each with its contents.
- **Properties after switching diagrams**: the properties panel no longer shows an element of
  the diagram shown before.
- **Undo in structograms** selects the element it brought back or changed.
- **Substates stay visible**: a state, package or other container placed inside another one
  is drawn in front of it; before, every new container went to the very back, so a substate
  added to a composite state vanished behind it.
- **Stereotypes on states**: a state shows its stereotypes above its name.
- **AI clients write state activities**: `add_member` on a state takes `entry / …`,
  `do / …` and `exit / …`, or an internal transition `trigger [guard] / effect`;
  `update_element` changes or clears `entry`, `do` and `exit` and rewrites an internal
  transition's `text`.
- **AI clients move as a drag does**: `move_node` takes what lies in a container along, and a
  state moved into another one becomes its substate, drawn in front of it.
- **Transition labels** typed in place or given by AI clients (`connect`, `update_element`)
  are split into trigger, guard and effect, as `e2 [x > 0] / z++` reads.
- **States grow for their activities** when one is added or made longer, and a loop from a
  state to itself keeps to the state's corner when the state grows or moves, so its label
  stays by the loop.
- **Substates stay inside**: a state dropped into a smaller one, or moved over its state's
  border, makes that state grow around it, and arranging a state machine diagram grows each
  composite state around its substates, however far they reached out of it.
- **Opposite transitions** between two states side by side no longer lie on one line: a new
  or moved line is routed together with the lines that share one of its states.
- **Empty canvas without a diagram**: with no diagram open, the window shows the canvas with
  its grid and the zoom instead of a blank white area with a hint. It only pans and zooms
  until a diagram is opened.
- **Turned calls and jumps** in case elements with many branches keep the room for the bars
  of a call and the point of a jump, as in Structorizer: their text no longer runs over the
  bar.

## 0.19.0 – 2026-11-04

- **Structograms on the diagram canvas**: structograms are drawn like the other diagrams,
  sharp at every zoom and on the same grid, and open, zoom and scroll without delay even when
  large.
- **Structogram elements in the properties panel**: text, comment and whether an element is
  disabled, and the structogram's signature, comment and kind, are edited in the properties
  panel instead of a dialog, and the drawing follows the typing. A new element goes in at
  once, ready for its text; one undo takes back the element together with what was typed.
- **ER diagrams in IE and IDEF1X notation**: besides Chen, an ER diagram can be drawn with
  crow's feet (IE) or in IDEF1X, chosen per diagram in the ribbon or the properties;
  switching converts the diagram and keeps the entities where they are. Entities are tables
  with the primary key above a divider and the other columns below, foreign key columns
  marked `(FK)`, with or without types, with logical or physical names, all columns, keys
  only or the name alone. Identifying, non-identifying and many-to-many relationships are
  drawn from parent to child and copy the parent's key into the child; making a relationship
  identifying moves those columns into the child's key. Subtypes have their symbol and a
  discriminator. The sample project shows its database in both notations.
- **Astah's ER diagrams**: `.asta` files bring their ER models along (entities, columns with
  their keys, types, lengths, defaults and foreign keys, relationships with cardinalities and
  verb phrases, subtypes and their groups, the diagrams in IE or IDEF1X with their layout),
  and the `.asta` export writes them back. Chen diagrams go out in IE notation.
- **SQL dumps** keep their foreign key columns as columns of the tables, and the import
  dialog offers the notation.
- **ER diagrams as SQL**: File › Export › "ER diagram as SQL …" writes `CREATE TABLE`
  statements for MySQL/MariaDB or PostgreSQL. Relationships become foreign keys,
  many-to-many relationships tables of their own, subtypes take their supertype's key. A
  dump of one database written for the other gets that one's types.
- **Counted columns, virtual columns and referential actions**: `AUTO_INCREMENT`, identity
  and `serial` columns, virtual generated columns and the `ON DELETE`/`ON UPDATE` of foreign
  keys come along from SQL dumps and go back into the SQL; the properties panel sets them on
  attributes and relationships.
- **Domains, `CHECK` and indexes**: SQL dumps bring along their domains and enumerated
  types, conditions on columns and tables and their indexes, the export writes them, and the
  properties panel edits them. They go into `.asta` files and come back from them as far as
  Astah has them (domains with type, length, `NOT NULL` and default; indexes).
- **Abstract classes** whose name already says so (`Person {abstract}`, `Person
  <<abstract>>`) no longer show `{abstract}` a second time below it.
- **`.asta` files**: tables show the type of a column's domain, their names sit where Astah
  puts them, and boxes that an older Astah sized for its smaller line spacing keep their
  size.
- **Arranging ER diagrams**: lines that go around a table keep clear of the other lines
  where they can and no longer run on top of each other.
- **ER diagrams in Chen** can read cardinalities at the entity, as `(min,max)` of how often
  each instance takes part, instead of across the relationship (still the default): a switch
  in the diagram's properties. Between two entities the diagram only swaps the ends; for
  relationships of three or more entities the value at the entity is entered on its own.
- **Routing lines**: a line leaves and enters a box where it runs straight, not only in the
  middle of its side, and lines that meet a box on one side keep apart, so that the roles and
  multiplicities at their ends have room; those labels also move around a bend close to the
  box instead of onto the line, and keep off arrowheads, diamonds and crosses. Lines keep
  clear of a box's line to itself, which stays at the box's corner when the diagram is
  arranged, and generalizations share one line only where it runs past no other box.
- **AI clients** create ER diagrams in a notation, switch it with `update_element`, add
  columns with `add_member`, set `unique`, `foreign_key`, `check`, `auto_increment`,
  `virtual`, a table's `checks` and `indexes`, a relationship's `on_delete` and `on_update`
  and the discriminator, create domains with `create_model_element`, and get an ER
  diagram as SQL with `export_sql`.

## 0.18.0 – 2026-11-03

- **ER diagrams**: a new diagram kind for entity-relationship diagrams in Chen notation, in
  the project like the UML diagrams and drawn on the same canvas: entities, weak and
  associative entities, attributes (keys, partial keys, derived, multivalued, composite),
  relationships (binary, n-ary, identifying, with attributes) and IS-A, with `[min,max]` on
  the lines. They are edited in place, in the properties and from the context menu, arranged
  automatically, and exported as SVG and PNG; the sample project has one. File › Import SQL
  dump as ER diagram … turns a dump of MySQL, MariaDB or PostgreSQL into a laid-out diagram
  in the open project, with all attributes, keys only or none.
- **Light or dark as the system**: without a theme of its own, UmlCraft follows the system's
  appearance and switches along with it. The View tab and the settings choose between System,
  Light and Dark.
- **Messages in UmlCraft's own dialog**: errors and questions such as the one before unsaved
  changes are discarded show in a dialog of UmlCraft's own on every platform, in its theme.
  Long texts wrap instead of being cut off, as they were on Linux.
- **Association classes, constraints, shared generalizations and robustness icons** in class
  diagrams: an association class hangs on a dashed line from the middle of its association and
  shows its name on the line; draw one with its tool or turn an association into one from the
  line's context menu. Attributes, operations and lines show their constraints (`{age > 0}`),
  edited one per line in the properties panel; a line's constraint labels are dragged
  together, as in Astah, and keep their distance when the line moves. Generalizations to one
  class can share a single triangle, joined on a common line (context menu › Shared style);
  arranging a diagram does this for class trees. «boundary», «control» and «entity» classes
  are drawn as their icons, with their own tools, or as boxes. AI clients set all of this with `connect` and
  `update_element`. `.asta` files bring them along, constraint labels moved by hand included;
  the export to `.asta` keeps everything but the shared triangle and constraint labels on a
  line that moved apart from each other or sit on a line other than an association.
- **State invariants, terminations, duration and time constraints** in sequence diagrams: a
  state invariant shows a condition on a lifeline in a rounded box, a termination ends a
  lifeline with a cross, which stays below what happens on it. A duration constraint
  (`{d..3*d}`) is dragged from one message to another and keeps reaching from one to the other
  when they move, its label beside the line; a time constraint (`{t..t+3}`) goes on a message
  with one click, and the diagram's frame grows to hold its label. Both labels can be dragged
  to another place. A longer condition of a state invariant wraps, and its box grows and
  shrinks with it. The properties panel edits their text. AI clients create them with
  `create_element` and `connect`. `.asta` files bring all four along, labels moved by hand
  included; the export to `.asta` keeps state invariants and terminations but leaves out
  duration and time constraints.
- **Submachine states, entry and exit points, stub states**: a submachine state stands for
  another state machine, chosen in its properties, and shows `include / Machine` and the
  submachine icon. Entry and exit points sit on the border of a state or of the diagram's
  frame and stay there when it moves or changes size; stub states go into submachine states.
  Transitions start and end at all of them. AI clients create them with `create_element` and
  choose the machine with `update_element`. `.asta` files bring them along; the export to
  `.asta` keeps submachine states but leaves out points and stub states.
- **More of the activity diagram**: send signal, accept event and accept time event actions,
  call behavior actions that call another activity, input and output pins on the border of an
  action, activity parameter nodes on the diagram's frame, and connectors that continue a flow
  elsewhere. Object nodes, pins and parameters have an ordering, an upper bound, a stream
  flag, an effect (create, read, update, delete) and a control flag, shown below them, which
  makes control pins; exception pins and object nodes are marked by a small triangle. Pins and
  parameters stay on their border when the action or the frame moves or changes size. AI
  clients create them with `create_element` and set them with `create_element` or
  `update_element`; Astah's `.asta` files bring them along both ways. Arranging an activity
  diagram leaves room for pin names and the properties below object nodes, keeps the lines off
  them where it can, puts a pin alone on a side of its action level with the action's bottom so
  its texts stand below it, and draws the frame around the texts.
- **Composite structure diagrams**: the inside of a class or component, with parts drawn in
  it, ports on the border of the class and of typed parts, and connectors between parts and
  ports. A part dragged over the class's border takes the border along; ports stay on their
  border when it moves or changes size. The sample project shows the dock controller of the
  bike rental this way. AI clients create them as `composite_structure` and place parts and
  ports with `create_element` and `on`. Astah's `.asta` files bring them along both ways, with
  the interfaces a port provides drawn as a ball and those it requires as a socket.
- **Required interfaces as sockets**: an interface shown as a circle can be shown as a socket
  instead (properties panel, "Show as socket"), the half circle of an interface a class or
  port requires. Its opening turns away from its line, and a dependency to it is drawn as a
  plain line without «use».
- **Structograms in the dark theme**: the editor draws structograms in the dark colours of the
  diagrams, light lines and texts on dark grey, with the elements' own colours dimmed, instead
  of a bright white sheet. Exports and the clipboard keep Structorizer's black on white.
- **No comment markers in structograms**: elements with a comment no longer carry
  Structorizer's grey bar, in the editor, in SVG and PNG exports and in images for AI clients.
  The comments themselves stay, also in `.nsd` files.
- **AI clients take screenshots without disturbing**: the MCP server's new `set_window` tool
  sizes the UmlCraft window in the pixels of `screenshot` and moves it beyond the screens,
  where it keeps drawing but nobody sees it, to the taskbar or back onto a screen, without
  taking the focus. `screenshot` now also captures a minimized window, which the user does not
  see come back.
- **AI clients set the view**: `set_view` switches theme and language and zooms the diagram or
  structogram shown (to fit, or to a percentage); `select` selects elements on the diagram
  shown; `new_document` with `sample` opens the sample project; `open_diagram` also opens
  structograms.

## 0.17.0 – 2026-11-02

- **NixOS**: a Nix flake builds UmlCraft from source, with its launcher, icon and file types
  (`nix run github:udvlp/UmlCraft`).
- **The diagram fills the window**: ribbon, model tree, properties and zoom float over the
  diagram as light grey cards, so the diagram uses the whole window. Drag a card's inner edge
  to make it wider or narrower. Zoom to fit, 100 % and paste use the part of the diagram the
  cards leave free.
- **A calmer ribbon**: larger icons and labels, more room between buttons, short lines
  between groups, and the open tab and the selected tool in a pale blue.
- **Pan with the right button, zoom with two fingers**: holding the right button and moving
  the mouse pans diagrams and structograms; the context menu opens when the button is
  released without moving. Spreading or pinching two fingers on a touchpad zooms.
- **No status line**: errors and notices appear as toasts at the bottom right; opening,
  importing and exporting show what is running above the zoom.
- **New projects start empty**: no class diagram of their own, on the Home tab.
- **What a class box shows of its members**: per box, the properties can hide stereotypes,
  the members' visibility, attribute types, initial values, parameters, parameter types,
  return types and the stereotypes of attributes and operations, choose which parameter
  directions the operations show and which visibilities of attributes and operations the box
  shows. Astah projects keep these options in both directions of the import and export.
- **Colored names and lines**: names in their own font color and lines in their own color, as
  in Astah projects, are drawn and exported that way. The properties panel picks both colors
  for the selected box or line, or resets them to the default.
- **Arrange automatically for more diagrams**: activity, state machine and use case diagrams
  can be arranged too. Activities run top to bottom along their flows, partitions stay columns
  with every step in its own, and fork and join bars span what they join. State machines run
  left to right along their transitions, composite states hold their substates and each region
  is laid out on its own. Use cases go into the system boundary with actors beside it, level
  with their use cases. The Arrange button picks the direction that suits the diagram; its menu
  still offers both.
- **Parameter directions as in Astah**: boxes from Astah projects show `out` and `inout` only
  where Astah does (when the box shows directions, then with `in` as well); boxes made in
  UmlCraft keep showing `out` and `inout`.
- **"abstract" once**: an abstract class that has the stereotype «abstract» of its own no
  longer shows `{abstract}` below its name as well, nor «abstract» twice.
- **AI clients make several changes as one step**: the MCP server's `batch` tool runs a list
  of calls as one undo step, all or nothing, and later calls can use the ids earlier ones
  returned.
- **AI clients build whole sequence diagrams**: they can put messages into fragments such as
  `alt` and `loop`, add and remove operands with their guards, and set a message's sort,
  guard, arguments, return value and the operation it calls, draw found and lost messages,
  choose the lifelines a fragment covers and move messages and fragments up or down, also into
  another operand. Deleting a region or an operand through the MCP server now leaves the
  diagram as tidy as deleting it in the app.
- **AI clients write structograms**: they create a structogram from a tree of instructions,
  branches and loops, optionally for an operation, read it back in the same form, change it and
  look at it as an image. The project overview lists the structograms. They can also change
  single elements of a structogram and export it as an image or a Structorizer file.
- **AI clients see more of a sequence diagram**: `connect` names the message it draws, and
  `get_diagram` lists the activation bars with their lifeline, top and bottom.
- **AI clients see the whole window**: the MCP server's `screenshot` tool returns an image of
  the UmlCraft window with ribbon, panels and diagram, also while other windows cover it
  (Windows only so far, and only while the app runs).
- **Sequence diagrams keep their shape as they grow**: a message drawn below the others from a
  lifeline still busy with a call it has not answered continues that call's bar instead of
  starting a new one. A fragment put around a message keeps the message's label clear of its
  tab, and a new operand makes room below the fragment instead of taking in what follows it.
- **Project tree with chevrons**: as in the Windows Explorer, a chevron in front of an item shows
  whether it can be opened (pointing right) or is open (pointing down). A click on the chevron
  opens or closes the item, a click on its name only selects it.
- **An icon for every item in the project tree**: the project, attributes, operations,
  parameters, enumeration literals, slots, template parameters, extension points, interactions,
  activities, state machines, operands and regions have icons of their own, so the tree reads
  evenly.
- **Names and notes on one baseline**: the version beside the name in the title bar and the kind
  beside each name in the project tree stand on the name's baseline. The title bar's icons are
  as large as the ribbon's small ones.
- **Structograms on white**: the structogram editor is white around the structogram, as around
  a diagram, and an opened structogram starts beside the floating cards. Save for Structorizer
  moved to Tools › Exchange, next to Import and Export, and is greyed out unless a structogram is
  open.

## 0.16.0 – 2026-11-01

- **Messages stay on their lifelines**: a message drawn or dragged above the heads goes right
  below them, together with the bar it is sent from, and never below a lifeline's cross; a
  destroy message goes below what happens on its lifeline, also when dragged up, and a create
  message stays above it. A create message takes the head and the constructor's bar along, also
  when it moves with the call it is sent from, and a lifeline is created only once. No bar
  reaches past a lifeline's cross, not even the one of a caller waiting for the object that
  destroys it.
- **Aligning follows the diagram's rules**: aligned lifelines only move sideways and the
  sequence diagram is tidied after them; aligned containers take what lies inside along, and
  aligned states go into the state they now lie in.
- **Operands keep their room**: an alt or another fragment with several operands made smaller
  stops below its last dashed line instead of leaving it outside. A fragment dragged down into
  the one it held goes inside it right away.
- **Substates go along**: moving a state takes its substates along, also those that reach out
  of it; resizing a state puts it and its substates into the state or region they now lie in,
  as moving them does.
- **New app icon**: a provided interface in its socket, the ball-and-socket notation of
  components, which also forms a U. It replaces the state machine motif, which looked like any
  flow icon in the taskbar.
- **New versions in the title bar**: at its first start UmlCraft asks whether it may look for
  new versions on GitHub. If you agree, it checks at most once a day, and a new release shows
  as a button in the title bar that opens its page. About UmlCraft can check at any time. What
  the check sends is shown in the app, offline, and under [Privacy](README.md#privacy).
- **Updates install themselves**: installed with the Windows installer, as an AppImage or as the
  macOS app, UmlCraft downloads the new release when you click the update button, checks it
  against the release's checksums, asks to save your changes, installs it and starts again.
  Other packages keep opening the release page.
- **Bars stay in their operand**: in an alt or another fragment with several operands, the
  dashed line between two operands moves down below the activation bars of the one above, as
  long as there is room before what comes next.
- **Destroy messages take their cross along**: dragged up or down, a destroy message moves the
  end of the lifeline it destroys with it.
- **New diagram in the Home tab**: the button that creates diagrams moves from its own box left
  of the ribbon into the Home tab, as its first group.
- **Ribbon labels on two lines**: labels of large ribbon buttons break onto two lines as in
  Office, with the arrow of a menu after the second line.

## 0.15.2 – 2026-11-01

- **See-through fragment tabs**: the tab of a loop, alt and the like no longer hides the
  lifelines and activation bars below it; the fragment stays on top, with nothing filled.
- **Found and lost messages**: one click on the lifeline draws them, no second click any more.
  Dragging the dot at their open end makes them longer or shorter and turns them to the other
  side; they keep their length when the lifeline moves. A lost message starts as a reply,
  leaving the bar at its end.
- **Back from a member**: with an attribute or operation selected, a click on the class name
  (or elsewhere in the box) selects the class again.
- **Sample project**: all calls in "Rent a bike" are synchronous.

## 0.15.1 – 2026-11-01

- **Constructor bars**: a create message gives the new lifeline an activation bar right below
  its head, where the constructor runs.
- **About UmlCraft**: the i in the title bar (and File › About UmlCraft) shows the version, the
  web site, the source code and the licence.
- **Sample project**: no multiplicities at the ends that are not navigable; in "Rent a bike"
  the app's `scan` lasts until the end of the ride, so the tracking runs inside it.
- **Fragments on top**: combined fragments (loop, alt, …) are drawn over lifelines and
  activation bars, and their filled tab keeps the operator and condition readable.
- **Callers wait**: the bar a synchronous call is sent from lasts at least until the bar the
  call started has ended, whether a reply is drawn or not.
- **Handles by click**: a click on the arrow handle without dragging waits for a click on the
  element to connect to, as the tools do; before, on a lifeline it always offered messages to
  itself.
- **Replies keep to their bar**: a reply moved below the bar it returns from takes the end of
  that bar along, so it never starts outside an activation; moved back up, it shortens the
  bar again.

## 0.15.0 – 2026-11-01

- **Handles beside the element under the mouse**: classes, interfaces, enumerations and data
  types show buttons that open an empty row for a new attribute, operation or literal. Classes,
  interfaces, enumerations, data types, actors, use cases and objects have an arrow handle:
  dragged onto another element it draws a line, and a menu offers the kinds UML allows between
  the two (a single one is drawn at once). On sequence diagrams, lifelines and activation bars
  have an arrow handle at the height of the mouse that draws a message to another lifeline;
  the menu offers call, asynchronous message, reply, create and destroy.
- **Sorted model tree**: packages and models list packages first, then diagrams and
  structograms, interactions, activities and state machines, then the other elements by kind
  and name, relationships last. Members and the parts of an interaction keep their order.
- **Diagrams at the top get a package**: a new diagram at the top of the model comes in a
  package of the same name, so what is drawn on it has a place of its own.
- **Object diagrams**: New diagram › Object diagram makes a class diagram whose ribbon starts
  with Object and Link; its tab and model tree entry say Object diagram.
- **Structogram keywords in German or English**: the settings choose the keywords of new
  structograms, by default as the user interface. German ones start loops as `solange ?`,
  `bis ?` and `für ? := ? bis ?` and put `solange`, `für`, `bis`, `Schritt`, `für jedes` and
  `gib` into the header, so Structorizer reads them. Methods imported from source code follow
  the setting: `für i := 0 bis n - 1` and `gib x`, or `for i := 0 to n - 1` and `return x`
  (before, `gib x` in every language). New elements of a structogram take the keywords it is
  written in.

## 0.14.0 – 2026-11-01

- **New members without the properties panel**: a double click below the members of a
  compartment opens an empty row; what is typed there becomes an attribute, operation or literal,
  and Enter opens the next row. The class's context menu adds them too.
- **Member types**: a right click on a member selects it and offers a Type submenu and an entry
  that deletes just that member. The submenu lists the types the model already writes as text,
  most used first (`string` and `bool` in a C# model), filled up with Java's basic types, then
  the model's classes, interfaces, enumerations and data types. The properties panel shows an
  attribute's name, type, multiplicity and initial value as fields of their own, an operation's
  name and return type.
- **Association ends in place**: a double click on a role name or multiplicity edits it on the
  diagram; near the end of the line it adds a role name that is not there yet. A role is typed
  as it reads, `# buyer {ordered}`, with visibility and constraints.
- **Change kind**: a relationship's context menu turns an association, generalization,
  realization or dependency into another of these. The line's source becomes the specific end
  or the client; kinds UML does not allow between the two elements are greyed out. Name,
  stereotypes and documentation stay, and so do the line's route and labels.
- **Longer lifelines**: a selected lifeline shows a grip at its end that drags it longer, never
  shorter than its messages.
- **Extension points from an extend**: the extend's context menu adds an extension point to the
  extended use case and lets the extend use it.
- **New names selected**: when an inline editor opens for something just made, its default name
  is selected, so typing replaces it.
- **Diamonds and navigability**: an aggregation or composition end that is not navigable shows
  its × right behind the diamond, a navigable one its arrow.
- **`{readOnly}`**: in the settings, read-only attributes can end in `{readOnly}`.

## 0.13.0 – 2026-11-01

- **Labels out of the way**: names, stereotypes, guards, role names and multiplicities of lines
  no longer cover nodes, lines or each other where there is room nearby. A label stays where it
  always went while that place is free; otherwise it moves to the other side of its line,
  further along it or just beside it. Labels placed by hand stay where they are.
- **Window title**: the title bar shows the version.
- **Diagram to the clipboard**: Edit › Copy diagram as image (Ctrl+Shift+C, or Tools › To
  clipboard) copies the open diagram or structogram as SVG and PNG at once. Word and PowerPoint
  paste it as a vector image that stays sharp at any size; other programs take the PNG.
- **Sequence diagrams**: calls one after the other from the same lifeline share its bar. A call
  drawn just below the sender's bar continues that bar instead of starting a second one, and a
  further call to the same receiver starts 20 below the bar the last one started there. A
  message dragged off a bar no longer leaves it longer than what is still in it, and dragged
  back below it continues it.
- **alt with else**: a combined fragment switched to `alt` gets its second operand, `[else]`.
- **Numbering**: the Sequence tab switches message numbers on and off and between 1, 2, 3 and
  2.1; the diagram's properties have the second switch too. The found and lost message tools
  are named in full and say on hover how they are used.
- **Abstract classes** say so in words besides the italic name: `{abstract}` below it, or, in
  the settings, «abstract» above it.
- **Associations**: the context menu lists the end nearer the click first and marks it, so a
  change of aggregation, navigability or multiplicity lands on the side clicked.
- **Use case diagrams**: new lines are straight; Route lines still routes them. A new system
  boundary is named "System". Lines from below an actor end under its name instead of crossing
  it.
- **Visibility** is offered for packages, classes, interfaces, enumerations, data types and
  components only, no longer for objects, actors, use cases, states and lines.
- **Structograms**: Shift+Enter and Ctrl+Enter confirm the element dialog, Enter still breaks
  the line. New conditions start as `?` instead of Structorizer's `(?)` (`while ?`,
  `until ?`). The export button is called "Save for Structorizer" and explains itself.
- **Sample project**: a station holds its docks in a plain composition, `docks` with `*`; the
  qualifier `number` is gone from the domain model. UmlCraft still draws and edits qualifiers.
  Classes have constructors, `EBike.charge` lost its `[1]`, every end that cannot be navigated
  shows its ×, and dock and vehicle know each other, with arrows at both ends.

## 0.12.1 – 2026-10-31

0.12.0 was tagged but never released; 0.12.1 is the first release with these changes.

- **AI assistants (MCP)**: the new `umlcraft-cli mcp` is an MCP server with which AI clients
  such as Claude Code, Claude Desktop or Cursor read and draw UML models: diagrams, elements,
  lines and members, moving, arranging and deleting, rendering a diagram as an image, opening,
  saving and exporting. While UmlCraft runs they work in its open project, every change one
  undo step ("AI: …"); otherwise in a project of their own. `umlcraft-cli mcp setup` registers
  the server with the installed clients. Files only in allowed folders (Documents unless
  `--allow-path` names others). `umlcraft-cli` comes with the Windows, `.deb`, `.rpm`, tarball
  and macOS packages.

## 0.11.2 – 2026-10-31

- **Automatic layout**: new lines are routed around the nodes at right angles and are routed
  again when their nodes move or something is moved into their way, until their route is
  edited by hand. Home › Layout › Route lines (Ctrl+Shift+R) does that for the selected lines,
  or all of the diagram. Arrange automatically (Ctrl+Shift+L) lays out class, component and
  deployment diagrams in layers, top to bottom or left to right: generals above their
  specifics, wholes above their parts, few crossings, containers around what they hold, parts
  nothing connects packed into rows. With a selection only that is arranged, in its place, and
  the nodes in its way move aside.
- **Sequence diagrams**: a message, reply included, can be drawn from and to an activation
  bar; it goes between the bars' lifelines. Before, only the lifeline itself took it. A reply
  now always returns into the bar its call was sent from, which grows to take it; before, it
  could arrive below the caller's bar.
- **Sample project**: the domain model uses Java's types (`int`, `boolean`, `double`,
  `BigDecimal`, `LocalDateTime`) and private references; in the sequence diagram the service
  handles the rental in one activation, numbered 2.1 to 2.6.

## 0.11.1 – 2026-10-31

- **Sample project** (File › Open sample project) is back on Windows and Linux, where the menu
  item had gone with the platform menu bar. It is now Velo, a city's bike sharing, with fuller
  diagrams of every kind: a domain model with a qualified composition, derived and static
  attributes; an object and a package diagram; use cases with a system boundary, include,
  extend and extension points; a sequence diagram with alt and loop, a create message and
  replies; an activity with partitions, fork, join, decision, an object node and a flow final;
  a state machine with an orthogonal state, a deep history and a choice; components with
  provided and required interfaces; a deployment with nested nodes and artifacts; and
  structograms of three operations.
- **Python import** of the whole standard library works: a class imported under its module's
  name (`from socket import socket`), a package that re-exports a name of one of its modules
  under the module's name (`from .repair import repair`), and a module written as a type no
  longer stop the import.

## 0.11.0 – 2026-10-30

- **Windows installer**: `UmlCraft-*-windows-x64-setup.exe` installs UmlCraft for the current
  user without administrator rights, or for all users, and makes it the program for `.ucraft`
  files; `.asta` and `.nsd` files get UmlCraft under "Open with". The `.zip` stays for use without
  installing.
- The mouse wheel over the ribbon switches its tabs.
- **Structograms**: Nassi-Shneiderman diagrams in the style of
  [Structorizer](https://structorizer.fisch.lu) are part of the project, saved in the
  `.ucraft` file next to the UML diagrams and shown in the main window like a diagram (New
  diagram › Structogram, or New structogram in the model tree's menu). They are drawn as
  Structorizer draws them with syntax highlighting off, with zoom, panning and export as SVG
  or PNG. The ribbon's Structogram tab inserts elements of every kind after the selection;
  elements are edited in a dialog (double click or Enter), cut, copied, pasted, dragged, moved,
  dyed with Structorizer's paint box, disabled and deleted; case and parallel elements get and
  lose branches. Undo and redo cover structograms and diagrams alike. File › Import ›
  Structogram (.nsd) … adds Structorizer files to the project, Export › Structogram as .nsd …
  writes one that Structorizer opens; parser keywords changed in Structorizer go along. Opening
  a `.nsd` file (menu, command line, system, recent files) starts a new project with that
  structogram. Files with structograms need this version of UmlCraft or a later one.
- **Structograms from Java, C#, Python and C++**: the source import (Tools › Import source
  code) lists the methods of the files read (grouped by file and class, with search, none
  ticked); each ticked method gets a structogram under its class, linked to its operation, in
  the same undo step as the classes. Importing again renews these structograms, deletes those
  no longer ticked or whose method is gone, and keeps those edited by hand. A file the class
  import cannot read still gives its methods. The structograms are without types, with
  assignments as `x := 42 + a`, conditions as questions
  (`a > 0?`), returns as `gib x` and counting loops as `for i := 0 to n - 1`: statements, calls
  of the class's own methods, if chains, every loop, `switch` in all its forms (arrow cases and
  switch expressions included), jumps and `try` with its catches; in C# also accessors,
  operators, expression bodies, switch expressions with patterns, `using`, `lock` and the
  top-level statements; in Python the functions of the module, `elif`, `for … in range(…)` as a
  counting loop, `match`, `with`, and the code of the module; in C++ free functions, methods
  defined outside the class, initializer lists, range-for and `catch (...)`. Comments in the
  method go to the element they belong to. What a structogram cannot show as written
  (`continue`, labels, local classes …) is listed below the structogram.

## 0.10.0 – 2026-10-30

- **New window layout**: the window draws its own title bar with the File menu, Save, Undo and
  Redo; below it a ribbon with the tabs Home, the open diagram's kind, View and Tools replaces
  the menu bar, the toolbar and the palette row. The diagram tab shows the tools of the open
  diagram with icons and opens by itself when another diagram becomes active. Model tree,
  diagram and properties are cards on a grey backdrop; zoom sits in a pill over the diagram.
  The diagram tabs are gone: the canvas shows the diagram chosen in the model tree. A card
  left of the ribbon creates new diagrams. In a narrow window the ribbon's buttons drop their
  labels; a double click on a tab folds the ribbon to its tabs. The model tree shows an icon
  per element, the properties panel names what it shows. On macOS the system menu bar stays
  as it was.
- The interface no longer names Astah: menus, messages and the ribbon speak of `.asta`
  projects, and the ribbon's group for import and export is called Exchange.

## 0.9.0 – 2026-10-29

- **Settings dialog** (Tools › Settings …, Ctrl+,): language, theme and the visibility column
  in one place. Changes apply at once. The language can also follow the system again, and the
  visibility column no longer needs editing `settings.json`. In the toolbar, a Settings button
  takes the place of the Light/Dark and language buttons; View keeps both toggles.
- Right-angled lines whose ends nearly line up run straight instead of making a tiny step, and
  the step of a right-angled line between two boxes lies halfway between them.
- Projects and `.asta` files open in the background, and an export to Astah can be cancelled;
  it stops on its own after ten minutes and no longer leaves a half-written file behind.
- Messages from the model, the file format and the Astah import and export are shown in the
  chosen language. The Astah import says which elements and shapes it could not carry over.
- Undo and Redo name their step in the tooltip. On macOS, shortcuts use Cmd.
- The tool palette of a diagram wraps onto a second line instead of drawing over the
  properties panel.
- Diagram texts fall back to Liberation Sans or Arimo where Arial is missing; without any of
  them, the status bar says so.
- Sequence diagrams: moving a message or lifeline keeps activation bars in place, and frames
  span the lifelines they cover.
- Faster editing of large models: names, generalizations and shapes are indexed, and deletes
  no longer scan the whole model.
- Source import: C++ and C# preprocessing, C++ operators and templates, imports per
  definition and Java names are handled more faithfully.
- On macOS and Linux, `.ucraft` and `.asta` files open in UmlCraft from the file manager.
- Recent files that no longer open drop out of the list.
- The file format is version 3: projects saved by 0.9.0 cannot be opened by UmlCraft 0.8.0
  and older.

## 0.8.0 – 2026-10-28

- **Members look as in Astah**: the visibility stands right before the name again (`- name`).
  UmlCraft's own column, which lines up all names of a compartment, is now a setting
  (`visibilityColumn` in `settings.json`), off by default.
- **Closer to Astah**: classes at 14 px are as wide as in Astah, and a class whose members no
  longer fit its size grows as Astah's does. A call without arguments shows the parameters
  of the operation it calls (`check(item:Item)`), with their types and the return type as
  chosen in Astah; these choices go back to Astah too. Message labels sit where Astah puts
  them, and long ones of found messages break where Astah breaks them.
- **Bound classes**: a class such as `ArrayList<String>` that binds a template, with its
  «bind» line to the template and what it substitutes (`<E->String>`), is drawn as in Astah
  and goes to and from Astah as a binding. In the editor, the class's "Binds" field takes the
  template and its arguments, such as `Pair<int,Holder>`; the «bind» line follows.
- **Subsystems**: a new tool in class and component diagrams and in the model tree's menu. A
  subsystem is a package with Astah's fork in its tab; subsystems from `.asta` files no longer
  turn into plain packages.
- **Component and deployment diagrams look like Astah's**: component and artifact names in
  regular type, Astah's icons and text positions, 2 px lines, node cubes 4 deep. Instances
  show their classifier's stereotypes too.
- Instances and objects can hide their name (`: Client`) or classifier, and objects their
  slots, with switches in the properties panel; `.asta` files keep them too. Hidden slots go
  back to Astah.
- Component and deployment diagrams from `.asta` files keep their frame.
- **`.asta` files look more like they do in Astah**, measured against Astah's own SVG export
  for `Sample.asta` and 59 files from practice:
  - font sizes of single elements;
  - use cases and objects sized by their content grow around their center instead of
    wrapping; auto-sized classes widen when a member does not fit, and fit anew when their
    content or font changed since they were sized, as Astah does when it opens the file;
  - a system boundary's name keeps its place, also above the rectangle;
  - sequence diagrams: flat message numbers (`2:`, `3:`), hidden frames, message labels moved
    by hand, the width of messages to self, «create» over a moved label;
  - inherited slots come first;
  - containment lines with ⊕ at the owner of a nested class;
  - Java enums from Astah's reverse engineering, with their «enum constant»s; stereotypes of
    attributes and operations show in front of their name;
  - activity, state machine and component diagrams keep their frame, tabbed `act`, `stm` and
    `cmp`;
  - states show their name above a line, with 2 px outlines and Astah's corners; a guard
    stands on a line below its trigger;
  - a node's cube sticks out above and right of its bounds, as in Astah;
  - «reside», «implement» and other stereotypes of unnamed lines stay where Astah drew them;
  - bound classes that a dependency, generalization or association points to are kept, so
    associations to types such as `List<User>` are no longer left out;
  - a self-association keeps its ends where Astah has them;
  - long attributes and operations break where Astah breaks them;
  - combined fragments show their name in the tab (`loop : name`); «create» without a text
    stands where the label goes;
  - activation bars that Astah keeps with width 0 are drawn as a line;
  - lifelines can hide their classifier or name, as in Astah (a switch in the properties
    panel). Hidden ones are reported by the export to Astah.
- **Free texts and lines**: texts and lines drawn on a diagram without a model element, such
  as a guard written next to a fragment or a reply drawn by hand. The new Text and Line tools
  on every diagram create them; a double-click edits a text in place, the properties panel
  makes a line dashed or gives it arrowheads, and a line's ends can be dragged one by one.
  They copy and paste with the rest of a selection. They come along from `.asta` files, look as in
  Astah, move and delete like other items and go back to Astah. Projects with free texts or
  lines cannot be opened by UmlCraft 0.7.0 and older.
- Export to Astah no longer fails on sequence diagrams with a found or lost message whose
  label was moved.
- Tagged values of languages carry UmlCraft's own names: `java.`, `csharp.` and `cpp.`
  instead of Astah's `jude.java.` … The Astah import and older project files are renamed on
  the way in, the export names them back; Java annotations, which Astah does not take under
  its own name, go there under UmlCraft's and come back unchanged.
- Export to Astah no longer stumbles over guards moved above their operand; containment
  lines are reported as left out.
- Notes wrap long lines at their width instead of growing wider.
- Texts on the canvas sit a fraction of a pixel closer to where Astah puts them.

## 0.7.0 – 2026-10-26

- **New app icon**: an initial state with its transition into a state, as in a state machine
  diagram. `umlcraft.exe` now carries it in Explorer, the taskbar and its windows, and the
  macOS app shows it in the Dock and Finder.
- SVG and PNG images fill elements white, as the diagram shows them on screen, instead of
  Astah's yellow.
- Texts in SVG images keep even letter spacing in PDFs made with Word.
- Lines to a use case end at its ellipse, not at the rectangle around it.
- «include» and «extend» stand beside their line instead of on it, and can be dragged to
  another place on the diagram. A note anchored to the line keeps them on the other side.
- Use case names too wide for their ellipse wrap at spaces; the ellipse grows in height to
  hold them.
- The model tree and lists in the properties panel show names with line breaks on one line.
- «include» and «extend» from `.asta` files stay where Astah drew them, and names, roles and
  multiplicities of lines to use cases no longer shift on import.
- **System boundaries as in Astah**: a thin rectangle without fill, the name in regular type.
  Astah has no system boundary of its own; the rectangle with a text at its top that Astah
  users draw instead is imported as a boundary, and boundaries are exported that way.

## 0.6.0 – 2026-10-26

- **Linux packages:** besides the `.tar.gz`, each release has a `.deb` (Debian, Ubuntu), an
  `.rpm` (Fedora, openSUSE), an AppImage, a Flatpak and a Snap. They add UmlCraft with its icon
  to the application menu and open `.ucraft` files on double-click; the `.deb` and `.rpm`
  install the libraries UmlCraft needs. The Flatpak and the Snap cannot run the `.asta` export.
- **Use case diagrams redrawn**: bold names and 2 px ellipses; extension points under a line,
  left-aligned; use cases sized to their name and points; actors as a stick figure that keeps
  its size in larger boxes. The frame of a use case diagram reads `uc` and the diagram's name,
  and frames of use case diagrams in `.asta` files come along on import.
- **Notes on lines**: the note anchor connects a note to an association, include, extend or
  any other relationship, ending in the middle of its line. Imported from and exported to
  `.asta` files.
- Extension points can be added from a use case's context menu on the diagram.
- An extend's condition is no longer drawn at its line.
- Fixed in the `.asta` export: public attributes became private, and role names and
  multiplicities placed by hand went to the wrong end of an association whose line runs from
  its second end.

## 0.5.0 – 2026-10-25

- **Python import** (Tools › Python › Import Python files … / Import Python folder …): reads
  `.py` and `.pyi` files as modules in their packages: classes (`Protocol` as interfaces,
  `Enum` as enumerations), annotated attributes and those `__init__` assigns to `self`,
  methods with their decorators, docstrings and template parameters. Attributes without an
  annotation get no type; typed containers and `X | None` make associations. Names resolve
  through imports and what a package's `__init__.py` imports.
- **C++ import** (Tools › C++ › Import C++ files … / Import C++ folder …): reads declarations
  from headers and sources: namespaces, classes, structs, unions and enumerations with fields,
  member functions, constructors, operators, template parameters, base classes and `///`,
  `//!` and `/** */` documentation. Pure virtual functions are abstract, `const` ones queries.
  Members defined outside their class join it, typedefs and `using` aliases stand for their
  targets, and standard containers and smart pointers make associations. Of `#if`/`#ifdef` …
  `#else`, only the first branch is read; files that use macros in declarations are reported
  and left out.
- **C# import** (Tools › C# › Import C# files … / Import C# folder …): reads declarations from
  `.cs` sources into the open project as the Java import does: namespaces, classes, interfaces,
  structs, enumerations and records with fields, methods, constructors, operators, template
  parameters, base classes and interfaces, and `///` documentation. Auto-properties become
  attributes, other properties and indexers accessor operations (`get_Count`, `set_Count`);
  partial classes become one class. Library types become placeholders at their namespace path,
  fields typed by a model type become associations (`Order?` with `0..1`). Of `#if` … `#else`,
  only the first branch is read.
- **Java import**: importing again no longer depends on the order in which library types were
  first seen when two on-demand imports offer the same name.
- **Object diagrams**: objects `name : Class` on class diagrams with one slot per attribute of
  the class, inherited ones included, edited inline or in the properties panel
  (`name = value`); links between objects with roles, navigability and aggregation, optionally
  as an instance of an association. Imported from and exported to `.asta` files.
- **Orthogonal states**: a state can be divided into regions, one below the other or side by
  side (properties panel); the lines between them can be dragged. **Internal transitions**
  (`trigger [guard] / effect`) are listed in the state below entry, do and exit and edited
  inline or in the properties panel. Both are imported from and exported to `.asta` files; the
  export keeps two regions per state, as the API allows no more.
- States dragged into another state or one of its regions become part of it, and dragged out
  of it, part of the state machine again. New states land in the region they are placed in.
- **Object nodes in a state**: `order : Order [filled]` shows the state in a line of its own
  below the name; type and state are set in the properties panel. Imported from and exported
  to `.asta` files.
- Transition labels, flow guards and `<<include>>`/`<<extend>>` are placed anew: names centered
  below the middle of the line, `<<include>>` and `<<extend>>` right above it.

Projects with slots, links, regions or internal transitions cannot be opened by UmlCraft 0.4.0
and older. Older versions open other projects of this version, but drop the state of object
nodes when they save.

## 0.4.0 – 2026-10-24

- **Java import** (Tools › Java › Import Java files … / Import Java folder …): reads declarations
  from `.java` sources into the open project: packages, classes, interfaces, enumerations,
  records and annotation types with attributes, operations, template parameters, supertypes and
  Javadoc. Library types become placeholders at their package path (`java › util › List`),
  fields typed by a model type become associations. Method bodies are skipped, files with
  syntax errors are reported, and importing again updates the model instead of duplicating it.
  The whole import is one undo step. New crate `umlcraft-reverse`, built to take C# and C++
  later.
- **Class diagrams**: template parameters (type and value parameters with bounds and defaults)
  in a dashed box, bound templates such as `Box<Holder, 20>`, qualifiers in a box at the
  association end, static ends underlined, leaf classes and operations, visibility symbols in a
  column of their own, four line styles for edges (straight or curved, each also right-angled).
  All of it imported from and exported to `.asta` files.
- Deleting and undoing large edits is much faster (undoing an import of 225,000 elements takes a
  moment instead of minutes).
- The toolbar and shortcuts such as Ctrl+Z work right after start and after a menu or dialog
  closed, without clicking into the diagram first.

Projects that contain template parameters or bound types such as `List<Order>` (the Java import
creates them) cannot be opened by UmlCraft 0.3.0 and older. Older versions open other projects
of this version, but drop qualifiers and the new details of association ends when they save.

## 0.3.0 – 2026-10-24

- **State machine diagrams**: states with entry, do and exit, composite states with substates,
  final states, initial, choice, junction, fork, join and history pseudostates, transitions
  labeled `trigger [guard] / effect`. Imported from and exported to `.asta` files.
- **Component and deployment diagrams**: components, artifacts and nodes with their icons,
  objects, component and node instances (`name : Type`), dependencies, realizations and
  associations; nodes take what is deployed on them along. Imported from `.asta` files;
  exported to them as class diagrams, because the API has no editors for them.
- **Sequence diagrams redrawn**: stored and drawn with the geometry of `.asta` files (the "sd"
  frame, lifeline heads and lengths, activation bars, message heights and numbers, fragment
  frames), so imported diagrams keep their layout. Interaction uses ("ref" frames) and found
  and lost messages. Files from earlier versions are laid out once when opened.
- **PNG export** of the open diagram, at twice the canvas size.

## 0.2.0 – 2026-10-23

- **Activity diagrams**: actions, initial, activity final and flow final nodes, decision, merge,
  fork and join, object nodes, flows with guards, partitions (also nested). Imported from and
  exported to `.asta` files, whose UML 1.4 activity graphs are translated.
- **SVG export** of the open diagram.
- The `.asta` export is always offered and explains what is missing when no Astah is installed.

## 0.1.0 – 2026-10-23

The first release: the editor with class, use case and sequence diagrams, and `.asta` import
and export.

- Model core with validated, invertible operations and transactions (undo/redo); JSON project
  format `.ucraft`.
- Editor: menu bar, diagram tabs, tool palette per diagram type with connection rules,
  rubber-band and multiple selection, resizing, alignment, zoom to fit, properties panel, model
  tree with context menu and drag and drop, copy/cut/paste, waypoints, light and dark theme,
  German and English.
- Class diagrams with inline editing (`+ name : Type [0..*] = init`, `+ op(p : T) : R`),
  association ends, self-associations, hidden compartments and interfaces as circles.
- Use case diagrams with system boundary, extension points, include and extend.
- Sequence diagrams with synchronous, asynchronous, reply, create, destroy and self messages,
  activation bars and combined fragments.
- Import of Astah `.asta` files and export to them through an installed Astah.
