# Architecture

## Crates and layers

The crates depend on one another only downwards, through these layers:

| Layer | Crates | What they hold |
|---|---|---|
| 0 | `umlcraft-nsd`, `umlcraft-screenshot`, `umlcraft-mermaid`, `umlcraft-pdf` | The structogram model, which knows nothing of UML; the window capture; Mermaid read as calls of the MCP tools; SVG drawings as PDF |
| 1 | `umlcraft-model` | Elements, presentations, operations and undo |
| 2 | `umlcraft-notation`, `umlcraft-format`, `umlcraft-check` | Drawing and editing the way the app does; the file format; the model check |
| 3 | `umlcraft-asta`, `umlcraft-mdj`, `umlcraft-erm-sql` | Reading Astah's and StarUML's files; SQL in and out |
| 4 | `umlcraft-reverse`, `umlcraft-asta-export`, `umlcraft-mcp` | Source import, export through Astah, the MCP tools |
| 5 | `umlcraft-nsd-code`, `umlcraft-cli` | Structograms from and to code; the command line |
| 6 | `umlcraft-app` | The app |

Only `umlcraft-app` depends on GPUI (`gpui-kit`, also not as a test dependency), so
everything below it runs without a window, and only `umlcraft-screenshot` on the Windows API.
`cargo xtask layers` (`crates/xtask`, from `cargo metadata`) checks that, and its test does
so in every `cargo test --workspace`; tests may depend upwards. A new crate has to go into
the table in `crates/xtask/src/main.rs`, or the check fails. The idea comes from WordCraft,
whose `cargo xtask layers` keeps its UI toolkit to the top layer.

## Model and view

Like UML, `umlcraft-model` separates **elements** from **presentations**:

- An `Element` (class, association, lifeline, diagram …) has an owner and ordered children. The
  root is exactly one `ElementKind::Model`. `ElementKind::can_own` defines which kind may own which.
- References between elements (`ElementKind::references`) have a role (`RefRole`). **Strong**
  references, such as the ends of an association, delete the referencing element along with the
  target. **Weak** references, such as attribute types, are cleared; a type then becomes free text
  holding the old name.
- A type (`TypeRef`) is a classifier or template parameter, free text, or an expression built from
  other types (`TypeExpr`: base, template arguments, a prefix such as `? extends ` and a modifier
  such as `[]` or `*`). In `List<Foo>[]` both `List` and `Foo` stay references of their own;
  deleting one turns only that part into text. `member::parse_type` reads the written form and
  links what it finds, as seen from the member: template parameters of the member's owners
  first, then qualified names (`java.util.List`), then a classifier whose name is unique.
- Template parameters (`ElementKind::TemplateParameter`) belong to classes, interfaces, data types
  or operations and stand for a type (with bounds) or a value (with its type, C++'s `int N`),
  optionally with a default and variadic.
- Every diagram element has a `View` with presentations in z-order. A node has `bounds`; an edge
  connects two presentations of the same view. Free texts (`Shape::Text`), free lines
  (`Shape::Line`, dashed and with arrowheads as chosen) and pictures (`Shape::Image`, an SVG
  document kept as its text and drawn stretched to its box) show no element.
- A structogram (`ElementKind::Structogram`) sits where a diagram may (`can_own` as for
  diagrams) and holds its whole `umlcraft_nsd::Diagram` in content form (see
  [Nassi-Shneiderman diagrams](#nassi-shneiderman-diagrams)), with no view. It may name the
  operation it describes (a weak `RefRole::Operation`: deleting the operation leaves the
  structogram). Its name stays empty; tree and tab show the text of its root.
- An association class is a Class plus an Association whose `class` names it (a weak
  `RefRole::AssociationClass`: deleting the class leaves a plain association). The class keeps
  name, members and constraints; the scene draws the name and constraints on the line and
  derives the dashed line from the class box to the line's middle. Any element may carry
  constraints (`ElementData::constraints`, texts without braces); members and lines show them.
- A constraint between two associations (`ElementKind::Constraint`, `{xor}`) names them with
  strong `RefRole::ConstrainedAssociation` references (deleting one deletes the constraint);
  its name is the constraint's text. It lives in a package and is drawn as a dashed line
  between the middles of the two association lines.

## Changes

The model changes only through `Model::apply(Op) -> inverse Op`. Every operation is validated
(ownership rules, reference targets, cycles in generalizations and in the ownership tree, attached
edges). An update that keeps the metaclass but changes its properties is checked against the
element's owner and children too, and against what refers to it where a role looks at
properties (`RefRole::accepts_alike`: whether an entity is associative). Two paths skip the
look through the whole model for referrers and diagrams showing a removed element, because
they have made sure of it themselves: undo and redo replay recorded inverses
(`Model::apply_recorded`; a removal there undoes an insertion), and `Tx::delete_many` unlinks
every survivor's weak references to what it deletes first (`ElementKind::unlink`, whose match
names every kind; debug builds assert that nothing dangles). `Model::check` finds cycles of
strong references and of edges ending on edges in one pass over the model and over each view.

`Document::edit(label, |tx| …)` groups operations into one undo step. If the closure fails,
everything is rolled back. `Tx` offers the composite edits:

- `delete` deletes in cascade: subtree, strongly referencing elements, presentations and attached
  edges.
- `remove_presentation` removes something from the diagram only; `remove_presentations`
  removes many with what hangs on them, the last in z-order first, so that removing a whole
  diagram, and undoing that, does not shift and reindex the rest of the list per
  presentation. A view counts what hangs on each presentation, so a removal does not look
  through the view for attached edges.
- `set_bounds`, `bring_to_front` etc. change presentations. `umlcraft_notation::zorder`
  moves boxes to the front or back, or one step past the next box they overlap; lines stay
  drawn over all boxes, combined fragments over everything on a sequence diagram, and the
  diagram's own frame at the back.

`Document::is_dirty` compares the topmost undo step with the save point.

`umlcraft_notation::invariants::check` lists the rules a model breaks that every edit should keep:
finite coordinates, lines that start and end at their nodes, right-angled lines without slanted
segments (beyond Astah's 2 px), substates inside the state they belong to (and its region),
ports, pins, activity parameter nodes and entry and exit points on the border they belong on (a
port only on its class or on a part typed by it), and
on sequence diagrams bars and messages on their lifelines,
bars nested or apart, operand lines in order, no state invariant, termination or constraint
drawn without its lifeline or messages, and nothing left for `sequence_edit::tidy` to do.
Astah's files do not always keep them, so what counts is what an edit adds
(`invariants::new_violations`). Debug builds check before and after every `edit::apply` and print
what an edit broke to stderr. The app's `fuzz` test makes random edits the way the mouse and
keyboard make them (moving, resizing and aligning boxes, bending and drawing lines with the
diagram's own palette, dragging messages, gates, lifeline ends, labels and region lines,
wrapping in fragments, adding and deleting operands and regions, creating nodes on and in
others, copy and paste, showing elements, typing member text and names, switching ER notations
and identifying relationships, removing from the diagram, changing a relationship's kind,
deleting, undo and redo) on the sample project, the order system and Astah's sample, and checks
the rules, that undo and redo restore the model exactly, and that a member's text gives back
the member.

`edit::apply` runs its follow-up passes in a fixed order: lifelines on sequence diagrams first,
then boxes sized to their content, then borne nodes (`composite::follow`, after the sizes, since
a state is both sized to its text and the host of entry and exit points), then the router. Its
snapshots are kept by diagram and presentation, so following up is linear in what the diagrams
show.
`UMLCRAFT_FUZZ_SEED`, `UMLCRAFT_FUZZ_STEPS` and `UMLCRAFT_FUZZ_DUMP` (a folder for the projects
before and after a failing step) replay and widen a run.

## File format

`.ucraft` is pretty-printed JSON. Elements are sorted by ID (UUIDv7, i.e. by creation time), so new
elements end up at the end. Ownership is stored only through the ordered `children`. Default values
are omitted. `formatVersion` and the `MIGRATIONS` list in `umlcraft-format` handle future format
changes. On load, `Model::check` verifies all invariants. Version 2 added the geometry of
sequence diagrams; version 1 files load unchanged and their sequence diagrams are laid out once
when the app opens them (`sequence_edit::upgrade_document`, not an undoable edit; `load_versioned`
tells the app the file's version). Version 3 keeps the tagged values of languages under
UmlCraft's keys (`java.`, `csharp.`, `cpp.`); the migration renames Astah's `jude.` keys.
Version 4 adds structograms; nothing changes in older files, so its migration does nothing,
but a file with structograms does not open in UmlCraft 0.10 or earlier. A structogram is
stored as structured JSON (`kind`, `text` as a list of lines, branches as lists of items) so
that a diff shows which element changed. Version 5 adds entity-relationship diagrams and 6 the
IE and IDEF1X notations (see [Entity-relationship diagrams](#entity-relationship-diagrams)).
Version 7 adds `{xor}` constraints, ER domains, keys, indexes, checks and column details, and
the `simpleStates`, `lookHere` and `sharedChosen` settings; its migration does nothing either.
Version 8 adds requirement diagrams with requirements and test cases (see
[Requirement diagrams](#requirement-diagrams)); its migration does nothing. Version 9 adds
flowcharts, communication and data flow diagrams (see [Flowcharts](#flowcharts),
[Communication diagrams](#communication-diagrams) and
[Data flow diagrams](#data-flow-diagrams)); its migration does nothing either. Version 10
adds pictures (`Shape::Image`); its migration does nothing.
Every addition to the schema gets a new version, even one older files need no migration for:
an older UmlCraft ignores fields it does not know and would drop them on saving, but it
refuses a file of a newer version. `tests/order-system.ucraft` is the golden file of the
current version, `order-system-v7.ucraft` one of the previous version, which must load and
write back as the current version with nothing else changed.

What `save` writes must open again: `to_string_checked` reads the text back (with
`Model::check`) before it replaces the file and refuses with `FormatError::NotReadable`
otherwise, the file staying as it was. Files nest deeper than serde_json's own limit of 128
levels: a structogram costs three JSON levels per level of nesting, and the model allows
`umlcraft_nsd::read::MAX_DEPTH` (200). The reader therefore counts the depth itself first
(`MAX_JSON_DEPTH`, 1024, outside strings) and then parses without serde_json's limit; reading
and writing run on a thread of their own with a 64 MB stack (reserved, committed only as far
as used), so that neither overflows the 1 MB main thread of Windows in a debug build. A file
of the current version is read straight into its records; an older one as a JSON tree for the
migrations. Writing serializes from the model's own data without copying it.

## User interface

`umlcraft-app` uses `gpui-kit` 1.2, which brings the matching official GPUI release (`gpui` 0.3.0)
and `gpui-component`:

- `Workspace` (a GPUI entity) holds the document, file path, open diagrams (tabs), selection and
  the active tool. All edits from the UI go through its methods, and all of them through
  `edit::apply`, as the MCP tools do. Each of them ends by fitting
  the classifier boxes sized to their content (`Style::auto_size`) whose texts the edit changed
  (`scene::fitted_box`); for that the workspace measures
  with the app's font system (`AppMeasure`, the advances summed like Java's). Resizing a box by
  hand ends its automatic size. The one exception is `edit_structogram`, which replaces a
  structogram's content on every character typed: no diagram shows it, so it skips those
  passes over every view, and the model tree is not rebuilt for it (`Workspace::content_edit`).
- `canvas.rs` paints the scene's primitives (`umlcraft_notation::draw`) and texts with
  `paint_quad`/`PathBuilder`/`shape_line` and handles pan and
  zoom itself, separately for each diagram. With `hand` every left drag pans. Scrolling and panning stop where a quarter of
  the view, or all of a smaller diagram, still shows it (`keep_axis`). Pictures are
  rasterized with GPUI's SVG renderer at the size drawn and kept until their text or that
  size changes (`images.rs`); SVG files dropped on the canvas become pictures. Drag operations (move, resize, rubber band, connect)
  are shown only as a `Preview` until the mouse is released and are then applied as one undo step.
  A right click selects what it hits and opens the context menu: for an association the
  navigability, aggregation and multiplicity per end, for edges the line style, ends back to
  the centers and labels back to their default places, then deleting.
- `properties.rs` commits text fields on Enter or when the field loses focus, always to the element
  that was shown when typing into the field began (recorded at the first keystroke), and only
  fields that were typed into. Placeholders and choices come from the locales and are set again
  when the language changes.
- `main_view.rs` lays out the window and holds the file operations: the title bar (gpui-component's
  `TitleBar` with save, undo and redo, the ribbon's tabs, the search and the switches for the
  panels; the window draws its own title bar) and below it the ribbon's card, model tree and
  properties. `TitleBarFit` drops what does not fit beside the window's controls, `panel_widths`
  narrows the panels so that the diagram keeps room; `modelTreeHidden` and `propertiesHidden`
  in the settings hide them. Below the ribbon, model
  tree, diagram view and properties sit side by side as cards on the backdrop; the zoom and
  running work float over the bottom of the diagram's card. The File tab (`OpenFilePage`)
  shows `main_view/file_page.rs` over all of it but the title bar: pages on the left, commands
  as cards on the right. The diagram views stay drawn below it, so its commands go to the view
  shown as the ribbon's do, closing the page first; Escape closes it. There is no status
  line: `Workspace::message` (what went wrong in an edit) is taken by an observer and shown as
  a toast (`toast`, gpui-component's notifications), and running work as a card above the zoom
  (`busy_card`). One file job runs at a time; another one asked for meanwhile is refused with a
  toast. Opening and the Astah import read in the background while the open project stays
  editable; if it was edited meanwhile, the user is asked about unsaved changes again before
  it is replaced. Background imports remember `generation` and drop their result if another
  project was opened meanwhile. The platform menu bar (`cx.set_menus`, shown on macOS) holds
  only the app menu (About, Settings, Quit) and the standard edit commands, so that macOS
  users work with the ribbon and the File page like everyone else.
- The diagram views open their context menu themselves (`shell::MenuAt`) on releasing the
  right button without moving; held and moved, it pans. gpui-component's `context_menu`
  opens on the press and so cannot tell a click from a drag.
- `ribbon.rs` describes the ribbon as data (tabs, groups, large and small buttons, each with an
  action) built on every render from a `ribbon::State` read once from the workspace, and draws
  it. The diagram tab holds the palette of the active diagram's kind, or for a structogram its
  elements and commands, and opens by itself when another diagram becomes active. Buttons send
  their action to the view shown (canvas or structogram), wherever the keyboard focus is. Where the estimated width does not fit, buttons drop their
  labels; a double click on a tab folds the ribbon (`ribbonCollapsed` in the settings).
- `shell.rs` has the opaque backdrop the cards sit on, the card styles (hairline border, no
  shadow; `panel_card` catches the mouse with `occlude()`) and icon buttons
  (`in_title_bar` keeps a press on a title bar button from moving the window on Windows). A
  system backdrop (Mica, macOS blur) was tried and dropped: with a non-opaque window GPUI
  renders text without subpixel antialiasing, and on Windows its antialiased edges come out
  too dark over the backdrop. `icons.rs` embeds
  `assets/icons/` (`AppAssets`, falling back to gpui-kit's Lucide icons) and maps tools, diagram
  kinds and model elements to their icons.
- `png.rs` rasterizes the SVG export (`umlcraft_notation::svg`) with `resvg` for PNG export, at
  twice the canvas size and with the system's fonts, on a background thread. `png::copy` puts
  both on the clipboard in one item, as the formats `image/svg+xml` and `PNG` (on Windows):
  Word and PowerPoint take the SVG as a vector image, other programs the PNG. `png::pdf`
  turns the same SVGs into a PDF (see "PDF export" below), on A4, or on Letter where the
  locale is the US's or Canada's.
- `finder.rs` is the quick search (Ctrl+P, or the search field in the title bar) and the
  command palette (Ctrl+Shift+P): one dialog with a searchable gpui-component `List` over a
  list of `finder::Entry`s, ranked by `finder::ranked` (whole name, prefix, word start,
  substring, then the letters in order; the shorter name first among equals). The entries are
  built when the dialog opens: for the quick search every element and diagram in the order of
  the model tree (`element_entries`), for the palette the commands of the File page
  (`file_page::page_commands`, the same list its cards are drawn from) and of the ribbon
  (`ribbon::tabs` and `ribbon::groups` over the current `ribbon::State`, menus included), each
  with its icon and the shortcut bound to its action. Choosing an element opens it if it is a
  diagram, else selects it on the open diagram or the first one showing it and asks the
  canvas to bring its bounds into view (`Canvas::reveal`); the canvas pans in its next render,
  after it has laid the diagram out. A command is dispatched to the view shown, as the
  ribbon's buttons are.
- `settings.rs` stores recent files, language, theme, the visibility column
  (`visibilityColumn`) and whether abstract classes show «abstract» instead of `{abstract}`
  (`abstractStereotype`) in `UmlCraft/settings.json` in the platform's settings folder (`%APPDATA%` on Windows,
  `~/Library/Application Support` on macOS, `$XDG_CONFIG_HOME` or `~/.config` elsewhere). Both
  reach layout and drawing through `TextMeasure::visibility_column` and
  `TextMeasure::abstract_stereotype` of the measures the canvas and the workspace use (built
  from `canvas::Display`). `settings_dialog.rs` shows language, theme and both in a dialog
  (`gpui-component`'s `Dialog`), which applies each change at once through `MainView`; for the
  column it sets the canvas's flag and gives the workspace a new measure.
- `update.rs` asks GitHub's API for the latest release (`ureq` over rustls with the platform's
  certificates, on a background thread). It is UmlCraft's only network access: the automatic
  check runs only after the user agreed (`updateCheck` in the settings, asked once in a bar
  below the title bar) and at most once a day; About UmlCraft checks on request. A newer
  version found (`latestVersion`) shows as a button in the title bar. `privacy_dialog.rs` shows
  what the check sends from the locales, so reading it stays offline.
  Where UmlCraft can replace itself (`Install`: the Windows installer, an AppImage, the macOS
  app bundle), a click on the update downloads the release's package and its
  `SHA256SUMS.txt` from GitHub into a `.part` file, checks the checksum and renames it; a
  package downloaded and checked before is taken again. Before installing, the file is opened
  so that it cannot change (on Windows) and hashed once more. Then, once UmlCraft has asked
  about unsaved changes and quits: on Windows the installer runs silently where UmlCraft is
  installed and starts it again; an AppImage takes the old file's place and a shell starts it
  after UmlCraft has ended; on macOS a shell script waits for UmlCraft to end, copies the app
  from the disk image over the bundle (keeping the old one if that fails) and starts it. The
  checksums come from the same release as the package, so by themselves they catch damage but
  do not prove who published it. With `UPDATE_KEY` (a minisign public key) set, the download
  also fetches `SHA256SUMS.txt.minisig` and takes the checksums only if they are signed with
  that key and the signature's trusted comment is `umlcraft <version>`, so that an older
  release's signed checksums cannot stand in. The release workflow signs them in its
  `publish` job (`packaging/sign-checksums.sh`, secret `UPDATE_SIGNING_KEY` of the `release`
  environment) and refuses to publish unsigned once `UPDATE_KEY` is set. While it is `None`,
  as long as no key pair exists, the checksums alone count.
- `prompt.rs` replaces the system's message dialogs on every platform (`cx.set_prompt_builder`):
  every `window.prompt` (errors, the question before unsaved changes are discarded) shows the
  app's own dialog, which wraps its text, scrolls a long detail, follows the theme and answers
  Enter with the first button and Escape with Cancel or the last one. GPUI's fallback on Linux
  was 288 px wide and cut off what did not fit on one line.
- Texts come from the files in `locales/` (rust-i18n); the languages are those files, listed by
  `rust_i18n::available_locales!()`, and each file names itself in `language.name`. Without a
  setting, the system language is used, or English when no file matches.
- Shortcuts are bound through `key` in `main.rs`, which resolves `secondary-` (Cmd on macOS,
  Ctrl elsewhere) with `KeyBinding::load`; since `gpui-pre` 0.3.10 `KeyBinding::new` no longer
  does and panics on it.

## Notation

`umlcraft-notation` knows UML notation but no UI:

- `scene` turns a view into shapes in logical coordinates. Each node carries its text rows (`Row`)
  with position, font and the element the row edits. Painting, hit testing and inline editing share
  the same layout. Nodes grow with their content; text width is measured by a `TextMeasure` (the
  real font in the app, an estimate in tests). Every row and label is one line of text: texts
  that may hold line breaks (notes, free texts, the names of nodes, lifelines and lines, a
  state's entry, do and exit activities, internal transitions) are split at them
  (`text_lines`), one row per line, centered or aligned as the single line is, and the box grows
  in height for the further lines and in width for the longest; a line's name on several lines
  is several labels, the first where Astah puts a name and the others below it, left-aligned
  with it (as a transition's guard goes below its trigger), moving together; a message's keeps
  its last line where the single line would be and the others above it. Other line breaks and
  control characters become spaces (`single_line`). The in-place editor opens with several
  lines for a text that has a break, so the break survives. Astah's API refuses line breaks in
  names, so the export to `.asta` writes them as spaces. `scene` also places edge labels and
  provides resize handles, edge handles (waypoints), rubber-band selection and alignment.
  Containers (system boundaries, packages, partitions, states, nodes, components, artifacts,
  structured classes and parts) graphically contain whatever lies fully inside them (`with_contents`); a
  state also holds its substates where they reach out of it. System boundaries are "hollow" and
  clickable only on their border and title. Layout and routing, which need where things are but
  not where free labels end up, build the scene without placing them (`build_geometry`).
- `labels` places the edge labels that were not placed by hand (`EdgeShape::free_labels`). Each
  starts where Astah's rule puts it; if that covers a node, a line or another label, it moves to
  the spot nearby that covers least: the other side of its line, further along it (a role or
  multiplicity around the bend after a short end segment, beside the segment it reaches, or on
  that segment's extension), or far enough off it not to cross it, with a small cost per step
  away from Astah's spot. Arrowheads, diamonds and crosses count as obstacles. Nodes with others
  inside only count by their border and name. Among the spots that cover nothing, a role or
  multiplicity takes the one least crowded by other lines and fixed labels within 6 of it: the
  free side of its line. Two greedy rounds, the second among all labels.
  Labels placed by hand, and so all labels from `.asta` files, stay and count as obstacles.
  The scene is placed anew on every frame of a drag, so the obstacles and the stretches of
  lines are sorted into the cells of a coarse grid once per placement, and each label looks
  only at what lies around its spots.
- `route` runs edges in the line styles of `.asta` files (`Style::line_shape`): straight through the
  waypoints, at right angles with the waypoints as corners, or as one cubic Bézier curve whose
  control points are the first and the last waypoint. Right-angled lines are fitted when drawn,
  so their first and last segment stay straight while nodes move or grow. Without waypoints
  they get Astah's default corners: none when the ends are less than 2 apart across (the line
  then runs slightly slanted), else a step halfway between the nodes. The drawn corners are
  what gets dragged (a segment moves across, the end segments slide their anchor inside the
  node) and exported. Changing the style changes the route (`scene::restyle`):
  "line" drops the waypoints, right angles turn them into corners.
- `autoroute` routes edges around the nodes, orthogonally, after Wybrow, Marriott and Stuckey
  (2009): a grid of the padded node sides, their centers and the middles of the gaps between
  them; A* over (grid point, direction) with costs for length, bends (50 each) and stretches
  other lines use already, and 100 for crossing a line that stays (slanted ones too). The
  search keeps its states in a dense, generation-stamped table reused from line to line; its
  estimate (`autoroute::Reach`) is, per side of the target, the exact least of the way to an
  entry and that entry's cost (from prefix and suffix minima over the entries sorted along
  the side), plus the bends the heading still needs (none, one or two; three when it points
  away from that side). Of two states with the same estimate the one further along goes
  first. A line may leave and enter a side at any grid line across it (not too close to
  the corners; the grid has a line through the middle of where its two boxes overlap): off the
  middle costs 0.2 per unit, so a port slides for a straight line between
  boxes that overlap, however narrowly, and away from a port an earlier line or a self-loop
  took on that side, for room. Self-loops are not routed; lines keep off their area like off
  a text. Z-shaped routes with a short middle stretch are straightened
  where the boxes overlap; then lines on one stretch (or closer than its spacing) are spread
  apart within their channel, 8 apart, 20 where a stretch ends at a port so that the labels
  fit between the lines (more where the labels beside those stretches, as built, are wider:
  `autoroute::Rooms`; where that squeezes lines closer than 8, the plain spacing), and end
  stretches slide their port along the node side. Labels count as soft obstacles: those of
  lines that stay which were placed by hand, and where the roles and multiplicities of lines
  routed earlier in the same pass may go (either side of their end stretches; not for a line
  to or from the same node, which the spreading leaves room to), cost 2 per unit of length
  run through. After the spreading, short jogs (a stretch of at most 80 between two that run
  the same way) are smoothed out (`autoroute::smooth`): one neighbour moves to the other's
  level, port included, if every changed stretch keeps clear of the boxes, a moved port stays
  on its side away from dividers and other ports, the neighbouring stretches keep their
  direction, and crossings, lines running alongside and texts or labels hit do not grow.
  Generalizations and realizations join the sides the
  boxes turn to each other, so they form trees; where the common line a tree's lines meet on
  no longer lies between the general and its specifics (after arranging), it goes back to the
  default line (`shared::default_line`). A realization of an interface shown as a circle is
  a plain line (`scene`), so it is routed like one: not held to the facing sides, no room for a marker.
  Boxes around an end (packages, components,
  nodes) can be crossed, swimlanes are ignored, sequence diagrams are left alone. A routed
  edge is a right-angled line with `Style::auto_route` set; `Workspace::edit` takes
  `autoroute::snapshots` before every edit and routes such edges again afterwards where their
  nodes moved or a node moved onto them, anywhere from end to end, or away from beside a bent
  one (`autoroute::follow`). Lines that stay keep their ports; the grid gets lines beside those
  ports only on the nodes lines are routed to now, so that it does not grow with every line
  of the diagram. Editing the route by hand
  (waypoints, line style, line ends) clears the flag. New lines but note anchors are routed
  when drawn. Shared generalizations (below) are left alone.
- `shared` draws Astah's shared style of generalizations: all generalizations to one general
  node with the same `Style::shared` (vertical or horizontal) meet on a common line and end in
  one triangle. UmlCraft gives realizations the same style (Astah has it for generalizations
  only): the realizations of one supplier, such as an interface, make a dashed tree. A group
  is the end node, the style and the kind of tree (`shared::Group`, `Tree`), so
  generalizations and realizations to one node never join. Each edge keeps the common line
  in its waypoints; the scene takes the first edge's (`common_lines`) and runs every edge of
  the group up from its specific, along the common line and up to the general's middle.
  `set_style` switches a whole group, `move_common_line` moves it when one of its lines is
  dragged. A node carries one shared tree (both would leave it on one stem): sharing one
  kind makes the other separate lines again. Realizations of an interface drawn as a circle
  cannot be shared (`can_share`; the menu does not offer it, `set_style` refuses).
- `layout` arranges class, component and deployment diagrams in layers, after Sugiyama:
  generals above their specifics, suppliers above clients and wholes above their parts (other
  edges give way where they would close a cycle); then barycenter sweeps for few crossings, and
  places along each layer by isotonic regression toward the middle of the neighbors, ending
  bottom up so that generals are centered over theirs. Parts nothing connects are packed into
  rows, larger ones first. Containers are laid out inside out and sized around what they
  hold: a node's container is the smallest drawn around it, on state machines the drawn state
  it belongs to; where the two disagree in a circle (a substate drawn around its state), the
  model wins. Generals with two or more specifics beyond them in the layout direction get the
  shared style, unless the stem, the common line or a drop to a specific would cross another
  node; so do suppliers with two or more realizations, unless drawn as a circle or their
  generalizations are or become shared (one tree per node, as both would leave it on one
  stem). Arranging a selection keeps its top left corner; nodes it grows into move right or
  down. All its lines are routed afterwards, and labels placed by hand along them
  (`EdgeLabels`, constraint offsets, the names of message arrows on them) go back to the
  layout (`release_labels`; `er_layout` does the same for every line). The other kinds but sequence diagrams use the
  same layers: flows and transitions point from layer to layer (cycles give way at the edges
  met last going out from the initial node), include and extend from the base use case to
  the other. State machines, use case and ER diagrams run left to right unless told otherwise
  (`default_direction`). An orthogonal state lays out each region on its own and stacks them
  as its `Regions` say, with new separators. Use case diagrams put actors beside the system
  boundary (secondary actors, whose end alone is navigable, after it) and level with their
  use cases. A whole activity is laid out in rows from the layers: partitions stay columns
  side by side, every node in the one it was in, and fork and join bars span what they join,
  with straight lines to the nodes above and below.
  Class (and object), component and deployment diagrams can instead be placed by `stress`
  (`layout::stressed`): only generalizations and realizations rank (associations, links and
  compositions are peers), an attribute typed by a data type or enumeration on the diagram is
  a weak edge, the layers give the start, constrained stress majorization (`stress::solve`,
  after IPSep-CoLa) pulls every edge to its length with generals kept above their specifics
  (a weak edge counts at its own length, also between the nodes it leads to further on, but
  its two ends pull less on each other), objects of one class and the specifics of one general (so that a shared tree
  needs no steps) are put in one row first, then the ends of lines that run almost
  straight are put in line (after HOLA, greedily, never with a box in the way),
  `tidy::tidy_boxes` puts the result on the grid and `compact` closes empty rows and columns
  wider than 80 px. An interface drawn as a ball is a peer of what provides it, not ranked
  above it. Containers are clusters: what each holds is laid out first, then the containers
  among their siblings with every line between their contents pulling on them; afterwards
  `face_outside` mirrors a container's children left to right or top to bottom (not across
  the layers of a general and its specifics) where that brings the inner ends of the lines
  leaving it clearly nearer to their outer ends. Arrange tries the layers and the stress
  layout from two starts (the layers of all edges, of the hierarchy alone), each also
  followed by Tidy (not for a selection, whose place Tidy would move), and keeps the one
  `quality::score` rates best (the corners of a shared tree are notation, not bends); other
  kinds try the layers with and without Tidy; a diagram with two objects of one class tries
  only the stress layouts, which put them in a row. The ways run side by side, each on a
  copy of the model in a thread of its own (`try_ways`); text is measured on the calling
  thread, which may hold the window's fonts, through a channel (`Relay`, remembering each
  width). The best try is taken over as it is: each thread takes its changes back and hands
  them over (`Tx::try_out_kept`), and the transaction makes the best ones again
  (`Tx::replay`), so trying costs little more than the slowest way alone. Each try routes
  every line, and Tidy routes them again: above 80 nodes the ways are tried without Tidy,
  above 160 class-like diagrams try only the two stress starts (the layers take longest
  there). The layers'
  crossing reduction starts from the order met going down from the left and again from the
  right and keeps the order with fewer crossings.
- `tidy` corrects a layout instead of replacing it (Tidy up, Ctrl+Shift+T, MCP `tidy_diagram`):
  what lies left of, above or next to what stays so. `tidy_boxes` works on rectangles alone.
  It groups boxes per axis into rows and columns: those already lined up, the two ends of a
  straight line that is almost horizontal or vertical (unless the straight line would run
  through another box), and sides within 12 px. Each group shares one variable. Gaps within
  a row or column that are almost equal become equal. Overlaps are removed with the least
  movement by separation constraints, one axis at a time (Dwyer, Marriott and Stuckey's
  `satisfy`), and the result goes onto the 10 px grid. Snapping can bring two boxes within
  reach of each other, so this repeats until nothing moves; tidying twice changes nothing.
  Boxes lined up move together, which can leave two of them in each other's way; whatever
  still overlaps after that is separated once more with every box on its own.
  `tidy` applies it to a diagram inside out: what a container holds first, the container
  then grows where something reaches out of it and moves in whole grid steps, carrying its
  contents, ports and pins. A node reaching out of a container belongs to the one its middle
  lies in. Swimlanes are only a background: what lies in them is tidied together across the
  lanes, so lines between lanes stay straight, and each node stays in its lane. What lies in
  a state with regions stays where it is. Afterwards right-angled and auto-routed lines at
  what moved are routed again (not on ER diagrams), and bends of other lines between two
  nodes that both moved move along with them. Arrange stays the complete new layout; Tidy is
  offered on every kind but sequence and timing diagrams, mind maps, tables and matrices.
- `quality` scores a diagram's layout for tests and comparisons: overlaps, crossings, bends,
  lines through nodes, labels covering something, the share of lines straight on an axis,
  the spread of line lengths, aspect ratio and area per node, combined into one weighted
  total; `displacement` tells how far nodes moved and how often two changed order. The
  example `layout-report` (`cargo run -p umlcraft-mcp --example layout-report`) scores a
  corpus (the Velo sample, Astah's samples where installed, a Sakila-like SQL schema in IE
  and Chen notation, two source imports) as stored, tidied, arranged and arranged then
  tidied, and writes one HTML page with every diagram and its scores side by side.
- `member` produces and parses the text form of attributes and operations and writes it back to
  the model; known classifiers become real type references.
- `object` derives an object's slots from its classifier: one per attribute, inherited ones
  included (the generals' first, depth first, then its own). Only slots with a
  value are stored, as `Slot` children of the object that refer to their attribute; deleting the
  attribute deletes them. So slots follow the class when attributes are added, renamed or
  removed. An object's box shows `name : Class` underlined, and below it
  always a slot compartment, 8 high when empty. Links are `Link` elements with two ends
  (instance, role, navigability, aggregation) and optionally the association they instantiate;
  they are drawn like associations, with plain role names.
- `clipboard` copies the selection including subtrees and the relationships among them, and pastes
  it as a duplicate (new IDs, free names) or as another presentation of the same elements. The
  nodes the diagram shows of what the copied elements own come along, selected or not
  (substates, pins, parts and ports, attribute ellipses), and a node keeps its regions' layout.
  On ER diagrams the lines of attributes and of IE relationships come along too; a copied IE
  relationship brings its participations, and the copied child keeps its foreign key columns.
  Pasted onto an ER diagram in the other kind of notation, the pasted part is redrawn in that
  one (`er::fit_pasted`).
- `palette` defines which tools a diagram type offers, which connections are allowed (e.g.
  realization only from class to interface) and where new elements land in the ownership tree.
  `show_contents` shows a package's classifiers the diagram lacks (the app arranges them
  afterwards); `adopt_existing` replaces a class just drawn, still empty, by the one existing
  classifier of its kind and name that the diagram does not show yet.
- `sequence` draws sequence diagrams, `sequence_edit` edits them (see below).
- `draw` turns a scene's figures and end markers into a few primitives (polyline, polygon,
  ellipse, frame, curve) with color roles (`Paint`) and says where text baselines go. The canvas paints
  them with its theme colors and a presentation's own fill, font and line colors, which are
  meant for a light background; the dark canvas draws a counterpart of each, worked out when
  painting (`dark_colors` in the app: same hue, lightness mirrored, enough contrast), so the
  model and the `.asta` export keep the colors as chosen. `svg` writes
  them as the canvas shows them in the light theme: black lines, white where a node has no color
  of its own, cut close around the drawing (1 unit for half of the widest line, no empty
  margin) and 4/3 pixels per unit. The app's image export writes coordinates
  and sizes ten times larger (`render_scaled`, same image size): Word's PDF export puts the
  letters of SVG text on whole units, which at 12 units per letter height spaces them unevenly. So the figure geometry exists once,
  for both. Texts in nodes are centered by Java's whole-pixel width or the exact one, whichever
  is larger (`TextMeasure::astah_width`, with the tables for 12 and 14 px in `metrics`), so imported diagrams keep their text
  positions, and written at a fixed x. Message labels are centered by that width too; those
  moved by hand get the offset Astah's stored box implies on import.

## Sequence diagrams

Sequence diagrams store their whole geometry, as `.asta` files do, so that they import from and
export to `.asta` and back without change:

- The diagram frame ("sd" and the name in a tab) is a node presentation of the diagram itself.
- A lifeline is `Shape::Lifeline`: its head (a box, or with `Style::iconic` the icon of the
  represented classifier's robustness stereotype) and the length of its dashed line, which can
  end in a cross (`destroyed`).
- An activation bar is `Shape::Activation`: a lifeline presentation, a top and a height. Its x
  follows from the lifeline and from how many bars on it it lies within (10 further right each).
- A message is `Shape::Message`: the two lifeline presentations, the height where it leaves the
  sender and, for messages to self and messages that branch off another one, where it arrives.
  Found and lost messages keep the x of their open end (`gate_x`); on the frame's border it is a
  gate without a dot. The ends meet the bars at those heights. A message drawn to or from the
  frame becomes a lost or found message on the frame's border (`connect_message_toward`); a
  lost reply goes out where the found message it answers came in.
- A combined fragment is `Shape::Fragment` with its bounds, the offsets of the operand
  separators and hand-placed guard offsets; an interaction use is a node presentation.
- State invariants and terminations (`ElementKind::StateInvariant`, `Termination`) name their
  lifeline (strong `RefRole::OnLifeline`) and are items of the interaction or an operand like
  messages; duration and time constraints (`DurationConstraint`, `TimeConstraint`) name their
  messages (strong `RefRole::Constrained`) and belong to the interaction. All four are node
  presentations: an invariant centered on its lifeline (its name is the condition), a
  termination's 20 × 20 cross where its lifeline ends, a duration constraint's line at its x
  from one message's height to the other's, a time constraint on from its message's arrowhead
  (placed by `sequence`, which reads its message's line). A termination is not the `destroyed`
  flag, which stays for destroy messages. `sequence_edit::create_on_lifeline` and `constrain`
  create them, `add_mark` and `add_constraint` show existing ones.
- Message numbers ("2.1") are not stored: a message sent from a bar is numbered below the call
  that started the bar; messages leaving the same point branch ("-A", "-B"). A reply's return
  value is shown after the call it answers, and a reply without a name reads as the value.
  A call and the reply that answers it (the one leaving the bar the call started,
  `sequence_edit::call_and_reply`) share one value: the reply keeps it, a call without a reply
  its own, and editing it on either (in place as `name(arguments) : value`, or in the
  properties panel) changes both (`sequence_edit::set_return_value`). Both can be switched off
  per diagram (`DiagramProps::hide_message_numbers`, `hide_return_values`).

The interaction's order follows the drawing: `sequence_edit::tidy`, run after every edit of a
sequence diagram, grows bars to end 20 below what lies in them and lifelines to reach 30 below
what is on them, centers state invariants on their lifelines, puts each termination's cross where
its lifeline ends (at its own height, or 30 below what is on the lifeline when that is lower),
lets duration and time constraints follow their messages, grows the frame around everything, and
puts every message, fragment, state invariant and termination into the operand of the innermost
fragment drawn around it, ordered by height (`sync_order`). Messages stay 20 above a
termination's cross, as above a destroy message's. Edits follow
the rules measured through the `.asta` export API: a call gets a bar of 25 on the receiver (a create message none) and, where the
sender has none, a bar of 45 on the sender (60 for create, 30 for lost messages); a reply leaves
at the end of the bar it returns from; a message to self comes back 20 lower into a bar of its
own; a create message brings the new lifeline's head down to it; a destroy message ends the
lifeline in a cross below its bar. UmlCraft's own rules on top: a message sent at most 45 below
a sender's bar continues that bar instead of starting one, and a further call to the same
receiver goes 20 below the bar the last one started there (`clear_of_calls`). A message drawn
below everything from a lifeline whose call is not answered yet continues that call's bar
(`continue_open_bar`), and a new operand moves what lies below its fragment down
(`make_room`). Deleting a bar deletes the messages that start, leave or reach it and,
through its calls, the bars they started (`with_bar_messages`). Dragging a
message moves it with the bar it starts and everything sent from that bar (`move_item`); the
sender's bar it leaves shrinks to what is still in it (`shrink_bar`), the only time a bar gets
shorter. A message's label can be dragged on its own
(`place_label`). Combined fragments grow to hold the bars and messages that start in them, and
bars that no message reaches any more are removed, as are state invariants and terminations
whose lifeline and constraints whose messages are no longer on the diagram ("remove from
diagram"). The layout's `Slot`s carry the height the user pointed at.

## State machines

A state owns its substates directly, or, as an orthogonal state, `Region` elements that own
them; internal transitions (`InternalTransition`, `trigger [guard] / effect`) are children of
the state and listed in it below entry, do and exit. Which region a substate is drawn in is up
to the presentation: a state's node keeps the layout of its regions (`Regions`: one below the
other or side by side, and the lines' distances from the top or left edge, as `.asta` files
keep them).
Lines it lacks divide the room after the last one evenly, and every region keeps at least 20.

`state_edit` keeps the model in line with the drawing: a vertex moved on the canvas
(`reparent_vertices`) or created there belongs to the innermost state drawn around its center,
or to the region of it that holds the center, else to the state machine; a state never goes
into itself or what it holds. Dividing a state the first time makes two regions and puts its
substates into the one they are drawn in; further regions halve the last one. Moving a line
between regions moves the substates on the other side into their new region; deleting a region
deletes what it holds and gives its room to the neighbor before it.

A submachine state is a `State` whose `StateProps::submachine` names another state machine (a
weak `RefRole::Submachine`); `scene` draws it with `include / Machine` between two lines and
the submachine icon (`Figure::State { submachine }`). A new one stands for the first other
machine of the project, else for a new machine with its own diagram
(`state_edit::submachine_for`). Entry and exit points and stub states are `Pseudostate`s
(`PseudostateKind::EntryPoint`, `ExitPoint`, `StubState`). `state_edit::create_node` puts a
point on the border of the state whose border is nearest within 20 of the click, else on that of
the innermost state around the click, owned by that state, else on the
diagram's frame, owned by the machine (adding the frame when missing); a stub state goes into
the submachine state around the click and is refused elsewhere (`STUB_OUTSIDE`). Points are
borne nodes like pins (`composite::Borne::Point`, host from `composite::owner_host`), so
`composite::follow` keeps them on their border; `reparent_vertices` leaves them and stubs where
they belong and puts no ordinary vertex into a submachine state. `scene::state_borders` maps
points onto the drawn border and puts the names of top-side points above them.

## Composite structures

A composite structure diagram shows the inside of a class or component. Its parts are the
class's `Attribute` elements, drawn as nodes inside the class (`Figure::Part`, `name : Type
[m]`); the class itself is drawn as a structured class (`Figure::Structured`), not sized to
its content and drawn behind the other nodes. `Port` elements belong to a class or component;
a port on a part is a port of the part's type. A `Connector` owns two `ConnectorEnd`s: the part
or port it ends at (a strong reference) and, for a port on a part, the part it is reached
through (`part_with_port`, weak).

As with system boundaries, what goes where follows from the drawing (`composite`): a new part
belongs to the innermost class drawn around it, which grows to hold it; a new port goes on the
border nearest to where it is dropped (within 10 of a border that one, else the class or part
around the point) and to the class or the part's type. A connector's ends and owner follow
from the nodes it joins. `edit::apply` takes a `composite::Snapshot` before every edit and
`composite::follow` corrects the drawing afterwards: a class grows around a part that moved or
changed size beyond it, a port that did not move keeps its side and its distance along it when
its host moves or changes size, a port that moved (or was shown or pasted) snaps onto the
nearest border that may carry it, its class's or that of a part typed by its class
(`composite::may_carry`; with neither shown it stays on its old host), and a port goes along
when its host is removed from the diagram. Lines on these diagrams start straight
and Arrange is not offered. An iconic interface with `Style::socket` is drawn as a socket
(`Figure::Socket`), its opening turned away from its first line; the properties panel sets it
for an interface shown as a circle, the `.asta` import for interfaces a port requires. The `.asta` import reads parts, ports, connectors, ball and socket;
the export recreates them through `CompositeStructureDiagramEditor` and writes a component's
parts as association ends, as Astah takes no attributes on components.

## SysML block diagrams

Block definition, internal block and parametric diagrams (`DiagramKind::BlockDefinition`,
`InternalBlock`, `Parametric`, file format 11) add no element kinds: as SysML is a profile of
UML, `sysml` tells its elements by their stereotypes. A block is a class «block», a constraint
block a class «constraint» whose `constraints` are its equations and whose ports are its
parameters, a value type a data type «valueType», a binding connector a connector «equal».
Internal block and parametric diagrams are composite structure diagrams
(`DiagramKind::shows_parts`), so `composite` keeps their parts and ports in place.

`sysml::start` puts a new diagram's frame on it, or, for the inside of a block, the block itself:
`sysml::frame_block` draws the node of the diagram's owner as the frame (`Figure::Structured`
with a `tab`). Properties of blocks are written without visibility; one typed by a constraint
block is rounded and shows the equations, and its stored size grows with them
(`scene::fitted_box`) so that its parameters stay on its border.

`DiagramProps::sysml` draws a use case, sequence, state machine or activity diagram as SysML's:
`sysml::header` then writes the frame's header, `sysml::set_sysml` adds a missing frame, and
`palette::diagram_palette` offers SysML's tools for activities. Rates and probabilities are
fields of flows and object nodes (`rate`, `probability`); control operators, «allocate»
partitions and continuous or discrete flows are UML's elements with a stereotype, and
`sysml::activity_stereotypes` says which stereotypes activity nodes and partitions show.

## Pins and activity parameters

Pins and activity parameter nodes are `ActivityNode` elements that live on a border, like ports.
An `InputPin` or `OutputPin` is owned by its action (`can_own`), an `ActivityParameter` by the
activity; a call behavior action names the activity it calls (`ActivityNodeProps::behavior`, a
weak `RefRole::Calls`). Object nodes, pins and parameters carry ordering, upper bound and stream.
`activity::create_node` puts a new pin on the border of the action at or within 20 of the point
(refused elsewhere, `PIN_OUTSIDE`) and a parameter on the diagram's frame, adding the frame when
missing. `composite::follow` keeps them there: its snapshot covers ports, pins (host: the
owning action's presentation) and parameters (host: the frame), so a pin keeps its side and
place when its action moves or changes size, goes away with its action, and a moved pin or
parameter snaps back onto its border. `layout::arrange` leaves borne nodes alone and treats a
line at a pin as a line at its action. Since an action or the frame can be drawn larger than
stored, `scene::activity_borders` maps pins and parameters onto the drawn border at layout time,
puts the labels of top-side pins above them and gives pins without flows their arrow.

## .asta import

`umlcraft-asta` reads `.asta` files without any Java: `jser` is a generic reader for the Java
object serialization stream and turns it into a graph of objects addressed by class and field
name; `map` translates that graph into a new `Model`, element by element through `Model::apply`,
so every invariant is checked. What has no counterpart in UmlCraft is skipped and counted
(`Imported::skipped`), elements the model refused too (`Imported::failed`), and shapes of
imported elements that could not be placed, whose ends or lifelines did not resolve or that the
diagram cannot show (`Imported::lost_presentations`). The reader takes at most 256 MB of stream
and refuses one whose objects would take more than 24 bytes of memory per byte of stream (plus
64 MB): every value or field costs at least one byte of stream but 16 to 72 bytes in the graph,
and Astah's projects need 10 to 13. Template parameters, bound templates (as type expressions), array
modifiers, qualifiers and the tagged values of Astah's language profiles are imported too.
Objects bring their slot values (`UAttributeLinkImp`, whose value is an instance named by the
value text); links (`ULinkImp`) have no owner in Astah and go into the package of their first
object, their ends' navigability and aggregation come from the tagged values
`object_navigable_type` and `object_aggregation_kind`.
Astah's ER model (`map/er.rs`) becomes a package with its schemas and ER packages; its
datatype model is left out, its domains become `erDomain`s of that package (named by their
physical name, with datatype, length, default and `NOT NULL`), and a column typed by a
domain names it as its
datatype. Entities and columns bring their logical and physical names, keys, `NOT NULL`,
defaults, `UNIQUE`, `CHECK:` conditions and lengths from their constraints (in any case) and
tags; those constraints do not stay as constraints. Entities bring their indexes other than Astah's own for keys and
relationships (`erIndexes`, columns by physical name); relationships their
participations from the ends' multiplicities, verb phrases as roles, `identifying` (the
child weak); subtype relationships one IS-A per supertype and group (`conclusive` → total,
discriminator). Foreign key columns are resolved once all relationships exist. ER diagrams
keep notation, display level and model type; entity bounds lose the name band again, and a
subtype group becomes the IS-A node at its symbol with right-angled lines to the subtypes.
The format details are kept in local notes (`docs/asta-format.md`) that are not published.
Two examples help when exploring files: `asta-dump` (raw objects) and `asta-import` (the
resulting model).

## .mdj import

`umlcraft-mdj` reads StarUML's `.mdj` files, which are JSON: a `Project` whose
`ownedElements` hold models, packages, classifiers and diagrams, every object typed by
`_type`, references written as `{"$ref": id}`, fields left out while they keep their default.
`map` indexes every object by `_id`, then builds the model through `Model::apply` in the same
order as the `.asta` import: elements, then features (so `type` texts link to the classifiers
they name, through `member::parse_type`), objects' classifiers and slots, relationships, and
last the diagrams. The project's only `UMLModel` becomes the root; several become packages.
Class, package, object, use case, component and deployment diagrams keep the boxes' bounds;
a line keeps the points between its first and last, which lie on the boxes' borders, and a
right-angled one (line style 0 or 2) also where it leaves and reaches its boxes, so its end
segments stay straight. StarUML's notes are views only; each becomes a comment next to the
diagram, annotating what its links reach. Labels on lines are placed anew. Navigability is
read in both forms StarUML has written: `navigable`/`notNavigable` since StarUML 6, a flag
before. What is skipped, refused or not placed is counted as for `.asta` files.
`UMLCRAFT_MDJ_DIR` lets `cargo test -p umlcraft-mdj` import every `.mdj` in a folder and
check the model's rules.

## Mermaid import

`umlcraft-mermaid` reads Mermaid code as the calls an MCP client would make: `create_diagram`,
then `create_element`, `add_member`, `connect`, `update_element`, `wrap_in_fragment`,
`add_operand`, and last `arrange_diagram`, a string `$<call>.<field>` standing for a field of
an earlier reply as in `batch`. It knows nothing of the model and depends only on
`serde_json`. The MCP tool `import_mermaid` runs the calls; unlike `batch` a refused call
(a line UML does not allow) does not undo the import but is reported in `failed`, with the
calls that need what it would have made. The diagrams are one undo step. The app's
File › Import › Mermaid file and Mermaid from the clipboard call the same tool through
`AppHost` and name the step themselves. Going through the tools, an import is checked and
laid out as a client's diagram is, and every reader stays small: one module per Mermaid
diagram type, `class`, `state`, `sequence`, `er`, `requirement`, `flowchart` and
`mindmap`, each reading
the statements into a list and then making the calls.

- **Class diagrams**: Mermaid's members (`+String name`, `+area()* double`, `count$`) are
  written as UML writes them (`+ name : String`, `+ area() : double {abstract}`,
  `count {static}`) for `add_member`. Annotations pick the tool (interface, enumeration),
  `abstract` sets the flag, others become stereotypes. A relation's heads give the line:
  triangles generalization or realization (dashed), `*` and `o` the diamond at that end,
  arrows navigability, a dashed line without triangle a dependency.
- **State machines**: a composite state's states are made in it with
  `create_model_element` and shown with `show_element`, which puts a substate in front of the
  states it lies in (`palette::add_node_for`); `arrange_diagram` then grows the composite
  state around them. `[*]` is the initial state of its level as a source, the final one as a
  target. Descriptions become internal transitions, as the box lists them.
- **Sequence diagrams**: messages go below each other. A fragment of one operand is made at
  its `end` by wrapping its messages. One of several (`alt`/`else`, `par`/`and`,
  `critical`/`option`) is made when its second operand starts: the first operand's messages
  are wrapped, the next operand added (an `alt` brings its `else`), and the following messages
  go into it with `connect`'s `operand`, which makes room at the operand's end
  (`sequence_edit::room_at_end_of`). Activations are not read: the bars follow the calls.
- **ER diagrams** use IE notation. Mermaid's solid line means identifying, but its own
  examples draw every relationship so; both lines are read as non-identifying. The line
  brings the foreign key, so attributes marked `FK` are left out.
- **Flowcharts** map Mermaid's shapes to the flowchart tools (`{}` decision, `[()]` database,
  `[[]]` predefined process, …); subgraphs are not drawn, their nodes are.
- **Requirement diagrams**: a requirement keeps `id` and `text` as identifier and text;
  Mermaid's kinds other than `requirement` become stereotypes, `risk` and `verifymethod` the
  documentation. An `element` that verifies something and satisfies or refines nothing
  becomes a test case, others a class. A relation SysML does not allow between its ends (an
  element that `copies`) is skipped with its line rather than refused, as the tools would.
- **Mind maps** follow the indentation.

Mermaid's styling (`classDef`, `style`, `click`, …) is left out silently; other statements
not read are listed with their line. Markdown brings each ```` ```mermaid ```` block, counted
in the Markdown file's lines.

## Model check

`umlcraft-check` checks what `Model::apply` lets through because a model under construction
breaks it all the time: `check(&Model)` walks the model tree once (after an `Index` of
references, realizations, type names and shown elements) and returns `Finding`s, each a
`Rule` with the element to look at and, for some rules, a related one (the first of a
duplicate name, the class of an abstract operation, the operation not implemented, the
classifier a text type names, the decision of an unguarded flow). Errors come first, then
warnings, then hints, each in the order of the model tree. Names clash within one owner and
family (types and packages, attributes and ports, literals, parameters, template parameters,
states, ER attributes); operations by name and parameter types. A concrete class must have,
by name and number of parameters, the operations of the interfaces it or its superclasses
realize (and their general interfaces) and the abstract ones of its superclasses. In an
activity the flows run from the initial nodes, activity parameters and accept event actions,
a pin standing for its action and connectors of one name for each other; in a state machine
from its initial pseudostates, entering a state entering everything it holds and being in a
substate being in the states around it, so that composite states give no false findings.
`Finding::message` is English (MCP, CLI); the app tells a finding from `Rule::code` and
`Finding::parts` with the locale keys `check.rule.*`. `check_panel.rs` (in `main_view/`) keeps
the findings with the document revision and generation they are of and checks again when
either changed, on render; `check_model` (MCP) and `umlcraft-cli check` call the same
function.

## PDF export

`umlcraft-pdf` turns the SVGs the image export writes (`umlcraft_notation::svg`, and
`umlcraft_nsd::svg` for structograms) into a PDF of one page each, with `pdf-writer`. No
crate converting SVG to PDF builds against the `usvg` UmlCraft uses for PNG, so the crate
walks the tree `usvg` makes itself: groups become `cm` with their clip paths, paths are
filled and stroked with their dashes, caps and joins, opacity goes through `ExtGState`s, and
embedded SVG pictures are drawn as groups. Text is drawn glyph by glyph from the positions
`usvg` lays out (`positioned_glyphs`), so a PDF shows the letters where the PNG does; each
font used is embedded as a subset (`subsetter`), as a CID font with Identity-H encoding, the
widths from `ttf-parser` and a `ToUnicode` map so that text can be searched and copied. The
content streams and fonts are Flate compressed (`miniz_oxide`). The fonts are found as for
PNG (`fontdb` with the system's fonts). A page fits the drawing (`Page::Fit`) or is a paper
size, turned to the drawing's shape, with a 15 mm margin; a drawing larger than that is
scaled down, never up, and sits at the top, centered. The app, `export_image` (`.pdf`, with
`diagrams` for several pages and `page`) and `umlcraft-cli export --format pdf` call
`umlcraft_pdf::document`; the document's title is the diagrams' names.

## Source import

`umlcraft-reverse` reads declarations from source code into the open project, so that the
result matches what a Java import into an `.asta` project gives (see the comparison test below):
types, members, template parameters, supertypes and
documentation, but no method bodies and no diagrams. It reads Java, C#, C++ and Python: a
front-end per language lowers its syntax to a language-neutral IR (`ir`), and one
mapping for all languages puts the IR into the model.

- **Reading and parsing** is the base the structograms from source code share (see "From
  source code" below), so that a file is read and parsed once, the same way, for both.
  `SourceLanguage` names the languages and their file extensions (`SourceLanguage::of`; C and
  headers count as C++). `source` collects files (recursively, sorted) and reads them
  (`source::read`): none larger than `MAX_FILE_SIZE`, and decoded by a byte order mark, else as
  UTF-8, else as Windows-1252, which the report mentions (`Decoded::guessed`). `parse_tree`
  runs tree-sitter and returns a `SourceTree`: the tree, the text as parsed and the text as
  written. C# and C++ are parsed as the first branch of each `#if`/`#ifdef`/`#ifndef` …
  `#else` reads them (`preprocessor`): the other branches are blanked out before parsing,
  keeping every byte's place, so conditionals that cut a declaration apart still parse, and
  the text as written still finds the left-out lines (`SourceTree::left_out_at`). Conditions
  are not evaluated, except a constant false (`#if 0`, `#if false`, `#elif 0`, also in
  parentheses): that branch is left out and the next one counts as the first, since `#if 0`
  is how code is switched off and that code is often stale. Macros are not expanded, so a C++ file
  that uses one in a declaration (`class API Name`, `int x GUARDED_BY(mu);`) fails to parse and
  is reported. `comment` holds each language's documentation rules (`comment::documentation`:
  the Java block comment before a declaration, runs of `///` and `//!` in C# and C++, Python
  docstrings cleaned like `inspect.cleandoc`), which give an operation and a structogram of the
  same method the same text.
- **Front-ends** (`lang::Frontend`) lower a `SourceTree` without syntax errors (`lower`; a file
  with one is reported with line and column and left out, the others are imported). They
  resolve nothing; they lower language sugar instead (Java's implicit `public abstract` in
  interfaces, records; C#'s properties, which become attributes or accessor operations as .NET
  names them, `get_Count`). C++ adds members defined outside their class
  (`ir::Item::Definition`, `void A::f() {}`) and typedefs (`ir::Item::Alias`,
  `ir::Member::Alias`), which the mapping resolves. A Python file is a module: `lower` gets its
  module path (`source::python_module`, from the folders with an `__init__.py`), and what has
  no annotation gets the type `ir::TypeName::Unwritten`, which the mapping leaves without type
  and association. What they leave out (method bodies, local and anonymous classes, C#
  attributes, events, C++ macros, specializations, friends, the left-out branches of `#if` …)
  is counted (`lang::Skip`).
- **Rules** (`lang::Rules`) are what the mapping needs to know about a language: built-in
  types, implicit imports, value types, how to split a qualified name, and the standard
  library (`lang::Library`, read from a table by `library::TableLibrary`). For Java that is a
  table of the JDK's public types (`java/jdk.txt`, written by `tools/jdk-types/JdkTypes.java`)
  with their kind, type parameters and whether they are collections or maps; for C# a table
  kept by hand of the base class library's containers and value types (`csharp/bcl.txt`); for
  C++ one of the standard containers and smart pointers (`cpp/std.txt`, `unique_ptr` owns
  exactly one); for Python one of `builtins`, `typing` and `collections` (`python/stdlib.txt`).
  Where languages differ in how names resolve, a rule says so instead of the mapping asking
  which language it is: C# looks in the namespaces around a type's own
  (`enclosing_namespaces`), its base list does not say which entries are interfaces
  (`base_list_by_target`: a known target's kind decides, the front-end's guess by C#'s rules
  only gives unknown ones their kind), and
  `Order?` (C#) and `Order*` (C++) are optional (`optional_modifiers`); qualifiers such as
  C++'s `const ` that associations look through are `type_qualifiers`.
- **Resolution** (`resolve`) links names in Astah's order (template parameters, member types,
  imports, own package, on-demand imports, `java.lang`). Names that stand for nothing in the
  model become placeholder types: library types at their package path (`java › util › List`,
  `System › Collections › Generic › List`), qualified names under their path, unknown simple
  names in the root (Astah's default package). An alias (`using M = A.B.Map;`) is a single-type
  import by another name; a qualified name that starts with what a single import makes visible
  continues the import's path (`Gen.List` after `using Gen = System.Collections.Generic;`).
  With `enclosing_namespaces`, import paths are first relative to the namespaces around
  (C++'s `using namespace lib;` inside `acme`). On-demand imports find library types only in
  the library's turn, so whether a placeholder exists yet does not decide between two
  packages. With `Rules::reexports` (Python), a package re-exports what its own scope imports:
  `shop.Order` is `shop.orders.Order` after `from .orders import Order` in `shop/__init__.py`.
  A re-export of a name under its module's own name (`from .repair import repair`) does not
  apply to the other names of that module (`shop.repair.Setting`), and one being followed is
  not followed again, against cycles. An import of a module alone (`import numpy as np`) makes
  no placeholder. The qualified path of a single import is resolved without the imports
  (`resolve_import`): after `from socket import AddressFamily, socket`, `socket.AddressFamily`
  stays itself instead of becoming `socket.socket.AddressFamily`. A qualified name ends at a
  type, never at a package, so a module written as a type (`x: os.path`) links a placeholder
  class. With these rules the CPython 3.14 standard library imports as a whole. A typedef is
  replaced by its target where it is used (`Ptr*` is
  `shared_ptr<Order>*`); the model has no element for it.
- **Merging** (`merge`) finds packages and types by name or creates them. Members are matched
  with what the model has (attributes and literals by name, operations by name and parameter
  types, template parameters and parameters by position): matched ones are updated, new ones
  created, the rest deleted, and the members put in source order within literals, attributes
  and operations, which come in that order. A type whose kind changed is
  replaced by a new element that takes over its children, references and presentations
  (`merge::retype`). A name declared with two kinds in one import (`class Foo` in one file,
  `interface Foo` in another) keeps the kind of its first declaration. Generalizations and
  realizations follow the sources, so one drawn by hand between types of the sources is
  deleted; dependencies drawn by hand stay. A type declared in parts
  (C# `partial`) is one element with the members of all parts, documented by the first part
  that has documentation; a partial method declared in one part and implemented in another is
  one operation. As an import may hold only some of the parts (a single file imported again),
  nothing of such a type is deleted: members, supertypes and association ends the import does
  not find stay, and so do its documentation and `abstract` where the parts read say nothing;
  the other side of this rule is that a member removed from all parts stays too, until it is
  deleted by hand. A member defined outside its class joins the class's members: it fills
  in parameter names, documentation and a field's default the declaration leaves out, or adds
  an operation the class does not declare. Operations match by being a query too (C++'s
  `f() const`), so `f()` and `f() const` are two operations.
- **Associations** (`associations`): attributes typed by a type of the model become
  associations, collections and maps included (`*`, `{ordered}`, `{unique}`, a qualifier for
  the key, `0..1` for optionals). The association takes the field's documentation and
  language tags (`java.transient`). The import marks the associations it makes with the tagged
  value `umlcraft.imported`. On a new import an association with the same role is reused, and
  marked associations whose field is gone are removed; those drawn by hand stay.
- **Where things went** (`Placed`, from `apply_placed`): per file, the operations by the bytes
  their declarations stand on (`ir::Operation::span`; a C++ definition outside its class
  counts for the operation it joins), the types by their names in the file, and the package of
  what the file declares outside types. A method's structogram finds its operation by the
  overlap of those bytes with its own (`MethodRef::declaration`), so neither side has to name
  the method as the other does (`tests/placed.rs` in `umlcraft-nsd-code` checks every method
  of its fixtures). The code of a module (Python's `__main__`, C#'s top-level statements) has
  no declaration of its own and finds no operation, though its bytes enclose the classes
  between its statements. A C++ method's class as written (`shop::Cart`) finds the type
  `Cart`, as types have no namespaces in their paths (`Placed::type_at`). Lookups go by file.

Parsing needs only the files, so the app runs it in the background (`parse_sources`, file by
file `parse_file`, which also hands back the tree for the structograms); `apply`
then runs on the UI thread inside one `Document::edit`, so one undo takes the import back.
In the app one import serves classes and structograms (`umlcraft_nsd_code::import`, with the
dialog in `umlcraft-app/src/nsd/source.rs`): `import::parse` reads and parses each file once and keeps its units and its methods, a file
with a syntax error giving methods all the same; a dialog lists the methods (none ticked,
those with a structogram from an earlier import ticked, those edited by hand ticked and
locked); the structograms of the ticked ones are built in the background from the files read
again, and one edit applies the classes (`apply_placed`) and files the structograms
(`file_structograms`): under the class of their operation and linked to it, else under their
class or their file's package, else in the project. They carry `umlcraft.imported` until edited
by hand (`Tx::set_structogram` removes it) and `umlcraft.method` always: the key of the
method (`umlcraft_nsd_code::method_key`), its file's path from the folder above the files
imported, its classes and its signature (`shop/orders/Order.java:Order:void add(Item item)`).
A key names a file whose path ends with the key's (`umlcraft_nsd_code::pair`), so files of
the same name in other folders keep their own structograms, and a project imported from
another place or from a folder further up or down finds its structograms again; keys of
UmlCraft 0.22.0, which held the file name only, are found the same way (where two methods fit
one, the one linked to its operation wins) and replaced by the longer key. A new import
renews the untouched ones ticked, deletes the untouched ones of its files not ticked or whose
method is gone, and leaves edited ones and those of other files alone. A method nested too
deeply for a structogram (`umlcraft_nsd::read::MAX_DEPTH`) gets none and keeps the one it has;
the import counts it as left out (`lang::Skip::DeepMethod`, `source::skipped`). For
large imports `Tx::delete_many` deletes in one pass what `Tx::delete` would look for one by
one, and undo replays removals without looking through the model for references, which the
recorded operations rule out; 6300 files (225,000 elements) import in about ten seconds.
Qualified names and used single-type imports are resolved before any simple name, so the
result does not depend on the order of the files and importing again changes nothing.
`cargo run --release -p umlcraft-reverse --example source-import -- <java|csharp|cpp|python> <folder>`
imports a real project, checks the model, undoes, redoes and imports again, and reports any
difference; Newtonsoft.Json (951 C# files, 22,600 elements) imports in about 1.2 seconds,
leveldb (132 C++ files, 99 of them without macros in declarations, 1,357 elements) in 0.2
seconds, requests (37 Python files, 1,396 elements) in 40 milliseconds. The
tests import fixtures per rule (`crates/umlcraft-reverse/tests/fixtures/<language>`) and
compare the IR and the resulting model with snapshots (`expected.ir`, `expected.model`;
`UPDATE_SNAPSHOTS=1` rewrites them); `tests/common` holds what the languages' tests share.
`tests/astah_compare.rs` imports the Java fixtures and compares them with what Astah's own
import made of them (reference `.asta` files kept outside the repository). Where UmlCraft
deliberately differs, because Astah loses what the sources say (wildcards, varargs,
operation templates, more than one bound …), `tests/astah_deviations/<fixture>.txt` lists and
explains the differing lines; the test fails when they change.

## .asta export

Writing `.asta` ourselves would mean producing Astah's Java object graph, which is fragile and
changes between Astah versions. So `umlcraft-asta-export` has an installed Astah write the file
through its official API (`astah-api.jar`):

- `Astah::find` looks for an installation (`ASTAH_HOME`, else `astah-professional`, `astah-uml`
  or `astah-sysml` under "Program Files", else the folders Astah's installers use on macOS and
  Linux) with `astah-api.jar` and an edition jar. Without a bundled JRE, a `java` on the PATH
  runs the tool. Without an installation, File › Export › Astah project … shows a dialog saying
  what is needed.
- `Export::new` serializes the model as `.ucraft` and adds a layout sidecar: node bounds and
  edges as drawn (nodes grow with their content). Sequence diagrams need none; the tool reads
  their geometry from the project. The app prepares this on the UI thread and runs the rest in
  the background.
- `Export::run` writes both files and the Java tool [`tools/asta-export/AstaExport.java`](../tools/asta-export/README.md)
  (embedded with `include_str!`) to a temporary folder, and runs the tool with Astah's bundled
  JRE in source-file mode, so no JDK and no build step are needed. The tool creates packages,
  classifiers, features and relationships with `BasicModelEditor`, `UseCaseModelEditor`,
  `CompositeStructureModelEditor` and `ERModelEditor`, then the diagrams with the class, use
  case, composite structure, sequence, activity, state machine and ER diagram editors, in one
  transaction; a second one only puts the substates of orthogonal states back (see below). It
  reports what the API cannot express (`Report::dropped`) and single failures
  (`Report::problems`); a diagram that fails after it was created stays in the file as far as
  it got and is reported as `partialDiagram`. CI compiles the tool against stubs of the API
  classes it uses (`tools/asta-export/stubs`), so a slip in it shows before a user exports.

### How the model maps onto the API

- Astah has no free-text types. A type name that is neither a primitive (`int`, `boolean` …)
  nor a modeled classifier becomes a class in the attribute's package; the API does this on its
  own. Attributes and parameters without a type get `void`, because the API demands a type.
- Astah rejects empty and duplicate names among siblings; such elements get a numbered name and
  are reported as renamed. A dependency with the stereotype «use» becomes a usage.
- Node sizes are set explicitly with Astah's auto-resize turned off. Astah may still grow a node
  to fit it, e.g. a use case with extension points. Nodes without a fill color get Astah's usual
  `#FFFFCC` instead of the API's white. Notes are created per presentation, since Astah keeps
  comments as notes on diagrams; comments that are not on any diagram are dropped.
- Free texts and lines go through `createText` and `createLine` of the diagram's editor. Astah
  adds the line but reports an exception; the export then takes the line the diagram did not
  have before and sets `line.type` and `line.arrow.type` on it.
- Sequence diagrams: Astah puts lifeline heads at y = 30, so the whole drawing moves vertically
  by as much; x stays. Messages are created from top to bottom at their stored height, from the
  Astah bar made for the UmlCraft bar at that height (or the lifeline). Astah makes the bars
  itself by the same rules UmlCraft follows, and refuses to resize them (`setHeight`, reported as
  `barHeight` where Astah's height differs); a reply (`createReturnMessage`) goes to the end of the bar of the call it
  answers, where UmlCraft has it too. Lifeline lengths are set through `lifeline_length`; Astah
  refuses lengths shorter than what lies on a lifeline, interaction uses included. A reply's
  return value is stored on the call it answers, as Astah does. The round-trip test checks that
  heads and message heights come back unchanged. State invariants (`createStateInvariant`, top
  at the stored height) and then terminations (`createTermination`, at the lifeline's end) come
  after the lengths, which are set again after each, as Astah refits the lifelines; duration and
  time constraints are reported as dropped, the API cannot create them.
- Activity diagrams: `createActivityDiagram` brings its own activity, so an activity exports its
  first diagram only. Astah creates activity nodes only on a diagram; nodes, flows and
  partitions not shown are dropped. Partitions are created left to right with
  `createPartition(superPartition, previous, …)`; Astah wraps top-level lanes in a "dimension"
  header of its own and lines them up below it, so the header is moved above UmlCraft's lanes
  before the lanes are placed. The API creates decision and merge nodes as one kind; the import
  tells them apart by their flows. Pins are created after all other nodes, on their action's
  presentation; the activities called by call behavior actions are set once all diagrams
  exist, so an activity without a diagram (none in Astah) is reported as dropped. Unnamed
  control nodes get Astah-like default names
  (`InitialNode0`), which the import drops again, together with Astah's own (`ForkNode1`) and the
  default dimension (`Dimension0`).
- Component and deployment diagrams: the API creates components, artifacts and nodes
  (`createComponent`, `createArtifact`, `createNode`, in packages only) but has no editors for
  these diagrams. They are exported as class diagrams, which show the same elements; instance
  specifications exist only there (`createInstanceSpecification`), always as objects, placed
  when created (they cannot be moved) and sized by Astah. UmlCraft's class diagrams accept
  components, nodes and instances, so such a file comes back intact apart from the diagram
  kind. A usage (`createUsage`) is an `IUsage`, not an `IDependency`.
- Object diagrams are class diagrams. Slot values are set with `getSlot(name).setValue`; links
  are created between two presentations (`createInstanceSpecificationLink`), and their ends are
  matched to UmlCraft's by instance. The API cannot set the association a link instantiates,
  which is reported as `linkAssociation`.
- State machine diagrams: `createStatemachineDiagram` brings its own state machine. States are
  created from the outside in, each composite state at its size before its substates go into it
  (`createState(name, parent, …)`). The API gives a transition leaving a state an event called
  "Trigger"; `setEvent(null)` removes it again. Astah keeps room for entry, do and exit, which
  makes a state at least 81 high, so states without them have that compartment hidden
  (`action_visibility`). Astah routes the first and last segment of a self-transition itself.
  `addRegion(state, horizontal)` divides a state once into two regions (calling it again does
  nothing), so further regions are reported as `region` and their contents go into the second.
  Astah picks a new substate's region by where it is created, so substates start inside their
  region and are moved to their place afterwards. Ending the transaction, Astah moves the line
  between the regions next to what the first one holds and shifts the second one's contents
  along; a second transaction puts the substates of orthogonal states back. Internal
  transitions are created with `addInternalTransition(trigger, guard, effect)`.
- Interaction uses are created in the order of the interaction (`createInteractionUse` with the
  covered lifelines, all of them when none are given) at their height and then sized; since
  Astah refers to sequence diagrams, the reference is set once every diagram exists. Found and
  lost messages use `createFoundMessage` and `createLostMessage` at the stored `gate_x`.
- Combined fragments are drawn where UmlCraft has them, outer ones before inner ones
  (`createCombinedFragment(name, operator, location, width, height)`); Astah takes the messages
  inside into the first operand. `addInteractionOperand` moves the messages of each further
  operand into it; Astah refuses that for empty operands and for operators with a single
  operand (reported as `emptyOperand`, `extraOperand`). The separators go to their places
  through `operand.N.length`, guards moved by hand through `guard.N.point.x/y`.
- Message display options: `parameter_visibility`, `parameter_type_visibility` and
  `return_value_visibility` (a call without arguments shows its operation's parameters,
  `Style::hide_parameter_types`, `Style::show_return_type`), and labels moved by hand through
  `name.point.x/y`. Astah moves a label by as much as `name.point` differs from its own value,
  so the layout sidecar says where Astah puts each such label by itself (`labelDefaults`: the
  last segment's middle minus half of Java's whole-pixel width, at most 200). The diagram's
  `message_index_visibility` and `message_return_value_initial_visibility` carry
  `DiagramProps::hide_message_numbers` and `hide_return_values`. The API makes bars white;
  they get their UmlCraft fill (`fill.color`, Astah's yellow by default).
- Not available in the API and reported as dropped: the query flag of operations, conditions and
  extension points of extends, return parameters, parameter multiplicity and default values.
  Structograms, which Astah does not have, are taken out of the model before writing
  (`without_structograms`) and counted as dropped.
- ER diagrams: packages holding only ER content (entities, relationships, IS-As, domains, ER
  diagrams, such packages; comments do not count) go into Astah's ER model
  (`ERModelEditor.createERModel`, numbered when a UML package already has its name), so an
  imported ER model comes back as one, without an empty UML package beside it. Their content
  goes into its default schema, and so does that of a package directly inside named like the
  schema (the imported schema); other packages inside become ER packages
  (`createERPackage`). Domains come first (`createERDomain`: datatype, length, `NOT NULL`,
  default), indexes last (`createERIndex`). Columns are created with their key, `NOT NULL`,
  default, length and datatype (a domain of that name, else Astah's datatype found by name,
  else a new one); foreign key columns are not created, Astah
  makes them when the relationship is (`createIdentifyingRelationship`,
  `createNonIdentifyingRelationship`, `createMultiToMultiRelationship`, with parent required,
  cardinality and verb phrases), and the export gives them UmlCraft's names. A foreign key
  column whose relationship or subtype Astah did not make becomes a plain column
  (`erForeignKey`). Subtypes become
  subtype relationships (`conclusive`, discriminator), several of one supertype a group
  (`createSubtypeRelationshipGroup`). Diagrams get notation, display level and model type;
  nodes are placed one name band higher and that much taller, as Astah's bounds include the
  name. Chen diagrams are exported in IE (`erChenNotation`); relationships of more than two
  entities or with attributes, `UNIQUE` and `CHECK` (no API call), the values of an
  enumeration domain and disjointness are reported as dropped.
- System boundaries, which Astah does not have, become what Astah users draw instead: a
  rectangle (`createRect`) and the name as a text (`createText`) centered at its top. The
  importer turns a rectangle on a use case diagram back into a boundary, named by the text
  that starts within 40 of its top edge. Boundaries no diagram shows are dropped.
- Line styles: `line.shape` is set before the points (Astah would otherwise drop or replace
  them); right-angled lines send their corners as drawn (the sidecar's `corners`).
- Edges: `setAllPoints` gets the source anchor, the waypoints and the target anchor as points;
  Astah derives its relative ends (`sourceEndX/Y`, `targetEndX/Y`) from the first and last
  point. Astah stores some links the other way round (a dependency starts at the supplier, a
  generalization at the general class) and rejects points in the wrong order; the current first
  point (`getAllPoints()[0]`) tells which node comes first, `getSource()` does not always.
  Labels placed by hand are set as properties with their position on the diagram (`name.point.x`,
  `end_a.name.point.x`, `end_b.multiplicity.point.y` …); the sidecar turns UmlCraft's offsets into
  those positions, and adds the labels the drawing moved out of the way (`FreeLabel::moved`). `setProperty` silently ignores keys it does not know. Constraints of
  association ends become constraints on the end.

## Nassi-Shneiderman diagrams

`umlcraft-nsd` holds structograms in the `.nsd` format of
[Structorizer](https://structorizer.fisch.lu) 3.32-35. In the app they are part of the
project, stored in `.ucraft` next to the UML diagrams; `.nsd` files are imported and exported.
Structorizer is GPL-licensed; the format and the way
Structorizer writes it were worked out from its XML schema, its user guide and the files it
writes, and none of its code is used.

- **Keywords.** The `structogram:` section of each `locales/*.yml` holds a language's parser
  keywords. `build.rs` of `umlcraft-nsd` reads these sections at compile time (with
  `serde-saphyr`) and generates the keyword table behind `Keywords`, a handle on one language
  (`all`, `english`, `by_code`, `code`, `name` …). English is required. A locale without the
  section uses English keywords. The 14 header attributes are fixed, in Structorizer's
  order, and `preWhile` must differ between languages, since it tells a diagram's language.
  Matching folds case beyond ASCII. The crate does not depend on rust-i18n.
- **Model.** A `Diagram` has the attributes of `<root>` (header: version, parser keywords,
  author, dates, licence; the root's own text, comment, colour, `type` program/sub/includable,
  `style` nice/abbr) and a `Sequence` of `Element`s. An element has a kind (instruction, call,
  jump, alternative, case, for, while, repeat, forever, try, parallel), its attributes and its
  branches (`qTrue`/`qFalse`, one `qCase` per case …). Every node keeps its attributes as an
  ordered list exactly as read and offers typed access on top (`text`, `comment`, `color`,
  `disabled`, `branch_colors` …). Texts are lists of lines, stored as `"line1","line2"` with
  doubled quotes (`text`). Setting an attribute a node lacks puts it where Structorizer writes
  it (`ElementKind::order`, `ROOT_ORDER`).
- **Reading** (`read`) uses quick-xml. Attribute values are unescaped but not normalized: a
  tab Structorizer wrote stays a tab, where an XML parser (Structorizer's too) would read a
  space. Unknown attributes are kept; unknown elements, wrong branches and other encodings
  than UTF-8 are errors with line and column. Elements nest at most `read::MAX_DEPTH` (200)
  levels: the one limit for files, edits (`edit`), the project (`Model::check`) and generated
  structograms. The reader keeps the open elements on a stack of its own instead of recursing,
  and laying out and drawing recurse once per level with small frames (each kind in a
  function of its own), so that the deepest diagram is read, laid out and drawn within a 1 MB
  stack in a debug build (`tests/deep.rs`).
- **Writing** (`write`) is done by hand, because Structorizer escapes differently from XML
  libraries (`&#34;`, `&#60;`, `&#62;`, `&amp;`, `&#10;`): the declaration, a tab per level,
  elements without branches on one line, branch tags on lines of their own, LF line ends and
  none after `</root>`. Empty sequences carry `color="ffffff"`, as in Structorizer's files.
- **New diagrams and elements** (`create`) get the attributes Structorizer gives them: the
  header of a fresh installation's GUI (its keywords `"until "` and `"while "` end in a space),
  `branch_colors` with one slot per branch, a parallel element's branch count as its text,
  the attributes of counting, traversing and free-text for loops.
- **Editing.** `path` addresses elements (odd paths) and sequences (even paths; `[]` is the
  body), places between elements (`Slot`), runs of elements in one sequence (`Span`) and what
  is selected (`Selection`). `edit` holds the changes as functions on a `Diagram` that return
  the selection afterwards: insert, remove, move (never into itself), shift up or down, text,
  comment, colour, disabling, case and parallel branches, the root's signature and kind. Each
  keeps the shape Structorizer writes: empty sequences carry `color="ffffff"`, a case has a
  line per branch plus its selector, a parallel element's text is its branch count, an empty
  element text is written as `text=""`, and a for loop's attributes are derived from its text
  as Structorizer derives them when it loads a file (checked against a file it saved,
  `fixtures/structorizer/for-headers.nsd`). Undo is the project's: the app hands each changed
  diagram to `Document::edit` (see "In the app" below). `clip` puts elements on the clipboard
  as a whole `.nsd` file, the form in which Structorizer puts a diagram there; other text
  pastes as one instruction.
- **Content form** (`content`). A project keeps only what a structogram says, not the file it
  came from: `normalize` drops the header (version, author, dates, licence, `origin`), unknown
  attributes and the parser keywords that equal Structorizer's defaults, and keeps the root's
  text, comment, colour, `type`, `style`, include list and namespace and each element's
  attributes. Keywords someone changed stay (`custom_keywords`), since Structorizer's parser
  reads the diagram with them. `to_file` makes a file of it again for the export: a fresh
  header (`Diagram::new`, user, date, `origin`) plus the kept keywords. With the `serde`
  feature the content form reads and writes as structured JSON (`records`); reading checks
  kinds, branch counts, colours and keyword names, and derives a for loop's attributes from its
  text instead of storing them.
- **Text metrics** (`metrics`). Structorizer measures with Java's logical font Dialog 12,
  antialiased with integer metrics: a line is as wide as its characters' advances summed and
  rounded, the bold title's widths are cut off instead. The font behind Dialog differs by
  platform; `tools/nsd-metrics/DialogMetrics.java` writes a table per platform
  (`src/metrics/dialog12-<platform>.txt`). Linux (DejaVu Sans) and Windows (Arial, whole-pixel
  advances, title lines 16 px apart instead of 17) are measured; Linux uses its own, every
  other platform the Windows table, Structorizer's most common one. A tab counts as a space,
  as Structorizer's XML parser reads it. The include list's box
  above the title uses a smaller font whose widths are not tabled: its height and caption
  width were measured in Structorizer's images and stand in each table (`includes`).
- **Layout** (`layout`) works in whole pixels, with the rules read off Structorizer's images
  (GUI defaults, syntax highlighting off): `measure` gives each element its natural size from
  the inside out, `place` its box. A box is given by its lines; neighbours share theirs.
  Texts get a padding of 20 and 13 px per line, the frame 20 around the body and 17 per title
  line. An alternative's head is `13 n + 39` high and wide enough that every line of the
  condition, with its padding, fits between the diagonals at its baseline; spare width goes to
  the TRUE branch. Case columns are as wide as their contents or labels plus 10, spare width
  to the last; with more than 8 branches a branch of one simple element is turned by 90°
  where that is narrower. Loops have a bar of 19 and a head or footer; try elements rows of
  33 with bodies indented 20 (catch 40); parallel elements bands of 20. A sequence's last
  element takes spare height, a structured one hands it to its branches. Every element box
  has its path (element and branch indices); `Layout::hit` tells what a click selects and
  `Layout::slot_at` where a drop goes.
- Where the texts in triangular heads sit (an alternative's condition, a case's
  discriminator) follows no rule we found; a fit to Structorizer's positions puts them within
  a few pixels. Lines are exact.
- **Drawing** (`draw`) turns a layout into areas, 1 px lines and texts, fills first. Colours
  are roles (`Ink`) so that a painter can use its theme, except the elements' and branch heads'
  own colours. The hatching of disabled elements repeats Structorizer's 5×10 pixel tile from
  the image's origin. `svg::render` writes it as an SVG image as large as Structorizer's PNG
  export; the app rasterizes it with `png::from_svg` like UML diagrams.
- **In the app** (`umlcraft-app/src/nsd`), a structogram opens like a diagram, on the same
  canvas (`DiagramCanvas`), with its zoom, panning, grid and zoom pill. `MainView` keeps an
  `NsdView` per structogram shown and hands the one shown to the canvas
  (`show_structogram`). `NsdView` has no element of its own: it is the structogram's editor
  (selection, dragging elements, the context menu's entries, commands, export). The
  canvas passes it the left mouse in diagram pixels, the context menu and, under the key
  context `NsdView`, the structogram's commands (`nsd::bind_actions`); a press on no element
  pans. `NsdView` reads the structogram from the model and changes it only through
  `Workspace::edit_structogram` (one `Document::edit` with the whole changed diagram), so
  structograms share the project's undo history; after an undo the selection is kept only if
  it still fits. The ribbon's diagram tab becomes a structogram tab (insert by kind, colour,
  disabling, branches, `.nsd` export), enabled by what the selection allows (`Allowed`).
  `nsd/paint.rs` paints `draw`'s primitives with GPUI, sharp at any zoom: areas and
  axis-parallel lines as quads over whole pixels, slanted lines as strokes between pixel
  centres, the hatching as clipped lines, texts shaped by GPUI at the baseline the SVG uses.
  GPUI cannot turn text, so turned case labels are outlines usvg flattens from the system
  fonts, cached per text. Selection and the place a drag would drop to are painted over it
  and never reach an export; the image export stays the SVG (`svg::render`) in the light
  colours. Text, comment and whether an element is disabled, or the root's signature,
  comment and kind, are edited in the floating properties panel (`nsd/properties.rs`,
  `NsdProperties` inside `PropertiesPanel`), which shows them while something of the
  structogram shown is selected and the model tree has not selected anything else since
  (`NsdView` makes the structogram the workspace's selected element). Typing changes the
  structogram at once (`NsdView::set_text`, `set_comment`, which keep the selection); what is
  typed into one field in a row is squashed into one undo step (`Document::squash_since`), and
  with the insertion of the element it was typed for: inserting puts an element with its
  default text in at once and asks the panel (`EditText`) for the cursor, with the first `?`
  selected. Double click and Edit put the cursor there too; Shift+Enter and Ctrl+Enter give
  the keys back to the canvas. In the dark theme the structogram takes the diagrams'
  colours. Opening a `.nsd` (menu, command line, system, recent files) starts a new unsaved
  project holding just that structogram, offered for saving as `<name>.ucraft` next to it;
  *Import › Structogram* adds `.nsd` files to the open project, *Export › Structogram* writes
  the one shown.
- **From source code** (`umlcraft-nsd-code`; `java`, `csharp`, `python`, `cpp`): a Java, C#,
  Python or C++ file is read and parsed by the base of the class import (see "Source import":
  `SourceLanguage`, `source::read`, `parse_tree`; C and headers with the C++ grammar, C# and C++
  with only one branch of each `#if`, the first unless it is `#if 0`). A `Source` holds that `SourceTree`
  (`Source::new`, `Source::parse` as a shortcut, `Source::tree` for `umlcraft_reverse::lower`),
  so one parse can give a file's classes and its methods' structograms; a method's
  documentation is the diagram's comment, found and cleaned by `comment::documentation` (or the
  docstring) as for its operation. `Source::methods` lists
  methods and constructors with a body (nested types included, not classes inside methods) with
  their signatures as written, in C# also finalizers, operators (`op_Addition`), the accessors
  of properties, indexers and events as .NET names them (`get_Count`, `set_Item`) and the
  top-level statements as `Program.Main`; in Python the functions of the module (without a
  class), methods without `self`/`cls` in the title, the docstring as the diagram's comment, and
  the code of the module as `__main__`; in C++ free functions, methods defined in the class or
  outside it (grouped as written, `shop::Cart`, without template arguments), constructors with
  their initializer list as instructions, destructors, operators and templates;
  `Source::diagram` builds one with the elements of `umlcraft-nsd` (`edit::new_element`, which
  gives each element the keywords and defaults the editor gives it), and `Source::diagrams`
  the ones of several methods, finding the file's members once. Each language reads its own
  nodes and hands the parts to a shared builder (`core`: comments, conditions and loops, the
  cases of a switch, the parts of a try), which a `Grammar` tells the node kinds that differ.
  A structogram nests at most `umlcraft_nsd::read::MAX_DEPTH` deep, as a file holds it (the
  editor's rule): a deeper method gives none (`Unbuilt::TooDeep`). Every nested list of
  statements goes through `Builder::statements` (and each Python `elif` through
  `Builder::deeper`), which stops reading at twice that depth; the diagrams are built on a
  thread of their own with a stack that holds that much, so a pathological body (thousands of
  nested blocks, an `else if` chain of thousands) neither overflows the stack nor takes long
  (`tests/deep.rs`, on a 1 MB stack). Other walks over method bodies keep explicit stacks.
  The four languages give the same structogram for the same method (`tests/parity.rs`
  compares C#, Python and C++ with Java, differences on purpose in
  `tests/parity_deviations.txt`). Texts are written as structograms write them (`pseudo`): no
  types (the root is `name(a, b)`, a declaration without a value has no element), assignments as
  `x := value` (`total += a` as `total := total + a`, `i++` as `i := i + 1`), no `;`;
  expressions and conditions stay as in the code, conditions without their outer parentheses and
  ending in `?` (`a > 0?`, also a case's discriminator and a loop's condition); a returned value
  reads `gib x` (`return;` stays `return`). `f(x)` and `this.f(x)` are calls, other statements
  instructions (in Python and C++ only calls of functions the file declares or defines, and
  `self.f(x)`/`this->f(x)`, so that `print(x)` and `printf(x)` stay instructions); an expression
  body (`=> a + b`) is a `return` or, where nothing is returned, a statement. A for loop that
  counts one variable by a constant step is a counting loop (`for i := 0 to n - 1`, `by 2`),
  `for (T x : c)` a traversal (`foreach x in c`), Python's `for i in range(a, b, s)` a counting
  loop with a constant step, C++'s `for (auto& x : c)` a traversal; Structorizer reads both with
  the attributes we write. Any other for loop becomes its initialization and a while loop with
  the update at the end of its body; without a condition, and `while (true)`, it is an endless
  loop. `switch` becomes a case element: labels sharing a body are joined, the default goes last
  (`%` without one), a case that runs on gets the following statements copied (Java only: C#
  forbids it, so a C# case never runs on), and a switch expression's values (C#'s arms too, `_`
  as the default, `throw` as a jump) are assigned or returned where the expression stood.
  Several catches become a case on the exception's type, C#'s `when` filters in its labels.
  Python's `elif` chains are nested alternatives, `match` a case element (`case _` the default,
  a `break` there leaves the loop around it), `with` assigns its contexts like C#'s `using`, and
  the `else` of a loop follows it, the `else` of a `try` ends the try block (both named in the
  report). C++ declarations assign whatever form they take (`int x(1)`, `int x{1}`,
  `Foo f(a, b)` as `f := Foo(a, b)`, and so a class with one argument:
  `std::vector<int> v(10)` as `v := std::vector<int>(10)`), the initialization in `if (init; c)` comes before the
  alternative, and `catch (...)` is a label. Comments go to the element of the next statement,
  or of the one they end on. What has no element is kept as near as possible (`continue` and
  unreadable code as red, disabled instructions, a `synchronized` or `lock` body in place with
  the lock as a comment, a `using` resource assigned with `using` as a comment, `yield` and
  `goto` as written, a `break` before the end of a case as a jump, which a structogram reads
  as leaving a loop; labels and local functions left out) and named in the `Report`.
  `tests/snapshots.rs` holds every fixture method as a readable tree;
  `tests/structorizer_structure.rs` compares the nesting with Structorizer's own import of the
  same files (with `UMLCRAFT_NSD_REFS`), the deliberate differences listed in
  `tests/structorizer_deviations.txt`; the `nsd-import` example runs a whole source tree. The
  comparison covers Structorizer's C import too (`tests/fixtures/cpp/Plain.c`, with
  `UMLCRAFT_NSD_REFS`). Structorizer has no C# or Python import to compare with; besides the
  parity test, the example ran over Newtonsoft.Json (951 files, 8438 methods), requests and
  httpx (97 files, 1745 functions), and leveldb and yaml-cpp without its bundled googletest (232
  files, 2546 functions; 17 places tree-sitter cannot read, such as calls through member
  pointers), and Structorizer read the diagrams back as written (apart from its own keywords
  `input`/`output`, which it capitalizes).
  In the app the source import makes them, next to the classes (see "Source import"); each
  shows its report in a bar at the bottom of its view.

Every file Structorizer 3.32-35 wrote that we have reads and writes back byte for byte. The
tests check our own diagrams, one feature each, as Structorizer saved them
(`tests/fixtures/structorizer`), and a snapshot of a new diagram with every kind
(`tests/fixtures/new`, `UPDATE_SNAPSHOTS=1` rewrites it). With `UMLCRAFT_NSD_REFS` pointing at a
folder of further reference files kept outside the repository (Structorizer's samples and
Java imports, our measuring diagrams, a file saved by Structorizer's GUI on Windows, which
is byte for byte the Linux one; 258 files), `reference_files_round_trip` checks those too,
and `structorizer_drawing` draws all diagrams Structorizer can draw (389), rasterizes them with
resvg and compares their straight lines with Structorizer's PNG exports (`plain/…`, exported
with the GUI's settings and highlighting off); with the Windows table it does the same for the
exports made on Windows (`windows/…`, 187). Differences we understand are listed with their
reason in `tests/structorizer_deviations.txt`. Snapshots of the fixtures' layout and of one
SVG (`tests/drawing.rs`) guard the rest. `cargo run -p umlcraft-nsd --example nsd-svg --
FILE.nsd` draws a file.

## Entity-relationship diagrams

ER diagrams are a diagram kind of the project like the UML ones
(`DiagramKind::EntityRelationship`): their elements live in the model tree, they open as tabs
of the main window and are edited on the same canvas, with the same undo, clipboard, export
and file. Each diagram has a notation, Chen, IE (crow's feet) or IDEF1X (see "IE and IDEF1X"
below); the model is the same for all three. Entities (also weak and associative ones), attributes (keys, partial keys, derived,
multivalued, composite), relationships (binary, n-ary, identifying, with attributes) and
generalization (IS-A), with `[min,max]` on the lines read look-across (`[1,1]` at `Kunde` on
`Kunde – bucht – Ticket`: every ticket has one customer). A Chen diagram can read them at the
entity instead (`DiagramProps::look_here`): `(min,max)` of how often each instance takes part,
`(0,n)` at `Kunde` there. The model keeps look-across; between two entities the value read at
one is the other's cardinality, so the diagram only swaps the ends (`er::shown_cardinality`,
`er::set_shown_cardinality`); for one or three and more entities it does not follow from the
cardinalities and is kept on its own (`ErParticipationProps::look_here`). With
`DiagramProps::ratios` a Chen diagram shows Chen's ratios instead, the maximum of each
participation's look-across cardinality alone (`1` at `Kunde`, `n` at `Ticket`: 1:n; `[0,m]`
gives `m`, `[1,q]` gives `q`, `[0,3]` gives `3`), ignoring `look_here`; typing a number or a
letter (`1`, `n`, `m`, `q`) sets the
maximum and keeps the minimum, lowered to the maximum if it is above
(`Cardinality::from_ratio`). `er::CardinalityReading` says which of the three a diagram
shows. The shapes are Chen's as draw.io draws them; the text and lines follow UmlCraft's
canvas. `umlcraft-erm-sql` makes such diagrams from SQL dumps and writes them back as SQL.

- **Model** (`umlcraft-model/src/er.rs`, element kinds `erEntity`, `erAttribute`,
  `erRelationship`, `erIsA`, `erParticipation`, `erSubtyping`). An entity has `weak`,
  `associative` and its `physicalName`; an attribute its `key` (primary or partial),
  `derived`, `multivalued` and the database properties named as in Astah's ER model
  (`physicalName`, `datatype`, `lengthPrecision`, `notNull`, `defaultValue`, `check`; kept,
  not drawn), and `autoIncrement` and `virtualColumn` (a derived column computed when read);
  an entity's `checks` (conditions on its rows) and `indexes` (name, column names,
  `unique`); a relationship `identifying` and its foreign keys' `onDelete` and `onUpdate`
  (`ErAction`: cascade, set null, set default, restrict, no action); an IS-A `total` and `disjoint` (none, d, o). An
  `erDomain` is a named column type in a package, not drawn: `datatype`, `lengthPrecision`,
  `values` (an enumerated type), `notNull`, `defaultValue` and `check` (on `VALUE`); a column
  names it as its `datatype`. An attribute is
  owned by what it describes (an entity, a relationship or, composite, another attribute), so
  deleting the owner takes it along; its line is an edge showing the attribute, drawn from
  the owner, like a containment line. A participation is owned by its relationship (or
  associative entity) and refers to it and the entity (`cardinality`, `role`, `total` for the
  double line); a subtyping is owned by its IS-A and refers to it and the entity, the first
  one is the `supertype`. Both ends are strong references: deleting either deletes the line.
  `Cardinality` has a minimum (a number or `*`) and a maximum: a number or "many" named by a
  letter (`CardinalityMax::Many(char)`): `n`, `m` for the second "many" side of a
  relationship, any other ASCII letter where more are told apart (`n`, `m` and `p` in a
  ternary relationship, `[0,p]` and `[1,q]`). It is written `[0,n]` and read also as `0..*`,
  `1`, `*` (`*` as the maximum is `n`); a letter is read in either case and kept in
  lowercase, as `N` has always been `n`. The file stores the text, so a new letter needs no
  change of the format. Wherever only "many" counts (crow's feet, IDEF1X's `P`, SQL), every
  letter is `n`; the `.asta` export writes it as `*`, so the letter does not survive Astah.
  The file format went to version 5 for these kinds and to 6 for the IE and IDEF1X
  properties (no migration needed; older versions refuse the newer files).
- **Connecting** (`notation/src/er.rs`). The palette has one line tool, `erLine`; what it makes
  follows from its ends (`joins`): an attribute and what it describes (the attribute moves
  under its owner), a relationship or associative entity and an entity (a participation with
  `[0,n]`), an IS-A and a plain entity (a subtyping). Unfinished diagrams are fine (a
  relationship with one entity, an IS-A without subtypes); what contradicts itself is refused
  with a message in the UI's language: an attribute that already has an owner, a second weak
  entity at an identifying relationship, pairs that cannot be joined. `add_attribute` gives an
  owner a new attribute above it, joined by its line (the canvas's "Add attribute").
- **Drawing** (`scene::layout_er`, `draw`). Rectangle (a second frame inside for weak
  entities), rectangle with a rhombus (associative), ellipse (dashed when derived, a second
  one inside when multivalued, the name underlined for a key and dotted for a partial key),
  rhombus (a second one inside when identifying), triangle (`Outline::Triangle`) with "IS-A"
  and `d` or `o`. A line whose end lies on the box of such a figure but outside it, as routed
  lines' ends do, goes on straight to the figure's outline (`Outline::reach_in`). Names wrap and the box grows to fit them. A total participation and the
  supertype line of a total IS-A are double lines (`EdgeShape::double`,
  `draw::double_line`); a participation shows its cardinality and role at the entity, placed
  and dragged like an association's multiplicity and role.
- **Layout** (`er_layout`), for "Arrange" and the SQL import. Entities, relationships and
  IS-As form the core graph. Each core node keeps the same room for its attributes on all
  sides (in Chen rounded to whole double grid steps, so a corner on the grid puts the middle
  on it). The core nodes are placed by `stress::solve`: lines ask for room for their widest
  label (at least 60), an IS-A stands below its supertype and above its subtypes (hard
  separations), and in IE and IDEF1X a referenced table (the "one" side) comes before the
  tables that refer to it as a weak order of the middles only, so that a child can stand
  beside its parent and a junction table between its two parents. In Chen a relationship
  between two entities is no stress node: it goes in the middle of the gap between them,
  several between one pair side by side; ternary and recursive ones and IS-As are nodes.
  Stress starts from the layers down the direction, across it and from a deterministic
  classical scaling; `line_up` then puts lines within 45° of an axis onto it and the
  subtypes of an IS-A into a row where the order still holds and nothing gets more tangled;
  the least tangled result wins (a smaller picture only when 10 % smaller, its aspect only
  above 800 px). Wide empty bands close to 60, parts no line joins are shelf-packed,
  `tidy_boxes` removes overlaps on the grid (with `push_apart` behind it), and a lone
  relationship between two entities in one row or column snaps into it. Arrange tries
  several plans (`plans`), each laid out in full inside `Tx::try_out`: the plain one above;
  a folded one, where two nodes joined through a third (no IS-A) want to be only 0.75 times
  as far apart as along the two lines, so that chains turn corners; in IE and IDEF1X one
  whose order and starts run across the direction. In these two `line_up` also moves boxes
  in each other's way along a row apart, and `straighten_lines` at the end moves a row or
  column (a node with all that straight lines join it to along that axis) by up to 30 px
  where that makes a line straight, the rooms stay clear and no other line leaves the band
  within 20° of an axis. Last the layers of the first ER layout (relationships and IS-As as
  layers, room on the sides lines leave free). The cost of a plan is its `quality::score`
  plus 20 for each thing covering another (`overlaps`); a later plan must beat the best so
  far by 2 % and half a point, so the plain one, which follows the direction asked for most
  closely, keeps near ties. Up to 80 core nodes (in IE and IDEF1X 30 tables, as each try
  routes every line) all are tried; above, the plain one is taken.
  Before attributes are placed they wait on their owner's middle, so where they were does
  not change where labels go and arranging again gives the same picture. IE and IDEF1X lines
  are routed at right angles (`autoroute::route_lines`), with the crow's feet on the sides
  the tables face; Chen keeps straight lines. Notes and free texts the arranged block would
  cover move into a row below it (`clear_others`). Attributes then go around their owner, keys
  first: rows of four above and below, columns of three at the sides, 30 px away, the free
  sides first and further out ring by ring; one that would cover a node, a line or a label
  slides along its side, moves out or takes the nearest free place around its owner, and
  when a label moved onto an attribute, the attributes are placed again. Lines are straight;
  several lines between the same two nodes get a waypoint each, as does a line drawn
  between two nodes another line already joins (`spread_new_lines`, from
  `autoroute::route_new_lines`), such as the second participation of a recursive
  relationship. A line that would run
  through another entity, relationship or IS-A (one that skips a layer passes a node there)
  goes around it (`detour`): one bend beside the middle of a side of the node or two along
  that side, halfway into the gap to the next node (at least 20 px, at most 30); of the eight
  ways the one passing the fewest other nodes, then the shortest with 120 px added for each
  line it crosses (twice that for one it would run on top of), node after node; bends that
  can go without passing a node or crossing more lines go afterwards. A spreading waypoint
  that fell into a node moves out to its nearer side, so parallel lines pass on both sides. A
  self-reference in IE and IDEF1X goes round the first corner of its table (top right, top
  left, bottom right, bottom left) where the loop and its labels keep clear of the other
  nodes (`place_loops`). Everything ends on the 10 px grid from (20, 20). `overlaps` lists
  what still covers what, lines through nodes included (the tests require none, the SQL
  fixtures in all three notations).
- **App.** The ribbon's diagram tab offers the palette (entity, weak and associative entity,
  the attribute kinds, relationship, identifying relationship, IS-A, the line, notes). The
  properties panel has the switches of each kind (for a Chen diagram how it shows the
  cardinalities: `[min,max]`, `(min,max)` at the entity or `1 : n`), the key, the database
  properties, and for a participation its cardinality, role and total participation; the
  canvas's context menu sets a participation's cardinality (`[0,1]`, `[1,1]`, `[0,n]`,
  `[1,n]`; with ratios `1`, `n`, `m` and the shown letter if it is another) and total
  participation and adds an attribute to an
  entity, relationship or attribute; a double click on a cardinality or role edits it in
  place. The sample project has a "Database"
  diagram. File › "Import SQL dump as ER diagram …" (`sql.rs`) reads the dump in the
  background, asks in a small dialog for the dialect (the detected one preselected), the
  attributes (all, keys only, none) and, if there are several, the schemas, and imports into
  the project as one undo step: a package named after the database with an ER diagram, which
  opens. The counts go to a notice; tables without a primary key, placeholder entities and
  statements that could not be read are listed in a message. File › Export › "ER diagram as
  SQL …" (and "As SQL" in the ribbon's tools tab, on an ER diagram) asks for the dialect,
  the one the diagram's package was imported from preselected (`imported_dialect`), then
  for the file.
- **Elsewhere.** The MCP tools know the kind (`entity_relationship`), create a diagram in a
  notation (`create_diagram`'s `notation`), switch it and set the ER properties with
  `update_element`, and add columns with `add_member` (`name : TYPE(length)`, `key`);
  `get_diagram` lists the tools of the diagram's notation. The `.asta` import and export
  carry Astah's ER models (see their sections).

### IE and IDEF1X

- **Model.** `DiagramProps` has `notation` (`ErNotation`), `erDisplay` (all columns, keys,
  the name; Astah's display level) and `physicalNames` (Astah's physical model), all skipped
  when default. A foreign key column is an `ErAttribute` of the child with `foreignKey`, a
  weak reference to the relationship or subtyping it comes from, so SQL dumps and Astah keep
  their real column names; Chen leaves such columns out. `unique` is a column's `UNIQUE`, an
  IS-A's `discriminator` a weak reference to an attribute of the supertype; `total` is
  Astah's "complete", the child of an identifying relationship is `weak` (a dependent
  entity).
- **Drawing** (`scene`, figure `ErTable`). The name above the box (centered inside when only
  the name is shown), primary key rows above a divider, the others below, compartments
  `ErKeys` and `ErColumns` for hit tests and new rows; `(FK)` after foreign key columns,
  aligned in a column (`ER_COLUMN_GAP`, `ER_FOREIGN_KEY_GAP`); rounded corners for weak
  entities. As in Astah, the node's bounds include the name band (`er_name_band`), so lines
  end above the name, and the name stands at its top. A column typed by a domain shows the
  domain's datatype and length (`er_resolved`), one of an enumerated type its name. A binary relationship without attributes of its own is one edge on the
  `ErRelationship` from the parent (the "one" side) to the child, dashed when it is not
  identifying and the parent is optional; its participations stay in the model and give the
  ends: IE markers for one, zero or one, one or more, zero or more; IDEF1X a diamond at an
  optional parent and a dot at the child with `P`, `Z` or a number. Other cardinalities keep
  their text. An IS-A is the subtype symbol (IE: a half circle on a bar with a cross when
  complete; IDEF1X: a circle over one or two bars) with the discriminator beside it;
  attributes are rows, not nodes.
- **Editing** (`notation/src/er.rs`). `palette::diagram_palette` gives IE and IDEF1X the
  tools identifying, non-identifying, many-to-many and subtype instead of `erLine`. Drawing
  one from parent to child creates the relationship, both participations (parent `[1,1]`,
  child `[0,n]`, many-to-many `[0,n]` both) and the edge, and copies the parent's primary key
  into the child as foreign key columns, into its key when identifying; a subtype line
  copies the supertype's key into the subtype's key. `set_identifying` moves those columns
  into the child's key or out of it; the child is weak while some identifying relationship
  keys it (a child with two identifying parents stays weak while one is left). Deleting a
  relationship leaves `weak` as it is: in Chen it is the user's to set. `set_notation`
  converts a diagram in one `Tx`: Chen →
  IE/IDEF1X removes the attribute nodes and their lines and replaces each binary
  relationship node and its two participation edges by one edge; the way back puts the
  relationship node between its entities (beside the entity, with both lines spread apart,
  for a relationship of an entity with itself) and the attributes around their owners with
  `er_layout`'s attribute pass. Entities and IS-As keep their places. Showing an element on
  an IE or IDEF1X diagram follows the notation too: attributes are not shown, and a binary
  relationship is shown as its line (`palette::show_element`). `parse_column` reads a
  row typed into a table (`name : TYPE(length)`).
- **App.** The ribbon's diagram tab has a Notation group; the properties panel of an ER
  diagram the notation, and in IE and IDEF1X what the tables show and physical names; a
  column's properties show `unique` and the relationship its foreign key belongs to. A double
  click below a table's last row adds a column. The sample project has "Database (IE)", a copy
  of "Database" in IE. The SQL import's dialog offers the notation.

### SQL import

`umlcraft-erm-sql` turns a dump of `mysqldump`, `mariadb-dump`, `pg_dump` (plain format) or
SQLite's shell (`.dump`, `.schema`) into ER elements of the model. Its rules are written down in the comments of `map.rs`.

- **Dialect** (`dialect`): the dump tools' header in the first 2 KB, else what stands
  outside comments: `ENGINE=` or `AUTO_INCREMENT` mean MySQL, `PRAGMA`, `AUTOINCREMENT`,
  `sqlite_…`, `WITHOUT ROWID` or `STRICT` SQLite, other backticks MySQL, else PostgreSQL; the database's name from
  mysqldump's header line. `read` refuses `pg_dump`'s archive format and compressed files.
- **Splitter** (`split`): statements from bytes, because data may be binary and need not be
  UTF-8 and lines may be megabytes long. It knows strings (backslash escapes in MySQL and in
  PostgreSQL's `E'…'`), quoted names (SQLite's `[name]` too), `--`, `#` and `/* */` comments, MySQL's and MariaDB's
  version comments (their content is code; MariaDB's sandbox line is dropped), `DELIMITER`,
  `$tag$` bodies, SQLite's triggers (up to `; END;`), the data after `COPY … FROM stdin;` and
  the commands of psql (`\…`) and SQLite's shell (`.…`).
- **Parser** (`parse`, `ir`): its own small tokenizer instead of a full SQL parser, because
  only a few statements matter and a dump's many options must not cost a table. It reads
  `CREATE TABLE` (columns with their type as written, NOT NULL, default, MySQL's `ON UPDATE`,
  comment, generated; inline and table keys and references; `PARTITION OF`), `ALTER TABLE …
  ADD` keys, references and columns, `CHECK` on columns and tables, MySQL's `KEY`/`INDEX`
  lines, `CREATE [UNIQUE] INDEX` on plain columns (indexes and unique keys keep MySQL's prefix
  lengths, `body(100)`), `CREATE DOMAIN` and `CREATE TYPE … AS ENUM` (`Schema.types`),
  `ATTACH PARTITION`, `COMMENT ON TABLE | COLUMN | TYPE | DOMAIN` (not on a view's columns),
  `USE`/`CREATE DATABASE` for the name and `CREATE VIEW` (older mysqldumps write a
  placeholder table for each view first). A default is kept as SQL: a string in single
  quotes, without its introducer (`_utf8mb4`) or cast. Everything else is counted by its
  first words; what cannot be read becomes a `Problem` with its line and costs only itself.
  SQLite's own tables (`sqlite_…`) and those of its virtual tables are left out; names there
  and in MySQL are matched without case.
  A statement that is not UTF-8 is read as Windows-1252. Partitions are folded into their
  parent.
- **Mapping** (`map`): junction tables (key = two or more foreign keys, not referred to)
  become relationships between the tables they join, with their other columns as
  attributes; a table whose key is a foreign key plus columns of its own a weak entity with
  an identifying relationship and partial keys; every other table an entity named with a
  capital first letter (schemas other than `public` in front). Foreign key columns are not
  attributes, they are the relationships: `[1,1]` or `[0,1]` (nullable) at the referenced
  table, `[0,n]` or `[0,1]` (unique) at the referencing one; a junction table's second end
  is `[0,m]`. A relationship is named after
  the foreign key column without `_id` and the like, "hat" if that only repeats the target
  table; a self reference carries a role. A missing target becomes a placeholder entity.
  Columns keep the table's order, foreign key columns included, since a primary key follows
  it. Domains and enumerated types become `erDomain`s of the package, and columns of such a
  type name them; `CHECK`s become the column's `check` or the entity's `checks`, indexes the
  entity's `indexes` (except one that only repeats a foreign key's columns, which MySQL makes
  on its own), a `UNIQUE` of several columns (or of a column's start only) a unique index.
  An attribute's default loses its quotes where it reads back as the same string (`'A1'` →
  `A1`, but `'007'`, `'(none)'`, `'NULL'` and `''` keep them) and where it is a number of a
  numeric column (mysqldump's `'0'`); MySQL's `ON UPDATE` follows it, as MySQL Workbench
  shows it (`CURRENT_TIMESTAMP ON UPDATE CURRENT_TIMESTAMP`).
  Options: all attributes, keys only or none, and the schemas to take. The `Report` counts
  tables, entities, relationships, attributes and skipped statements and lists hints and
  problems. `map` creates a package named after the database (or the file) with an ER
  diagram of the same name, in a `Tx`, so the app's import is one undo step; `import` also
  lays it out with `er_layout`.
- **Tests.** The test schema (every import case, `tests/fixtures/schema`) as dumped by MySQL
  8.4 and 9.7, MariaDB 11.8 and PostgreSQL 16 and 17.6, three dumps each (without data, with
  data, with routines): the splitter finds as many statements as the prototype the rules
  were checked with, every dump gives the expected table (`tests/expected/*.md`, the form of
  the specification), the sources give the same, the laid-out result passes the model's
  check, has no overlaps and survives the file format, and its picture stays as it is
  (`tests/snapshots`, `UMLCRAFT_ERM_BLESS=1`). With
  `UMLCRAFT_ERM_REFS`, `tests/corpus.rs` imports Sakila, Pagila, Employees, Chinook and
  Northwind (27 dumps, outside the repository for their licences) and compares them with the
  prototype's results. `cargo run --release -p umlcraft-erm-sql --example sql-import --
  DUMP… [--attributes keys] [--out DIR]` prints counts, size, overlaps and times (a 40 MB
  dump of INSERTs reads in well under a second) and writes `.ucraft` and SVG.

### SQL export

`umlcraft_erm_sql::ddl(model, diagram, dialect)` writes the entities, relationships and
IS-As an ER diagram shows (in any notation) as SQL for MySQL/MariaDB, PostgreSQL or SQLite; `Ddl`
counts the tables and foreign keys and lists what it `left_out`.

- **Tables.** An entity is a table named by its physical name, else its name (`schema.table`
  becomes a schema of its own in PostgreSQL, created first). Attributes are columns, a
  composite attribute's parts instead of it; a multivalued one has no column. Types and
  lengths go together again as the import took them apart (`int(10) unsigned`,
  `timestamp(3) without time zone`); no type is `varchar(255)`. Keys and partial keys make
  the primary key and are `NOT NULL`. A default in single quotes is a string; without them,
  numbers, MySQL's `b'0'`, keywords (`CURRENT_TIMESTAMP` …) and expressions (parentheses, a
  cast, brackets) stay as they are, anything else becomes a string. MySQL gets a literal
  default of a `text`, `blob`, `json` or spatial column and an expression other than the
  current time in parentheses, and its zero dates are left out (strict mode refuses them);
  MySQL's `ON UPDATE` goes to MySQL only. PostgreSQL's `nextval(…)` of the dump's own
  sequence becomes an identity column, which is an integer type there (`bigint` for MySQL's
  `bigint unsigned`). A derived attribute with an expression (the import keeps a generated
  column's expression as its default) is a generated column. Comments go inline in MySQL and
  as `COMMENT ON` in PostgreSQL. Names are quoted only where they must be: not plain, a
  reserved word of the dialect (all of MySQL 9.7's and MariaDB's; PostgreSQL 16's reserved
  and type or function names, `keywords`), and in PostgreSQL with capitals. A column's
  `check` and the entity's `checks` are `CHECK`s, its `indexes` `CREATE [UNIQUE] INDEX`
  statements after the tables, with MySQL's prefix lengths in MySQL. MySQL keys `text` and
  `blob` only by their start: in a key, unique constraint, unique index or reference such a
  column becomes `varchar(255)` or `varbinary(255)`, in a plain index it is indexed by its
  first 255 characters; an index of a JSON column is left out there. Index names do not
  repeat each other, and in PostgreSQL, where indexes and tables share a namespace, no
  table's name.
- **Domains.** The `erDomain`s in the packages of the shown entities and the packages around
  them that a column names go first: PostgreSQL gets `CREATE TYPE … AS ENUM` or `CREATE
  DOMAIN`, MySQL the domain's type (`enum(…)`), `NOT NULL`, default and check in each column
  (`VALUE` → the column's name). A MySQL `enum` column becomes a PostgreSQL type
  `{table}_{column}`.
- **Dialects** (`translate`). The import names the dialect of a dump in the package; SQL for
  the other family (MySQL/MariaDB ↔ PostgreSQL) translates types by table (`datatype`:
  `tinyint(1)` → `boolean`, `bytea` → `longblob`, `blob` → `bytea`, `timestamp with time
  zone` → `timestamp`, `double` ↔ `double precision` …); a drawn diagram (no dialect) keeps
  names both know.
  Conditions are translated where that is safe (`= ANY (ARRAY[…])` → `IN (…)`, casts and
  `~~` → `LIKE` to MySQL, backticks and `_utf8mb4` introducers to PostgreSQL); a condition
  that keeps something foreign outside its strings is left out (`LeftOut::Check`), and a
  generated column for the other family becomes a plain one (`LeftOut::Generated`).
  Defaults: `0`/`1` of a `tinyint(1)` are `FALSE`/`TRUE`; keywords and expressions are
  translated (`default_expression`: the current time with the column's precision in MySQL,
  `curdate()` → `CURRENT_DATE`, `uuid()` ↔ `gen_random_uuid()`, introducers go) or left out
  where the other family has nothing like them (`ARRAY[]`, other functions), as are
  PostgreSQL's `infinity` in MySQL and MySQL's zero dates. A foreign key column takes the
  type of the column it references.
- **SQLite** has a few rules of its own. Foreign keys stand in `CREATE TABLE`, as nothing can
  add one later. A counted column is `integer PRIMARY KEY AUTOINCREMENT` and must be the whole
  key; from SQLite, a key of the type `INTEGER` that references nothing counts elsewhere too,
  as it does there without saying so. Its types are any words, whose affinity decides: a dump
  of another dialect gets `integer`, `real`, `text`, `blob` and the like (`interval` would be
  an integer), and a type of SQLite no server knows becomes the one of its affinity; `integer`
  and `real` have 64 bits there. Enumerations are `text` with a `CHECK`, comments SQL comments,
  expressions as defaults stand in parentheses. SQLite refuses a table whose condition calls a
  function it does not have, so conditions from elsewhere may use only a list of them
  (`SQLITE_CALLS`). Names in conditions are quoted for the target (`with_names`), and
  `active IN (0, 1)` of a `boolean` is left to PostgreSQL's type.
- **Foreign keys** come last as `ALTER TABLE … ADD CONSTRAINT`, so the order of the tables
  does not matter. Foreign key columns the model has (from a dump, Astah or the IE and IDEF1X
  tools) reference the columns of the other table they are named after (`gate_nummer` →
  `nummer`, keys first), else its key in order; a referenced set that is not the key gets a
  `UNIQUE`. Without such columns, a binary relationship puts new ones into the table across
  from the side with `[x,1]` (look-across), named after the parent's role, else the
  relationship when the two tables share several or it is a self-reference, else the parent
  table (`kunde_id`); required when that side's minimum is 1, in the key when identifying or
  when a one-to-one child has no key of its own, `UNIQUE` for one-to-one. A relationship of
  more than two entities, one with attributes, a many-to-many one and an associative entity
  are tables of their own whose columns reference each entity and make the key (unless an
  associative entity has one). A subtype references its supertype, with the supertype's key
  as its own when it has none.
- **Tests.** Each of the five fixture systems goes dump → ER → SQL → ER and gives the same
  model again (`tests/ddl.rs`), types, conditions, uniqueness, indexes and domains included;
  PostgreSQL to MySQL, MySQL/MariaDB to PostgreSQL and all three to SQLite give the same
  tables, keys and relationships. A drawn Chen diagram without foreign key columns gets each kind of foreign
  key (`ddl::tests`), and the SQL reads back without a problem. `tests/fixtures/export` holds
  what servers refuse unless the export takes care (a mysqldump of MySQL 9.7 and a schema in
  pg_dump 16's form: `tinyint(1)`, `bigint unsigned AUTO_INCREMENT`, string defaults that
  look like numbers, keywords or expressions, expression defaults, a zero date, `ON
  UPDATE`, reserved names, keys and indexes on `text`, prefix lengths, an index named like a
  table, checks with strings, a comment on a view's column); `tests/ddl.rs` checks its SQL
  for each dialect; `sqlite.sql` there is what only SQLite declares, written for all of them.
  Our parser takes SQL the servers refuse, so the CI job "SQL on real
  servers" writes the SQL of every fixture system and of the export cases for each dialect
  (`--example sql-export -- --out DIR DUMP…`) and loads it into MySQL 8, PostgreSQL 16 and
  SQLite.
  Locally, a MySQL started on its own (`mysqld --initialize-insecure` into an empty folder,
  then on another port) takes `DIR/*-MySql.sql`; with `UMLCRAFT_DDL_OUT=DIR` the tests of
  `tests/ddl.rs` write their SQL there as well.

## Requirement diagrams

SysML requirement diagrams (`DiagramKind::Requirement`, file format 8). A requirement is an
element of its own (`ElementKind::Requirement` with `identifier` and `text`), as is a test case
(`TestCase` with `identifier`); both are owned by packages or, for containment, by another
requirement (test cases by test cases). Containment is that ownership: its line is an edge
whose element is the contained requirement, so moving a requirement in the model tree and
drawing or deleting the line are one thing (`palette::contain` moves the element and drops its
old containment lines). The other relations are dependencies whose stereotype names the
relation (`RequirementRelation`: deriveReqt, copy, satisfy, verify, refine, trace), as Astah
keeps them; `RequirementRelation::accepts` holds SysML's rules for their ends, which the
palette and `connect` enforce and the properties panel does not offer to change.

The scene draws a requirement as Astah does (`layout_requirement`): a 2 px border, the
stereotype and name in a header of 38.19, then `Id = …` and `text = …` broken at the box's
width less 20 after spaces and hyphens, and inside a word longer than the line. New boxes are
sized automatically (115 wide at least, test cases 98) and grow downwards with the text. A new
requirement diagram starts with its frame (`req [package] Owner [Name]`), which grows around
what the diagram shows. A relation's stereotype is a keyword label of its own, like «bind»:
centered right above the middle of the line, the name below it where line names go; it can
be dragged on its own, and the import takes its place from Astah's `stereotypePresentations`.

The `.asta` import makes requirements and test cases of classes tagged
`jude.require.kind.requirement` / `.testcase` (`jude.require.id`, `jude.require.text`); the
export creates them with `BasicModelEditor.createRequirement`, `createTestCase` and the
`create…Dependency` methods (deriveReqt, copy and trace take the supplier first, satisfy,
verify and refine the client), and draws them with `RequirementDiagramEditor`. The API draws
no containment lines; the export reports them as dropped.

## Flowcharts

A flowchart (`DiagramKind::Flowchart`, file format 9) is an activity diagram drawn with
flowchart symbols, as in Astah: it shows an activity (`DiagramKind::is_activity` covers both
kinds wherever activity diagrams are treated alike), and each step is an action whose first
stereotype names its symbol (`FlowShape`, with Astah's spellings: `flow_process`,
`judgement`, `hand_inputting`, `roop_start` …) and whose presentation is iconic. A plain
action stays a rounded box; the connector is the activity diagram's connector. The palette's
`NodeTool::Flow(shape)` creates such an action.

`umlcraft_notation::flow` holds the symbols: their smallest size, the part of the shape the
name goes in (as fractions of its size, measured in Astah's SVG) and their outlines. The scene
(`layout_flow`, `Figure::Flow`) keeps a symbol's width, breaks the name into lines in that
area and grows the symbol downwards to hold them (Astah's rule: the area must hold the text);
the lines stand left-aligned in a block centered in the area. The server and computer are
icons of a fixed size with the name below.

The `.asta` import reads activity diagrams tagged `jude.biz.flow_chart` as flowcharts and an
`ActionStatePresentation` of notation 1 with a symbol's stereotype as iconic. The API can
neither set that tagged value nor make a flowchart: the export writes an activity diagram,
gives its actions their stereotype and `notation_type` `icon`, and reports `flowchart` as
dropped.

## Communication diagrams

A communication diagram (`DiagramKind::Communication`, file format 9) shows an interaction,
like a sequence diagram, and is owned by it: its lifelines are plain `Shape::Node` boxes (or
the robustness icon of their type), the links between them are `Link` elements owned by the
interaction, whose ends may be lifelines, and its messages are the interaction's `Message`
elements in their order. A message carries no position; `MessageProps::activator` names the
message whose handling sends it, which gives the numbers (`communication::numbers`: `1`,
`2`, `2.1`, …, from the interaction's order and the activators).

A message is drawn as `Shape::Arrow { link, ratio, backward }`: a 40 px arrow parallel to the
link's routed line at `ratio` of its length, 20 px to the left of the direction it travels,
with its label 45 px out on the same side (measured in Astah's SVG). The direction follows
from the message's sender and the link's ends; only on a link from a lifeline to itself,
whose ends are the same, does `backward` decide it. The arrows are added to the scene's edges
after the links (`communication::arrows`), are attached to their link (deleting the link
deletes them) and have no bounds of their own. `communication::connect_message` draws a
message: it finds or makes the link and puts the arrow at the next free place along it (0.5,
0.3, 0.7, …). Arranging leaves room on a link for its arrows and labels
(`layout::message_margins`).

The `.asta` import reads a `UCollaborationDiagramImp`: the collaboration's classifier roles
become lifelines, its association roles links, and the interaction's messages are sorted by
their stored number (`index`); a `MessageCLPresentation` becomes an arrow from its
`pointRatio` and `direction`. Astah's API has no editor for communication diagrams, so the
export leaves them and their interaction out and reports `communication` as dropped.

## Data flow diagrams

A data flow diagram (`DiagramKind::DataFlow`, file format 9) belongs to a package, as class
diagrams do, and so do its elements (`umlcraft_model::dfd`): processes (`DfdProcess`, with
their number, Gane and Sarson's operation and the data flow diagram that details them,
`detail`, a weak reference), external entities, data stores, anchors (where a flow of a
detail diagram leaves it for the level above) and data flows (`DataFlow`, a relationship
whose name is the data, `both_ways` for an arrowhead at either end). A data flow has a
process at one end at least (`EdgeTool::DataFlow`). External entities and data stores are
named elements that several diagrams show; `show_element` may show them a second time on
one diagram, and the scene marks all but the first presentation as a copy
(`dfd::mark_copies`: an asterisk in DeMarco's notation, a second line in a Gane and Sarson
store).

`DiagramProps::dfd_notation` chooses DeMarco or Gane and Sarson; the scene lays out the nodes
in it (`umlcraft_notation::dfd::layout`, `Figure::Dfd`) as measured in Astah's SVG: a
DeMarco process is a circle that breaks its name to the width of the square inside it, also
inside a word too long for a line, and grows until the name and the number above it fit; a
Gane and Sarson process is a box with rounded corners and compartments for number, name and
operation. External entities and stores are as wide as their name and 10 on each side when
sized automatically. Flows end in open arrowheads.

The `.asta` import reads the activity diagrams tagged `jude.dfd.diagram` (`map/dfd.rs`):
processes are subactivity states tagged `jude.dfd.kind.processbox`, whose submachine's
diagram becomes `detail`; external entities and data stores are tagged classifiers of the
package, which the object flow states on the diagrams stand for; anchors are final states;
flows are transitions whose guard is the data. Astah's API only reads data flow diagrams, so
the export leaves them out and reports `dataFlow` as dropped.

## Requirement tables

A requirement table (`DiagramKind::RequirementTable`, file format 9) is the first diagram kind
computed from the model (`DiagramKind::is_derived`): it keeps no presentations, only
`DiagramProps::requirement_table` (`umlcraft_model::table`: which of the ID, name and text
columns show, the order, whether subpackages count and how many levels of nested
requirements are listed). `umlcraft_notation::table::requirements` finds the rows each time
the scene is built: the requirements of the table's package, depth first, and of its
subpackages, sorted as set; `table::scene` lays them out as Astah does (columns 150, 200 and
350 wide, a 20 px grey header, rows 16 px a line plus 4, the text broken into lines), one
node (`Figure::TableRow`) per row whose id and element are the requirement's, and a header
node whose id is the table's. So a click on a row selects the requirement, and the rows'
`RequirementId`, `Name` and `RequirementText` texts edit it in place as on a requirement
box. The workspace takes an id that is no presentation of a derived diagram for the element
itself (`workspace::shown_element`); rows cannot be moved or resized, and the palette offers
no tools, not even free texts and lines.

The `.asta` import reads `UModelElementTableImp` with its style map (`table.order`,
`table.*.visibility`, `table.all.hierarchy`, `table.hierarchy.value`) and ignores its row
presentations, which Astah keeps as a cache. Astah's API cannot make tables, so the export
reports `requirementTable` as dropped.

## CRUD matrices

A CRUD matrix (`DiagramKind::CrudMatrix`, file format 9) is computed from the model like a
requirement table. `DiagramProps::crud` (`umlcraft_model::crud::CrudMatrixProps`) keeps its
axes, rows of functions and columns of data, each a list of groups (`CrudGroup`: the diagram
the members came from, a weak reference, and the members in order), and what it shows of
them (group lines, totals, process numbers, physical names). What a function does with data
is not the matrix's but the model's: a `CrudAccess` element (C, R, U and D as `Crud`) with
strong references to the function (a use case, data flow process or action,
`ElementKind::is_crud_function`) and the data (an ER entity, class or data store,
`is_crud_data`), in the function's package and hidden from the model tree, as Astah keeps
them as hidden dependencies. So every matrix showing a pair shows the same letters.

`umlcraft_notation::crud::scene` lays the matrix out: colored cells first (row headers,
column headers, grey group and total cells), then a node per column header and a node per
row lying over the cells (`Figure::TableRow { see_through }`), whose id and element are the
row's function or group diagram. A row's cells are its texts of role `RowRole::Crud` with the
column's data as element, so a double-click edits them in place (`Workspace::set_crud`,
`crud::set_access`, which deletes an access cleared to nothing). Group and total cells are
the union of the cells they stand for. Unlike Astah, column headers are written across, as
GPUI draws no rotated text; each column is as wide as its header. A diagram or element
dropped from the model tree goes onto the axes (`crud::add_to_axes`: use case, activity,
flowchart and data flow diagrams as row groups, ER and class diagrams as column groups,
single elements at the end of their axis); Delete takes the selected rows or columns off the
axes and leaves the model alone.

The `.asta` import reads `UMatrixDiagramImp`'s `rowHeaders` and `columnHeaders` (a header
whose model is a diagram starts a group; hidden headers and the total are left out) and its
style map, once every diagram exists (`map/crud.rs`), and turns hidden dependencies tagged
`matrix_access_type` into `CrudAccess` elements. The export reports `crudMatrix` as dropped.

## Mind maps

A mind map (`DiagramKind::MindMap`, file format 9) belongs to a package, like a class
diagram, and holds no model elements: its topics are presentations (`Shape::Topic`) with
their text, the topic they branch off (`parent`, a presentation id) and whether they float,
stand left of the central topic (main topics only), are folded or have a cloud. The central
topic is the one without parent that does not float; a new mind map starts with it, named
like the diagram (`edit::create_diagram`). Siblings are ordered as in the view, so moving a
topic among them reorders presentations. A topic hangs on its parent (`View::holders`), so
removing it removes its subtopics; the central topic cannot be deleted. Links are plain
edges without element between two topics; a main topic's branch color is its
`Style::stroke`.

`umlcraft_notation::mindmap` lays the map out as Astah does (`tidy`): each topic as wide as
its text plus 20 and a line plus 8 high, in 20 bold at the center, 16 for main topics and 12
below; main topics 40 beside the central topic, subtopics 20 beside their parent, each block
of siblings centered on its parent with gaps of 20, 10 and 5 by level (a single child leaves
a gap below it), 13 more above and below a cloud. Only the central and floating topics keep
the place they were given. `edit::apply` tidies a map after every edit that changed what its
layout depends on (`fingerprints`), so a map imported with Astah's layout keeps it until it
is changed, and a topic dragged away goes back; `after_drag` first moves a topic dropped on
another below it and lets a main topic dropped across the central topic change sides.

The scene draws topics as their own figure (`Figure::Topic`): the central and floating
topics as filled boxes with rounded corners, the others as their text over a line in their
branch's color (`NodeShape::stroke`), with the curve from the topic they branch off (a band
from 5 to 2 px for main topics) and a small circle where a folded topic's subtopics would
start. `decorate` drops topics hidden in folded ones, puts the clouds behind everything (nodes
of their own whose ids are derived from the topic's, so that a click on them selects
nothing) and draws links as dashed grey arrows.

The `.asta` import reads `UMindMapDiagramImp` (`map/mindmap.rs`): the root topic and the
floating topics with their subtopics in Astah's order, the side from `position`, the branch
color from the line color of a main topic's edge, clouds from `MMBoundaryPresentation`s and
links from `MMLinkPresentation`s, whose `servers[0]` carries the arrow. Topic icons,
hyperlinks, fonts and link routes are left out. The export draws mind maps with
`MindmapEditor`: topics in order with their side, floating topics at their offset from the
central topic (which Astah puts at 200, 200), clouds, links and branch, fill and font colors.
Astah keeps a map's name and its central topic's text as one value, so the map takes the
topic's text (reported as `mindMapName` where they differed); folding fails in Astah's
headless API (`foldedTopic`), and notes cannot be put on a mind map.

## Traceability maps

A traceability map (`DiagramKind::TraceabilityMap`, file format 9) is derived, like
requirement tables and CRUD matrices: it has no presentations, only its settings
(`TraceabilityProps` in `DiagramProps::trace`): the element it starts at (a weak reference,
`RefRole::TraceRoot`, cleared when the element goes), how many relationships deep it goes
(1 to 50) and whether it shows what the root depends on, what depends on it and the diagrams
an element owns.

`umlcraft_notation::trace` computes the map each time its scene is built. `Relations` turns
every relationship into a step from the element that depends to the one it depends on:
client to supplier (dependencies, realizations and the requirement relations), specific to
general, including to included and extending to extended use case, and toward a navigable
association end; an element also depends on the diagrams it owns. `entries` follows the
steps from the root depth first, targets to the left and sources to the right, showing each
element once where it is first reached, siblings by name. The scene lays the entries out as
mind map topics (`mindmap::layout_tree`, `dress`), each node's id the element's, so a click
selects the element, and the relationship's stereotype or type name as a keyword above the
name. Attribute and parameter types, relationship topics and Astah's layout cache are left
out.

The `.asta` import recognizes a mind map tagged `jude.traceability_map` and reads the
diagram's style map: `refer.id` names the start element by its Astah id (resolved once every
element exists, `trace_roots`), `req.show.topic.hierarchy` the depth, `req.show.depend.to`,
`req.show.depend.by` and `req.show.diagram` the sides. Astah's API cannot create
traceability maps, so the export reports them as dropped.

## Timing diagrams

A timing diagram (`DiagramKind::Timing`, file format 9) shows an interaction, like a sequence
diagram, and is owned by it; a new one gets an interaction of its own, as in Astah. The time
axis belongs to the diagram (`TimingProps`: ticks with a label and the distance to the next
tick, 50 by default, and a unit shown after numeric labels), the states to the lifeline
(`LifelineTiming` in `LifelineProps::timing`: state names top to bottom and the changes, each
"from tick n on, state i", optionally sloping to the next state instead of stepping). A
lifeline therefore keeps its states on every timing diagram of its interaction.

Lanes are lifeline presentations (`Shape::Node`) in view order. `umlcraft_notation::timing`
lays them out (`Layout`): the frame at (10, 10), lanes stacked from 40 below its top across its
full width, a name column (at least 40) and a column of state labels (at least 100) before the
first tick, state rows 20 apart, the axis drawn as ticks across the frame's bottom edge with
their labels below it. A lane is as high as stored but never lower than its states need;
`edit::apply` keeps the stored bounds where the layout puts them (`tidy`), so a drag starts
from what is shown, and `after_drag` reorders lanes dropped above one another. Astah writes the
lifeline's name upwards; GPUI cannot rotate text, so UmlCraft writes it across and widens the
name column.

Messages (`Shape::TimingMessage`), duration constraints (`Shape::TimingSpan`) and time
constraints (`Shape::TimingMark`) store times in ticks (2.5 is halfway from the third tick to
the fourth); a message's ends sit on the state lines at those times, a duration constraint is
a horizontal line with open arrows and bars at its ends, a time constraint a short line from
the state line to its label. Duration and time constraints on timing diagrams refer to a
lifeline (`RefRole::Constrained` accepts lifelines) rather than to messages, since Astah ties
them to ticks and state invariants. Inserting or removing a tick moves later changes and times
with it (`insert_tick`, `remove_tick`).

The `.asta` import reads `UTimingDiagramImp`: tick constraints (tag `jude.uml.time_unit`)
become ticks with widths from the tick presentations, state constraints (tag
`jude.uml.state_condition`) a lifeline's states, the state invariants per lifeline and tick its
changes (`jude.uml.continuous` for slopes), `TimingMessagePresentation`s messages at their
segment's tick plus the stored ratio, duration constraints between two ticks and time
constraints at a state invariant. Astah's API only reads timing diagrams, so the export drops
them with their interaction and reports `timing`.

## MCP server

AI clients (Claude Code, Claude Desktop, Cursor) read and edit UML models through the Model
Context Protocol. `umlcraft-cli mcp` is the server they start; it speaks JSON-RPC 2.0 on stdin
and stdout, one message per line (`umlcraft_mcp::protocol::serve`: `server/discover`,
`tools/list`, `tools/call`, and `initialize` and `ping` for older clients). Protocol version
2026-07-28 has no handshake: each request names its version in
`params._meta["io.modelcontextprotocol/protocolVersion"]`, its result carries `resultType`, and
`server/discover` and `tools/list` add `ttlMs` and `cacheScope`; another version there gets
-32022 with the supported ones. A request without that key is answered as in 2025-11-25,
2025-06-18, 2025-03-26 and 2024-11-05, agreed on by `initialize`; the server keeps no state between
requests either way, so a client of 2026-07-28 that falls back to `initialize` works too.
`server/discover` also declares the skills extension (`io.modelcontextprotocol/skills`):
`umlcraft_mcp::skills` serves the skill `uml-modeling` (`skills/list`, `skills/get`, its files
through `resources/read` as `skill://uml-modeling/…`, each listed with its SHA-256 and length;
`resources/list` is empty). The files are Markdown in `crates/umlcraft-mcp/skills`, built into
the server with `include_str!`; a test checks the frontmatter rules and the links between
them. The skill teaches how to model with the tools (which kind for which question, the order
of the calls, `batch`), with references for sequence diagrams, structograms and ER diagrams;
`tools::INSTRUCTIONS` stays the short version for clients without skills. A line
that is not UTF-8 or not JSON gets a parse error (-32700), a request without a method name, a
message that is no object and an empty batch get -32600; the server reads on either way.

### Tools and hosts

`umlcraft_mcp::tools` lists 37 tools and runs them against a `Host`, which hands out the
`Document`, a `TextMeasure`, the path and, in the app, the active diagram and the selection.
Its files go by area: `schema` (descriptions, input schemas, argument check), `args`,
`lookup` (palette tools, `change`), `read`, `create`, `update` (with `update_er` and
`update_activity`), `fragments`, `structograms`, `arrange`, `delete`, `batch`, `project`,
`export`; the end-to-end tests are in `tools/tests/`, by diagram kind. The tools:

- reading: `get_document`, `list_elements`, `get_element`, `check_model`, `get_structogram`, `get_diagram`,
  `render_diagram` (a PNG through resvg, as MCP image content, so the client sees what it
  drew; of a structogram too), `screenshot` (the app's window, see below);
- the app's window and view: `set_window` (size, on screen, off screen or minimized),
  `set_view` (theme, language, zoom), `select`;
- editing: `create_diagram`, `create_element`, `create_model_element`, `show_element`,
  `connect`, `add_member`, `create_structogram`, `update_structogram`, `edit_structogram`,
  `wrap_in_fragment`,
  `add_operand`, `update_element`, `move_node`, `arrange_diagram`, `route_lines`,
  `delete_element`, `remove_from_diagram`, `batch`, `undo`, `redo`;
- the project: `open_diagram`, `new_document`, `open_file`, `save_file`, `export_image`,
  `export_sql` (an ER diagram as `CREATE TABLE` statements, in the reply or to a file),
  `import_mermaid` (see "Mermaid import");
- how diagrams are drawn beyond what the project stores: `set_display` (the visibility
  column, «abstract», `{readOnly}`; `get_document` reports them). The flags are a
  `scene::Display`, which a `TextMeasure` answers for. In the app they are the user's
  settings: `AppHost::set_display` wraps the workspace's measure in `scene::Displayed` for
  the rest of the call and leaves them in `Effects`, from which the main view saves them as
  the settings dialog does. A headless session keeps its own, starting from the app's
  settings file (`host::app_display`, the same file the app's `Settings` uses), so that
  diagrams made with and without the app look the same.

Every editing tool is one undo step made the way the app makes it:
`umlcraft_notation::edit::apply` fits auto-sized boxes and lets routed lines follow, the same
function `Workspace::edit` uses; diagrams come from `edit::create_diagram`, nodes and lines
from the palettes (`palette::create_node`, `palette::connect`), members from
`member::apply_member_text` (on a state, `add_member` sets `entry / …`, `do / …` and
`exit / …` or adds an internal transition read by `InternalTransitionProps::parse`, as the
properties panel does), fragments and operands from `palette::wrap_in_fragment` and
`palette::add_operand`; `update_element` gives a fragment that becomes an `alt` its `else`
(`palette::add_else`), and `delete_element` takes regions and operands out with
`state_edit::delete_region` and `sequence_edit::delete_operand`, as the app does. A tool that fails rolls back and answers with the error, which
for an unknown tool key lists the valid ones. Ids are UUID strings; kinds are the element
kinds' `type_name`s. A node without a position goes to a free place right of the drawing
(`free_origin`). `update_element` tidies the sequence diagrams that show the element, one of
its owners or an element referring to it (`sequences_near`), not every sequence diagram of
the project.

Both callers run tools through `tools::call_guarded`, which turns a panic in a tool into an
error reply: `Document::edit` has already taken back the edit that panicked, and
`call_guarded` rolls back the steps the call made before it (a batch's earlier calls), so the
app keeps the user's project and the headless server keeps running.

`render_diagram` and `export_image` rasterize at most 40 million pixels (`MAX_PIXELS`); a
larger drawing, say one node moved far away, comes out at a smaller scale instead of
allocating gigabytes. Diagram SVGs are written in fine units (`svg::render_scaled` with
`FINE_UNITS`), as the app exports them; the image's size in pixels stays that of
`svg::render`. With `lifelines_only` a sequence diagram's scene is cut down to its lifelines
and its frame before it is drawn (`sequence::lifelines_only`), so the template needs no second
diagram and no edit; the app's blank template export does the same. Given a length
for the lines, it moves the frame's bottom edge along, in the scene only.

`batch` runs a list of calls as one undo step, all or nothing. A string argument
`$<index>.<field>` takes that field from the reply of an earlier call in the list, so a batch
can create a class and add members to it; only strings of exactly that form are references
(`$price : int` stays text), and a leading `$$` stands for a plain `$`. The tools run as they
would alone; afterwards `Document::squash_since` joins their steps into one, and a failing
call ends the batch with `Document::roll_back_to`, which takes the steps back without leaving
them to redo. Undo, redo, nested batches, opening or starting a project, `save_file` and
`set_display` are refused inside a batch, since a rollback could not take back the file or
the user's settings; files exported before a failing call stay, and the error names them.

Structograms travel as a JSON tree instead of Structorizer's XML (`umlcraft_mcp::structogram`):
the root's title, kind and keywords, and a `body` of elements, each with a `kind` (`instruction`,
`call`, `jump`, `if`, `case`, `for`, `while`, `repeat`, `forever`, `try`, `parallel`), its
`text` (lines joined by `\n`) and its parts (`body`, `then`/`else`, `catch`/`finally`, labeled
`branches` for a case, the last one the default; a parallel element has at most 99, as in the
editor). `get_structogram` writes what
`create_structogram` reads, so a client can read a structogram, change the tree and hand it to
`update_structogram`, which keeps what the tree leaves out (title, kind, header) and goes
through `Tx::set_structogram`, so an imported structogram counts as edited by hand. Elements
are made with `umlcraft_nsd::edit::new_element`, as in the editor. `edit_structogram` inserts,
replaces or removes one element at a path into that tree (`body.1.then.0`) and writes the
whole tree back the same way. `render_diagram` and `export_image` draw structograms with
`umlcraft_nsd::svg`; `export_image` also writes a `.nsd` file (`content::to_file`).

In sequence diagrams `connect` makes found and lost messages from one lifeline,
`update_element` sets what a fragment covers and spans its frame (`sequence_edit::cover`), and
`move_node` moves messages and fragments by height as dragging does (`palette::move_to_slot`
at the scene's `slot_at`), so they change operands; `get_diagram` gives messages their `y`,
fragments the range of each operand and lists the bars.

Two hosts exist. `Headless` holds a project of its own, measured in Arial
(`Displayed<ArialMeasure>`, drawn as its `Display` says); in the
app `AppHost` (`crates/umlcraft-app/src/live.rs`) wraps the `Workspace`, labels each step
"AI: tool" and leaves opening another file or a new project to the window, which refuses it
while the open project has unsaved changes.

### The live bridge

When the app runs, the server forwards every call to it, so the user watches each change and
undoes it with Ctrl+Z. The app listens on a free port of 127.0.0.1 (`live::LiveServer`) and
writes `live-<pid>.json` with port, token and proof (two random UUIDs each), pid and version
into `live::control_dir()`, and removes it when it closes; on start it also removes the files
of apps that were killed and no longer answer. The folder is `~/.umlcraft/control` on Windows
(`%USERPROFILE%`, not `%LOCALAPPDATA%`: clients installed as MSIX packages, and the servers
they start, see a private copy of that), `~/Library/Application Support/UmlCraft/control` on
macOS and `$XDG_RUNTIME_DIR/umlcraft/control` on Linux (else the state folder). On Unix the
folder and file are readable by the user alone (0700 and 0600); on Windows no access rights
are set, and the files have those the user's profile passes on. A request is a line
`{token, name, arguments, access}`, the answer an MCP tool result; a wrong token closes the
connection. A connection has 5 s in all to show the token, however slowly its bytes come, and
at most 16 connections may wait at once, so no other program can keep the CLI out. The first
request is `_ping`, answered on the server thread with the app's version and the proof: the
CLI only talks to an app that knows the proof of the file it read, and removes a file whose
port another program holds, also one that does not answer the ping within 2 s. When the app is another version than the CLI, the first reply says
so.

The connection's thread hands the call over an `async-channel` to `MainView::serve_mcp`, which
runs it on the main thread inside `Workspace::update` and so never races a user edit. Before
`save_file`, `open_file` and `new_document` it commits text the user is still typing
(`flush_edits`), as the app's own commands do. A call the app has not taken up after 120 s (a
modal dialog) comes back as an error saying it was not carried out: `Request::take` and the
connection's thread agree through one atomic state, so the app skips a call given up this way
and a client may safely try again. A call the app took up is waited for 120 s more.

`screenshot`, `set_window` and `set_view` are the calls `serve_mcp` does not hand to
`tools::call`: they need the window, not the project (`live::screenshot`, `live::set_window`,
`MainView::set_view`); `serve_mcp` checks their arguments first with
`tools::check_arguments`, as `tools::call` does for the others. `screenshot` takes the window's handle
(`umlcraft_screenshot::Target`) and captures on a background thread 100 ms later, so the
window has drawn the last call's change and its own thread is free when Windows asks it to
draw for the capture. `umlcraft-screenshot` calls `PrintWindow` with `PW_RENDERFULLCONTENT`,
which gets GPUI's DirectX content as composed, also under other windows, at physical pixels
(the thread is per-monitor DPI aware) and crops the invisible resize borders
(`DWMWA_EXTENDED_FRAME_BOUNDS`); `png::from_rgba` shrinks it to `scale` and encodes it. That
crate is the only one with `unsafe` code, which the workspace forbids elsewhere; on other
systems it answers that screenshots are not supported yet. Headless, or inside `batch`, the
tool answers with an error.

`backend::Auto` picks per call: the app when one answers (`LiveClient::discover`, newest file
first), otherwise the headless project. Once the headless project was changed or a file
opened in it, the server stays headless, so a model is never split between two places; a lost
connection to the app gives one error and the next call looks for the app again.
`--headless`, `--in FILE` and `--connect PORT` fix the choice; with `--connect` the token
still comes from the app's announcement, never from the command line, which other users of
the computer can read.

### Files

The server reads and writes files only in the folders it was given, as the Craft apps'
RFC-0015 (storytold/craft-contrib) describes them: `--automation-read-root DIR` (read only)
and `--automation-write-root DIR` (read and write), each as often as needed and also as
`--flag=DIR`; both must be existing folders when the server starts (`mcp setup` makes those it
registers). `--allow-path DIR` (a write folder that need not exist yet, for the clients set up
before), `--allow-any-path` and the folder of `--in` stay. Unlike RFC-0015, a server without folders starts and opens, saves
and exports no file, so that the Craft apps' gateway, which starts every app as plain
`<app>-cli mcp`, can still drive UmlCraft. `Access` (`read`, `write`, `any`, and `base`, the folder the CLI
runs in) travels with each live call, so the app keeps to the folders of the server that
asked; it also carries
`folders`, the write folders, for an app of 0.23 or earlier, and reads `folders` alone from
an older CLI as folders to read and write.

`Access::check_read` (`open_file`) and `check_write` (`save_file`, the exports) resolve the
path first: a relative one from the first write folder (else read folder, else `base`), so
that the app and the CLI read it alike; `..` and links resolved, also for the part that does not exist yet
(`host::absolute`). Then they compare whole components with the resolved folders, so
`/work2` is not in `/work`; on Windows regardless of case, and device names (`NUL`,
`com1.txt`) are refused. Saving the open project to its own file is allowed outside the
folders, as Ctrl+S, but not in a folder that may only be read; another file that exists is
replaced only with `overwrite`, as by the exports. On Unix a file to read with
another name (a hard link) is refused, since that name may lie outside; Windows tells the
count only through a call that needs `unsafe` code, so there it is not checked. Exports write
a file beside the target and rename it over it, so a hard link to a file elsewhere is
replaced rather than written through. `tools/tests/general.rs` runs RFC-0015's escape cases
that need no such code: outside, `..`, a sibling with the same beginning, links to a file and
a folder outside, a hard link, read and write apart, and the same through `batch`.

`save_file` always writes `.ucraft` and `export_sql` `.sql` (added to a path without it), and
the exports replace an existing file only with `"overwrite": true`, so a call cannot write
over a document in a write folder. `save_file` and the exports make the folders on the way
that are missing, but only in a write folder (not again the folder of the project's own file
when it is gone).

`umlcraft-cli mcp setup` registers the server with each client it finds (Claude Code through
`claude mcp add --scope user`, Claude Desktop's `claude_desktop_config.json`, Cursor's
`~/.cursor/mcp.json`, merged into what is there) with the folders as `--automation-read-root`
and `--automation-write-root` (`--allow-path` as a write folder), the Documents folder to read
and write unless told otherwise; `--dry-run` shows what it would do. It leaves the Craft
apps' `ArtCraft/mcp/apps.json` alone: the ArtCraft Launcher writes that file as the person's
consent, and nothing else is to change it.

`umlcraft-cli` ships in the Windows zip and installer, the Linux tarball, `.deb` and `.rpm`
and inside the macOS app (`UmlCraft.app/Contents/MacOS/umlcraft-cli`). Flatpak, Snap and
AppImage carry none: a client outside their sandbox could not start it. A server from another
package reaches the Flatpak app: the Flatpak shares the network (the port of 127.0.0.1) and
`xdg-run/umlcraft` (the control folder) with the host. `get_document` adds a `hint` when it
finds the announcement of a Flatpak that lacks those, in the sandbox's private
`$XDG_RUNTIME_DIR/.flatpak/com.umlcraft.app/xdg-run`, and is not live.
