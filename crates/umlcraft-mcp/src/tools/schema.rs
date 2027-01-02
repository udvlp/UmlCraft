//! The tools' descriptions and input schemas, and the arguments each one takes.

use umlcraft_nsd::Keywords;

use super::*;

/// The description of `create_structogram`, with the tree it takes.
pub(super) fn structogram_format() -> String {
    let languages: Vec<String> = Keywords::all()
        .map(|k| {
            let default = if k == Keywords::english() { ", the default" } else { "" };
            format!(
                "{}{default} (`{}`, `{}`, `{}`, `{}`)",
                k.code(),
                k.word("preFor"),
                k.word("preWhile"),
                k.word("preRepeat"),
                k.word("preReturn")
            )
        })
        .collect();
    format!("{FORMAT} {}; english and german are accepted too.", languages.join(", "))
}

/// The description up to the `keywords` list, which [`structogram_format`] appends.
const FORMAT: &str = "Creates a structogram (Nassi-Shneiderman diagram) from a \
tree: {\"title\": \"total(a, n)\", \"kind\": \"sub\", \"body\": [{\"kind\": \"instruction\", \
\"text\": \"s := 0\"}, {\"kind\": \"for\", \"text\": \"for i := 1 to n\", \"body\": [...]}, \
{\"kind\": \"if\", \"text\": \"s > 100?\", \"then\": [...], \"else\": [...]}, {\"kind\": \
\"case\", \"text\": \"unit?\", \"branches\": [{\"label\": \"1\", \"body\": [...]}, {\"label\": \
\"default\", \"body\": [...]}]}, {\"kind\": \"while\", \"text\": \"while x > 0\", \"body\": \
[...]}, {\"kind\": \"repeat\", \"text\": \"until x = 0\", \"body\": [...]}, {\"kind\": \
\"forever\", \"body\": [...]}, {\"kind\": \"call\", \"text\": \"sort(a)\"}, {\"kind\": \
\"jump\", \"text\": \"return s\"}, {\"kind\": \"try\", \"text\": \"e\", \"body\": [...], \
\"catch\": [...], \"finally\": [...]}, {\"kind\": \"parallel\", \"branches\": [[...], \
[...]]}]}. Texts are written as structograms write them: no types, `x := value`, no `;`, \
conditions as questions; several lines are joined with \\n. A case's last branch is its \
default (label `%` for none); a parallel element has at most 99 branches. Elements may have `comment`, `disabled` and `color` (six hex \
digits). `kind` of the root: program (default), sub for a method, includable; `keywords`:";

/// The names of a table of names and values, for a schema's `enum`.
fn names<T>(table: &[(&'static str, T)]) -> Vec<&'static str> {
    table.iter().map(|(name, _)| *name).collect()
}

/// `names` after "" for none, for a schema's `enum`.
fn or_none<S: Into<String>>(names: impl IntoIterator<Item = S>) -> Vec<String> {
    std::iter::once(String::new()).chain(names.into_iter().map(Into::into)).collect()
}

/// `properties` with those of each of `more` added, in order.
fn merged(mut properties: Value, more: &[&Value]) -> Value {
    if let Some(p) = properties.as_object_mut() {
        for m in more.iter().filter_map(|m| m.as_object()) {
            p.extend(m.iter().map(|(k, v)| (k.clone(), v.clone())));
        }
    }
    properties
}

/// The tools with their descriptions and JSON schemas, as `tools/list` returns them.
pub fn list() -> Vec<Value> {
    let text = |description: &str| json!({ "type": "string", "description": description });
    let id = text;
    let number = |description: &str| json!({ "type": "number", "description": description });
    let strings = |description: &str| json!({ "type": "array", "items": { "type": "string" }, "description": description });
    let integer = |description: &str, minimum: u64, maximum: Option<u64>| {
        let mut schema =
            json!({ "type": "integer", "minimum": minimum, "description": description });
        if let Some(maximum) = maximum {
            schema["maximum"] = json!(maximum);
        }
        schema
    };
    let tool = |name: &str, description: &str, properties: Value, required: &[&str]| {
        json!({
            "name": name,
            "description": description,
            "inputSchema": { "type": "object", "properties": properties, "required": required },
        })
    };
    let read_only = |mut tool: Value| {
        tool["annotations"] = json!({ "readOnlyHint": true });
        tool
    };
    let mut kinds = names(&DIAGRAM_KINDS);
    kinds.insert(1, "object");
    let operators = names(&OPERATORS);
    let notations = names(&ER_NOTATIONS);
    // What a relationship's foreign keys do, as `set_er` reads them.
    let er_actions = or_none(ErAction::ALL.map(|a| a.sql().to_lowercase()));
    // The settings of activity nodes, which both `create_element` and `update_element` take.
    let activity_node = json!({
        "object_type": text("Object nodes, pins, activity parameters: the type of the \
                             objects, a class name (\"\" for none)."),
        "in_state": text("Object nodes, pins, activity parameters: the state of the \
                          objects, without brackets."),
        "ordering": { "type": "string",
                      "enum": or_none(umlcraft_model::ObjectOrdering::ALL.map(|o| o.as_str())),
                      "description": "Object nodes, pins, activity parameters: the \
                                      order objects leave in, \"\" for none." },
        "upper_bound": text("Object nodes, pins, activity parameters: how many objects \
                             they hold at most, e.g. `3` or `*` (\"\" for none)."),
        "stream": { "type": "boolean",
                    "description": "Object nodes, pins, activity parameters: objects \
                                    stream while the action runs." },
        "control": { "type": "boolean",
                     "description": "Object nodes, pins, activity parameters: the \
                                     objects are control tokens (`{control}`; a \
                                     control pin)." },
        "exception": { "type": "boolean",
                       "description": "Object nodes, pins, activity parameters: the \
                                       objects are exceptions (an exception pin, \
                                       marked by a small triangle)." },
        "object_effect": { "type": "string",
                           "enum": or_none(umlcraft_model::ObjectEffect::ALL.map(|e| e.as_str())),
                           "description": "Object nodes, pins, activity parameters: \
                                           what the action does to the objects \
                                           (`{create}`), \"\" for nothing said." },
        "calls": text("Call behavior actions: the id of the activity called or of its \
                       diagram, or \"\" for none."),
    });
    let flag = |description: &str| json!({ "type": "boolean", "description": description });
    // The ends of associations and links, which `connect` and `update_element` take.
    let end = |which: &str| {
        json!({ "type": "object",
                "description": format!("Associations and links: the {which} end. `role` as the \
                                        line shows it, with visibility and constraints \
                                        (`- items {{ordered}}`); `multiplicity` (`0..1`, `*`; \
                                        not for links); `navigability` (an arrow or a cross at \
                                        this end); `aggregation` (a diamond at this end, the \
                                        whole)."),
                "properties": {
                    "role": { "type": "string" },
                    "multiplicity": { "type": "string" },
                    "navigability": { "type": "string",
                                      "enum": ["", "navigable", "non_navigable"] },
                    "aggregation": { "type": "string", "enum": ["none", "shared", "composite"] },
                } })
    };
    let ends = json!({ "source_end": end("source"), "target_end": end("target") });
    // The route of a line, which `connect` and `update_element` take.
    let point = json!({ "type": "array", "items": { "type": "number" }, "minItems": 2,
                        "maxItems": 2 });
    let anchor = |which: &str| {
        json!({ "type": ["array", "null"], "items": { "type": "number" }, "minItems": 2,
                "maxItems": 2,
                "description": format!("Lines: where the line leaves or enters its {which} \
                                        node, relative to it: [0, 0] top left, [1, 1] bottom \
                                        right, [0.5, 0] the middle of its top; null for its \
                                        center.") })
    };
    let route = json!({
        "waypoints": { "type": "array", "items": point,
                       "description": "Lines: the points the line runs through between its \
                                       ends, e.g. [[290, 50], [70, 50]]; [] for a straight \
                                       line. A route given by hand turns `auto_route` off." },
        "source_anchor": anchor("source"),
        "target_anchor": anchor("target"),
        "line_shape": { "type": "string",
                        "enum": names(&line::SHAPES),
                        "description": "Lines: straight segments, horizontal and vertical ones \
                                        (the waypoints are the corners), a curve, or a curve \
                                        over right-angled corners." },
        "auto_route": flag("Lines: true lets the router lay the line out at right angles \
                            around the nodes and again when they move (without the keys \
                            above); false keeps the route as it is."),
    });
    // The condition and extension points of an «extend», which `connect` and
    // `update_element` take.
    let extend = json!({
        "condition": text("Extends: when the extension applies, e.g. `device is lent`; \"\" \
                           for none."),
        "extension_points": strings("Extends: the extension points of the extended \
                                     use case (the target) where it applies, by id \
                                     or name; `add_member` on the use case adds \
                                     them."),
    });
    // The settings of classes and objects, which `create_element` and `update_element` take.
    let classes = json!({
        "abstract": flag("Classes, interfaces, operations: abstract (the name in italics)."),
        "classifier": text("Objects: the class they are an instance of (`rex : Hund`); \
                            lifelines: the class or actor they stand for (`k : Kunde`), an \
                            actor drawing the lifeline as a stick figure. By id or name; \"\" \
                            for none."),
        "slots": { "type": "object", "additionalProperties": { "type": "string" },
                   "description": "Objects: values of the attributes of their class, by \
                                   attribute name, e.g. {\"name\": \"\\\"Rex\\\"\", \"alter\": \
                                   \"3\"}; \"\" clears one." },
        "empty_slots": flag("Objects: list the attributes they give no value as bare names; \
                             true by default, false shows only the slots with a value."),
        "attribute_compartment": flag("Classes, interfaces, enumerations, data types: draw \
                                       the attribute compartment; true by default, false \
                                       leaves it out (with its attributes), as for a box \
                                       without attributes."),
        "operation_compartment": flag("Classes, interfaces, enumerations, data types: draw \
                                       the operation compartment; true by default, false \
                                       leaves it out (with its operations)."),
    });
    // The settings of traceability maps, which `create_diagram` and `update_element` take.
    let trace = json!({
        "root": id("Traceability maps: the element the map starts at (a class, requirement, use \
                     case, package, …)."),
        "depth": integer("Traceability maps: how many relationships away from the \
                          root the map goes; 1 by default.", 1, Some(50)),
        "show_targets": flag("Traceability maps: show what the root depends on, left of it; \
                              true by default."),
        "show_sources": flag("Traceability maps: show what depends on the root, right of it; \
                              true by default."),
        "show_diagrams": flag("Traceability maps: an element depends on the diagrams it owns; \
                               true by default."),
    });
    // Mind map topics, which `create_element` and `update_element` take.
    let topics = json!({
        "parent": id("Mind maps: the topic a `topic` branches off; the central topic if \
                       omitted. With `update_element`, moves it there (with its subtopics)."),
        "index": integer("Mind maps: the topic's place among its parent's subtopics, \
                          from 0; last if omitted.", 0, None),
        "side": { "type": "string", "enum": ["left", "right"],
                  "description": "Mind maps: the side of the central topic a main topic goes \
                                  on; the one with fewer topics if omitted." },
        "floating": flag("Mind maps: a floating topic, standing on its own at `x`, `y`."),
        "folded": flag("Mind maps: hide the topic's subtopics."),
        "cloud": flag("Mind maps: draw a cloud around the topic and its subtopics."),
        "color": text("Mind maps: the color of a main topic's branch or of a floating topic, \
                       e.g. `#66ccff`."),
    });
    // The time axis of timing diagrams, which `create_diagram` and `update_element` take.
    let axis = json!({
        "ticks": { "type": ["array", "integer"], "items": { "type": ["string", "number"] },
                   "description": "Timing diagrams: the ticks of the time axis, left to right: \
                                   their labels (e.g. [\"0\", \"t\", \"t+1\"]; \"\" for an \
                                   unlabeled tick), or how many ticks numbered from 0; a new \
                                   diagram has 10. Replacing them moves no times: states, \
                                   messages and constraints keep their ticks." },
        "unit": text("Timing diagrams: the unit written after the tick labels that are \
                      numbers other than 0 while `show_unit` is on, e.g. `ms`."),
        "show_unit": flag("Timing diagrams: write the `unit` after the tick labels."),
    });
    // A lifeline's lane on timing diagrams, which `create_element` and `update_element` take.
    let lane = json!({
        "states": strings("Lifelines on timing diagrams: the states they can be in, \
                           top to bottom, e.g. [\"Locked\", \"Open\"]. Changes to a \
                           state that keeps its name stay; those to a state left out \
                           go."),
        "timeline": { "type": "array",
                      "items": { "type": "object", "properties": {
                          "tick": { "type": "integer", "minimum": 0 },
                          "state": { "type": ["string", "integer"] },
                          "continuous": { "type": "boolean" } },
                          "required": ["tick", "state"] },
                      "description": "Lifelines on timing diagrams: when they change state, \
                                      replacing every change before: from `tick` (an index \
                                      of the axis, from 0) on, the lifeline is in `state` (a \
                                      name or an index of its states) until the next change; \
                                      before the first change nothing is drawn. With \
                                      `continuous` the line slopes to the next change's \
                                      state instead of stepping there. A change to the \
                                      state the lifeline is in already is dropped; [] \
                                      clears the timeline." },
    });
    // Times on timing diagrams, in ticks: 2.5 is halfway from the third tick to the fourth.
    let times = json!({
        "send": number("Messages on timing diagrams: when they are sent, in ticks (2.5 is \
                        halfway from tick 2 to tick 3); `connect` takes the next whole tick \
                        after the last message if omitted."),
        "receive": number("Messages on timing diagrams: when they arrive, in ticks, not before \
                           `send`; half a tick after `send` if omitted."),
        "from": number("Duration constraints on timing diagrams: where they start, in ticks."),
        "to": number("Duration constraints on timing diagrams: where they end, in ticks."),
        "at": number("Time constraints on timing diagrams: the time they mark, in ticks."),
    });
    // The settings of sequence diagrams, which `create_diagram` and `update_element` take.
    let sequence = json!({
        "message_numbers": flag("Sequence diagrams: number the messages (`1:`, `1.1:`); \
                                 true by default."),
        "flat_numbers": flag("Sequence diagrams: number the messages 1, 2, 3 from top to \
                              bottom instead of 1, 1.1, 1.2 by the call they belong to."),
        "return_values": flag("Sequence diagrams: show return values after the calls \
                               (`submit() : ok`); true by default."),
        "frame": flag("Sequence diagrams: draw the `sd` frame around the interaction; true \
                       by default."),
        "sysml": flag("Use case, sequence, state machine and activity diagrams: drawn as SysML's, \
                       with its header in the frame (`act [activity] Ride [Overview]`), and \
                       activity diagrams with `controlOperator`, `allocatePartition`, \
                       `continuousFlow` and `discreteFlow`; false by default."),
        "simple_states": flag("State machine diagrams: a state with no activities, internal \
                               transitions, regions or substates shows only its name, \
                               centered, as UML draws a simple state; false by default (a \
                               line below the name, as Astah draws every state)."),
        "dfd_notation": { "type": "string", "enum": names(&DFD_NOTATIONS),
                          "description": "Data flow diagrams: DeMarco (by default; processes as \
                                          circles) or Gane and Sarson (processes as rounded \
                                          boxes with their number and operation)." },
        "table_columns": { "type": "array",
                           "items": { "type": "string", "enum": ["id", "name", "text"] },
                           "description": "Requirement tables: the columns shown; all three by \
                                           default." },
        "table_order": { "type": "string", "enum": names(&TABLE_ORDERS),
                         "description": "Requirement tables: how the rows are sorted; \
                                         `structure` (by default) as the model lists the \
                                         requirements, nested ones below their parent." },
        "subpackages": flag("Requirement tables: also list the requirements of the packages \
                             inside the table's package; true by default."),
        "row_groups": flag("CRUD matrices: a row for each diagram the functions came from, \
                            summing up its rows; true by default."),
        "column_groups": flag("CRUD matrices: a column for each diagram the data came from, \
                               summing up its columns; true by default."),
        "row_totals": flag("CRUD matrices: a total row; true by default."),
        "column_totals": flag("CRUD matrices: a total column; true by default."),
        "process_ids": flag("CRUD matrices: a data flow process's number before its name; true \
                             by default."),
        "crud_physical_names": flag("CRUD matrices: ER entities by their physical names."),
        "add_to_axes": strings("CRUD matrices: diagrams or elements to put on the \
                                axes. A use case, activity, flowchart or data flow \
                                diagram adds a group of rows with the use cases, \
                                processes and actions it shows; an ER or class \
                                diagram a group of columns with its entities and \
                                classes; a single function or piece of data goes at \
                                the end of its axis."),
        "remove_from_axes": strings("CRUD matrices: diagrams (with their group) or \
                                     elements to take off the axes."),
        "cells": { "type": "array",
                   "items": { "type": "object", "properties": {
                       "function": { "type": "string" },
                       "data": { "type": "string" },
                       "access": { "type": "string",
                                   "description": "Any of C, R, U and D; empty clears it." } },
                       "required": ["function", "data"] },
                   "description": "CRUD matrices: what a function (use case, process, action) \
                                   does with data (ER entity, class, data store). It belongs to \
                                   the model: every matrix showing the pair shows it." },
        "levels": integer("Requirement tables: how many levels of requirements nested \
                           in requirements to list; 0 (by default) lists all.", 0, None),
    });
    // The settings of ER elements, which `update_element` takes.
    let er = json!({
        "weak": flag("ER entities: weak, identified through an owner entity (double frame)."),
        "associative": flag("ER entities: associative, a relationship that is also an entity."),
        "key": { "type": "string", "enum": ["", "primary", "partial"],
                 "description": "ER attributes: key (underlined) or partial key of a weak \
                                 entity (dotted)." },
        "derived": flag("ER attributes: derived (dashed ellipse)."),
        "multivalued": flag("ER attributes: multivalued (double ellipse)."),
        "identifying": flag("ER relationships: identifying a weak entity (double rhombus)."),
        "total": flag("ER participations: every entity takes part (double line). IS-A: every \
                       instance of the supertype is one of the subtypes."),
        "disjoint": { "type": "string", "enum": ["", "disjoint", "overlapping"],
                      "description": "IS-A: whether the subtypes exclude each other (d, o)." },
        "cardinality": text("ER participations: how often the entity takes part, read \
                             look-across, e.g. [0,1], [1,n], [0,m]; \"\" for none. The \
                             maximum is a number or one letter for many: n (also * or N), m \
                             for the second many, any other to tell more apart ([0,p], \
                             [1,q]), kept in lowercase. Chen diagrams with `ratios` show its \
                             maximum alone (1, n, m, q)."),
        "cardinality_here": text("ER participations of relationships of one or of three and \
                                  more entities: how often each instance of the entity takes \
                                  part, read at the entity, e.g. (1,n), as Chen diagrams with \
                                  `look_here` show it. Between two entities that is the other \
                                  participation's `cardinality`."),
        "role": text("ER participations: the entity's role, when it takes part twice."),
        "physical_name": text("ER entities and attributes: the name in the database."),
        "unique": flag("ER attributes: the column is UNIQUE."),
        "foreign_key": text("ER attributes: the id of the relationship or subtyping whose \
                             foreign key the column is (IE, IDEF1X: marked (FK)), or \"\"."),
        "discriminator": text("IS-A: the id of the supertype's attribute that tells the \
                               subtypes apart, or \"\"."),
        "datatype": text("ER attributes: the column's type, e.g. VARCHAR, or the name of an \
                          ER domain. ER domains: the type they are based on."),
        "length_precision": text("ER attributes and domains: length or precision, e.g. 10,2."),
        "not_null": flag("ER attributes and domains: NOT NULL."),
        "default_value": text("ER attributes and domains: the default."),
        "check": text("ER attributes and domains: a condition as SQL (`preis >= 0`; a domain's \
                       with VALUE), or \"\"."),
        "auto_increment": flag("ER attributes: the database numbers new rows (AUTO_INCREMENT, \
                                an identity column)."),
        "virtual": flag("ER attributes: a derived column whose expression (its default_value) \
                         is computed when read (VIRTUAL), not stored."),
        "on_delete": { "type": "string",
                       "enum": er_actions,
                       "description": "ER relationships: what their foreign keys do when a \
                                       referenced row is deleted; \"\" leaves it to the \
                                       database." },
        "on_update": { "type": "string",
                       "enum": er_actions,
                       "description": "ER relationships: what their foreign keys do when a \
                                       referenced key changes; \"\" leaves it to the \
                                       database." },
        "values": strings("ER domains: the values of an enumerated type."),
        "checks": strings("ER entities: conditions on the table's rows as SQL."),
        "indexes": { "type": "array",
                     "items": { "type": "object", "properties": {
                         "name": { "type": "string" },
                         "columns": { "type": "array", "items": { "type": "string" } },
                         "unique": { "type": "boolean" } } },
                     "description": "ER entities: the table's indexes by column names." },
    });
    // The settings of ER diagrams, which `update_element` takes.
    let er_diagram = json!({
        "notation": { "type": "string", "enum": notations,
                      "description": "ER diagrams: how they are drawn. Switching converts what \
                                      the diagram shows and keeps its entities in place: IE \
                                      and IDEF1X list the attributes in the tables and draw \
                                      relationships between two entities as lines." },
        "er_display": { "type": "string", "enum": ["attributes", "keys", "name"],
                        "description": "ER diagrams in IE or IDEF1X: what the tables list." },
        "physical_names": flag("ER diagrams in IE or IDEF1X: the names in the database."),
        "look_here": flag("ER diagrams in Chen: show cardinalities read at their entity, \
                           (min,max) of how often each instance takes part, instead of \
                           look-across. Turns `ratios` off."),
        "ratios": flag("ER diagrams in Chen: show cardinalities as Chen's ratios (1:1, 1:n, \
                        n:m), the maximum of each participation's `cardinality` alone \
                        ([1,1] as 1, [0,n] as n, [1,q] as q), instead of [min,max]. Turns \
                        `look_here` off."),
    });
    let structogram_schema = json!({
        "type": "object",
        "description": format!(
            "title (string), kind (program, sub, includable), keywords (a language code: {}), \
             comment, body (list of elements, each with `kind`: {})",
            Keywords::all().map(Keywords::code).collect::<Vec<_>>().join(", "),
            structogram::kind_names().join(", ")
        ),
    });
    vec![
        read_only(tool(
            "get_document",
            "The open project: its file, whether it has unsaved changes, whether it is the one \
             open in the UmlCraft app (live), its diagrams, the diagram shown and the selection, \
             and the folders files may be read from (`read`) and written to (`write`, also \
             read). A relative path is taken from the first write folder.",
            json!({}),
            &[],
        )),
        read_only(tool(
            "list_elements",
            "The model tree, or the part under `under`: id, kind and name of each element.",
            json!({
                "under": id("Element to list the contents of; the whole model if omitted."),
                "depth": number("Levels to list; all if omitted."),
            }),
            &[],
        )),
        read_only(tool(
            "get_element",
            "One element: kind, name, owner, its properties as stored, its members' text, its \
             children and the diagrams that show it.",
            json!({ "id": id("The element.") }),
            &["id"],
        )),
        read_only(tool(
            "check_model",
            "Checks the model as the app's model check does and lists what it found, errors \
             first, then warnings, then hints, each with its `rule`, the `element` to look at, \
             its `location` (owners joined by `::`), a `related` element where the rule has \
             one, and a `message`. Rules: duplicate-name, duplicate-operation, \
             abstract-operation, unimplemented-operation (errors); missing-name, type-as-text, \
             no-initial-node, unreachable, missing-guard (warnings); missing-type, \
             empty-enumeration, unconnected, not-on-diagram, lowercase-name (hints).",
            json!({
                "severity": { "type": "string", "enum": ["error", "warning", "hint"],
                              "description": "The least severe findings to list: `error` \
                                              lists errors only, `warning` errors and \
                                              warnings; all if omitted." },
            }),
            &[],
        )),
        read_only(tool(
            "get_structogram",
            "A structogram (Nassi-Shneiderman diagram) as the tree `create_structogram` takes, \
             with its owner and the operation whose method it shows.",
            json!({ "id": id("The structogram.") }),
            &["id"],
        )),
        read_only(tool(
            "get_diagram",
            "What a diagram shows: nodes with their element, kind, name and bounds as drawn; \
             lines with their element, ends and route (`waypoints`, `source_anchor`, \
             `target_anchor`, `line_shape`, `auto_route`); and the tools its kind offers for \
             `create_element` and `connect`. Sequence diagrams: messages with their height \
             `y`, fragments with the range of each operand, and the activation bars of each \
             lifeline (`bars`: `presentation`, `lifeline`, `top`, `bottom`), which `move_node` \
             moves and stretches and `remove_from_diagram` removes. Notes with their `text`, \
             use cases with their `extension_points`. Timing diagrams: the `ticks` of the \
             axis, `unit`, `show_unit`, the `lanes` top to bottom (lifeline, name, `states`, \
             `timeline`), the `messages` (sort, name, lifelines `from` and `to`, `send`, \
             `receive`) and the `constraints` (kind, text, lifeline, `from` and `to` and `y` \
             or `at`), times in ticks.",
            json!({ "diagram": id("The diagram; the one shown if omitted.") }),
            &[],
        )),
        read_only(tool(
            "render_diagram",
            "A diagram or structogram as a PNG image, as UmlCraft draws it.",
            json!({
                "diagram": id("The diagram or structogram; the one shown if omitted."),
                "scale": number("Pixels per unit, 0.5 to 2; default 1."),
            }),
            &[],
        )),
        read_only(tool(
            "screenshot",
            "The UmlCraft app's window as a PNG image, as the user sees it: title bar, ribbon, \
             model tree, properties, diagram tabs and canvas, also while other windows cover \
             it, while it is minimized or placed off screen (`set_window`). Only while the app \
             runs (on Windows); `render_diagram` draws a diagram without it.",
            json!({
                "scale": number("Size relative to the window's pixels, 0.25 to 1; default 1."),
            }),
            &[],
        )),
        tool(
            "set_window",
            "Sizes and places the UmlCraft app's window, for `screenshot`s that should not \
             disturb the user: `offscreen` puts it beyond the screens, where it keeps drawing \
             but nobody sees it, `minimized` to the taskbar, `screen` back where the user sees \
             it. Never takes the focus. Without arguments it only tells the window's size, \
             place and scale (2 at 200 %). Only while the app runs (on Windows).",
            json!({
                "width": number("Width in the pixels of `screenshot` (physical pixels)."),
                "height": number("Height in the pixels of `screenshot`."),
                "placement": { "type": "string", "enum": ["screen", "offscreen", "minimized"] },
            }),
            &[],
        ),
        tool(
            "set_view",
            "Changes how the UmlCraft app looks: its theme and language (both are the user's \
             settings, which the app keeps; set them back when done) and the zoom of the \
             diagram or structogram shown. Only while the app runs.",
            json!({
                "theme": { "type": "string", "enum": ["light", "dark", "system"] },
                "language": {
                    "type": "string",
                    "description": "A language code of the user interface such as en or de, or system.",
                },
                "zoom": {
                    "description": "\"fit\" for the whole diagram, or a percentage such as 100.",
                    "oneOf": [{ "type": "string", "enum": ["fit"] }, { "type": "number" }],
                },
            }),
            &[],
        ),
        tool(
            "set_display",
            "Sets how diagrams are drawn beyond what the project stores, for drawing, sizing \
             boxes and exporting alike, so that diagrams look the same wherever they are made. \
             All off, they look as in Astah. In the app these are the user's settings, which it \
             keeps; without the app the session starts with the app's saved settings. Omitted \
             flags stay; the reply gives all of them.",
            json!({
                "visibility_column": flag("Members show their visibility (+ − # ~) in a column \
                                           of its own, so that all names of a compartment start \
                                           in one line, and a minus as wide as a plus."),
                "abstract_stereotype": flag("Abstract classes show «abstract» above their \
                                             name instead of {abstract} below it."),
                "read_only_constraint": flag("Read-only attributes end in {readOnly}."),
                "guillemets": flag("Stereotypes and keywords stand in guillemets, as UML \
                                    writes them: «include», «interface», «create» instead of \
                                    <<include>>."),
            }),
            &[],
        ),
        tool(
            "select",
            "Selects elements on the diagram shown, as a click would; the properties panel \
             shows the first. An empty list clears the selection. In a structogram `path` \
             selects one element, named as for `edit_structogram` (`body.1.then.0`), and the \
             structogram's own id in `ids` selects it as a whole; the properties panel then \
             edits it.",
            json!({
                "ids": {
                    "type": "array",
                    "items": { "type": "string" },
                    "description": "Elements or their presentations on the diagram.",
                },
                "path": text("In a structogram: the element to select, e.g. `body.1.then.0`."),
                "diagram": id("The diagram or structogram, shown first; the one shown if \
                               omitted."),
            }),
            &[],
        ),
        tool(
            "create_diagram",
            "Creates a diagram (sequence, activity and state machine diagrams inside a new \
             interaction, activity or state machine of the same name) and shows it. An \
             `object` diagram is a class diagram whose tools start with `object` and `link` \
             (every class diagram has them). A `mind_map` replies with its `central` topic. \
             A `traceability_map` shows what its `root` depends on (left) and what depends on \
             it (right), followed `depth` relationships far; it is computed from the model, \
             and `get_diagram` lists its `topics`. A `timing` diagram (inside a new \
             interaction) shows the states of lifelines along a time axis of `ticks` and \
             replies with them. SysML's `internal_block` and `parametric` diagrams show the \
             inside of the block given as `owner`.",
            merged(
                json!({
                    "kind": { "type": "string", "enum": kinds },
                    "name": text("Its name."),
                    "owner": id("Package (or class) to put it in; the model's root if omitted."),
                    "notation": { "type": "string", "enum": notations,
                                  "description": "ER diagrams: Chen (by default), IE with \
                                                  crow's feet, or IDEF1X. IE and IDEF1X have \
                                                  identifying, non-identifying, many-to-many \
                                                  and subtype lines drawn from parent to \
                                                  child, which copy the parent's key into the \
                                                  child." },
                }),
                &[&sequence, &trace, &axis],
            ),
            &["kind", "name"],
        ),
        tool(
            "create_element",
            "Creates an element with a diagram tool (`class`, `interface`, `actor`, `useCase`, \
             `lifeline`, `action`, `state`, `component`, `node`, `note`, … as `get_diagram` \
             lists them) and shows it on the diagram, at `x`, `y` or right of what is there. \
             It goes into the package that owns the diagram (states into the state drawn \
             around them). On composite structure diagrams a `part` becomes an attribute of \
             the class drawn around it, which grows to hold it, and a `port` sits on the \
             border of a class or a part; `on` names that class or part instead of `x`, `y`. \
             A port on a part belongs to the class that is the part's type, so type the part \
             first (`update_element` with the member `text`, e.g. `engine : Engine`). \
             SysML's `valueProperty` and `constraintProperty` are placed like a `part`, a \
             `constraintParameter` like a `port`. On \
             activity diagrams an `inputPin` or `outputPin` belongs to the action at or near \
             `x`, `y` (or `on`) and sits just outside its border; with `on` it goes where its \
             name and properties stay clear of the other pins' texts (the left side for input \
             pins, the right for output pins), the action growing if needed; an \
             `activityParameter` sits \
             on the diagram's frame, which is added when missing. A `callBehavior` action calls \
             the activity `update_element` gives it as `calls`; `activityConnector`s of the \
             same name continue a flow. On state machine diagrams a `submachineState` stands \
             for another state machine (the first there is, else a new one; `update_element` \
             changes it as `submachine`); an `entryPoint` or `exitPoint` sits on the border of \
             the state at or near `x`, `y` (or `on`), else on the diagram's frame; a \
             `stubState` goes into the submachine state there (or `on`). On sequence diagrams \
             a `stateInvariant` (its `name` is the condition, e.g. `x > 0`) or a `termination` \
             (the × that ends a lifeline) goes on the lifeline `on`, with its top at `y` or \
             below everything; a termination stays below what happens on its lifeline. \
             Duration and time constraints are drawn with `connect`. On requirement diagrams \
             a `requirement` or `testCase` gets its identifier and text with \
             `update_element`; its box grows to hold the text. On a mind map a `topic` (its \
             `name` is its text) branches off `parent` (the central topic if omitted), at \
             `index` among its siblings and, as a main topic, on `side`; with `floating` it \
             stands on its own at `x`, `y`. Topics are laid out automatically; the reply's \
             `element` is the topic's id, which `parent`, `connect` and `update_element` \
             take. On a timing diagram a `lifeline` gets a lane below the others (no `x`, \
             `y`), with its `states` and `timeline`; the reply's `presentation` is the lane.",
            merged(
                json!({
                    "diagram": id("The diagram."),
                    "tool": text("The diagram tool."),
                    "name": text("Its name; a free default name if omitted. A `comment` \
                                  (note) shows it as its text, lines joined with \\n."),
                    "x": number("Left edge; without `y`, the top is that of a free spot (a \
                                 lifeline's `x` alone places it)."),
                    "y": number("Top edge; without `x`, the left edge is that of a free spot."),
                    "on": id("Composite structure diagrams: the class (or part) a part goes into or \
                              a port goes on; activity diagrams: the action a pin goes on; state \
                              machine diagrams: the state an entry or exit point goes on, the \
                              submachine state a stub state goes into; when `x` and `y` are not \
                              given. Sequence diagrams: the lifeline a state invariant or \
                              termination goes on, with or without `y`."),
                }),
                &[&activity_node, &classes, &topics, &lane],
            ),
            &["diagram", "tool"],
        ),
        tool(
            "create_model_element",
            "Creates an element in the model tree only, without showing it, e.g. a class or \
             package under `owner`. `tool` is a diagram tool name as for `create_element`, or \
             `erDomain` for a named column type of ER diagrams (a domain or enumeration, set \
             with `update_element`), which columns take by its name as their datatype, or \
             `extensionPoint` for an extension point of the use case `owner`.",
            json!({
                "owner": id("The package or element to put it in."),
                "tool": text("The kind, as a diagram tool name (`class`, `package`, …)."),
                "name": text("Its name."),
            }),
            &["owner", "tool", "name"],
        ),
        tool(
            "show_element",
            "Shows an existing element on a diagram, with the lines to elements the diagram \
             already shows.",
            json!({
                "diagram": id("The diagram."),
                "element": id("The element."),
                "x": number("Left edge."),
                "y": number("Top edge."),
            }),
            &["diagram", "element"],
        ),
        tool(
            "connect",
            "Draws a relationship between two elements shown on a diagram (`association`, \
             `generalization`, `realization`, `dependency`, `include`, `extend`, `flow`, \
             `transition`, `message`, `reply`, `noteAnchor`, … as `get_diagram` lists them); \
             UmlCraft refuses what UML does not allow. `source` and `target` are elements or \
             their presentations. Generalization runs from the specific to the general, \
             realization from the class to the interface. Messages go below the others unless \
             `y` is given; those sent from a lifeline that is busy with a call it has not \
             answered yet continue that call's bar. `foundMessage` (from outside the \
             interaction) and `lostMessage` (to outside) take one lifeline, as `source`; a \
             lost message is drawn as a reply (it mostly answers a found one) until \
             `update_element` gives it another `sort`. A `durationConstraint` runs from the \
             message `source` to the message `target` (`name` is the constraint without \
             braces, e.g. `d..3*d`); a `timeConstraint` goes on the one message `source` \
             (e.g. `t..t+3`). A line other than a message may be given its route by hand \
             (`waypoints`, anchors, `line_shape`) instead of the one UmlCraft lays out, e.g. \
             a recursive relationship around its entity. An `extend` runs from the extending \
             use case to the extended one and may take its `condition` and \
             `extension_points`. A `constraint` (class diagrams) joins two associations, \
             `source` and `target`, with a dashed line between the middles of their lines; \
             `name` is the constraint, `xor` unless given (drawn `{xor}`). On requirement \
             diagrams `containment` runs from a requirement to one it contains (which moves \
             into it in the model tree; the line ends in a circled plus at the container), \
             `deriveReqt` from the derived requirement to the one it comes from, `copyReqt` \
             from the copy to the original, `satisfy` from what satisfies a requirement (a \
             class, use case, …) to it, `verify` from a test case to the requirement it \
             verifies, `refine` from what refines a requirement to it, `trace` from a \
             requirement to the one it is traced to. On mind maps `topicLink` draws a dashed \
             arrow from one topic to another. On timing diagrams `source` and `target` are \
             lifelines or their lanes and places are times in ticks: a `message`, \
             `asyncMessage` or `reply` runs from `source` at `send` to `target` at \
             `receive`; a `durationConstraint` spans the lifeline `source` from `from` to \
             `to`, its line at height `y` (near the bottom of the lane if omitted); a \
             `timeConstraint` marks the lifeline `source` at `at`; `name` is the \
             constraint without braces, e.g. `d..3*d`.",
            merged(
                json!({
                    "diagram": id("The diagram."),
                    "tool": text("The relationship tool."),
                    "source": id("Element or presentation it starts at."),
                    "target": id("Element or presentation it ends at; not for found and lost messages and time constraints."),
                    "y": number("Sequence diagrams: the height of the message. Timing \
                                 diagrams: the height of a duration constraint's line."),
                    "operand": id("Sequence diagrams, instead of `y`: the operand of a \
                                   combined fragment the message goes into, at its end (the \
                                   operand grows to hold it), e.g. the `else` operand of an \
                                   `alt` that `wrap_in_fragment` replied with."),
                    "name": text("Its name, e.g. a message's or an association's; a call's may be `name(arguments)`; a transition's label `trigger [guard] / effect`."),
                    "allow_invalid": flag("Draw an association UML does not allow, between two \
                                           actors or two use cases, e.g. for an exercise in \
                                           finding mistakes."),
                    "source_end": ends["source_end"],
                    "target_end": ends["target_end"],
                }),
                &[&route, &extend, &times],
            ),
            &["diagram", "tool", "source"],
        ),
        tool(
            "add_member",
            "Adds an attribute, operation or enumeration literal to a classifier, written as \
             in a class box: `- name : String [0..1] = \"x\"`, `+ total(tax : double) : int`, \
             `RED`. Types name classes of the model or are kept as text. ER entities take \
             columns, `name` or `name : TYPE(length)`: rows of their tables in IE and IDEF1X. \
             States take their internal activities and transitions as listed in the state: \
             `entry / light on`, `do / blink`, `exit / light off` (each replaces the one \
             before), else an internal transition `trigger [guard] / effect`. Use cases take \
             extension points, by name (`Device lent`), which they list below their name and \
             «extend»s name in `extension_points`.",
            json!({
                "owner": id("The class, interface, enumeration or data type, the ER entity, \
                             the state, or the use case."),
                "text": text("The member as it reads in the box; `{static}` or \
                              `{abstract}` in it make it static or abstract."),
                "key": flag("ER columns: part of the primary key."),
                "static": flag("Attributes and operations: static (underlined)."),
                "abstract": flag("Operations: abstract (in italics)."),
            }),
            &["owner", "text"],
        ),
        tool(
            "wrap_in_fragment",
            "Puts messages of a sequence diagram into a new combined fragment, together with \
             everything drawn between them; they must lie in the same interaction or operand. \
             An `alt` gets an `else` operand. The reply lists the fragment's operands.",
            json!({
                "diagram": id("The sequence diagram."),
                "items": strings("The messages, fragments or interaction uses."),
                "operator": { "type": "string",
                              "enum": operators,
                              "description": "`opt` if omitted." },
                "guard": text("The first operand's guard, without brackets."),
            }),
            &["diagram", "items"],
        ),
        tool(
            "create_structogram",
            &structogram_format(),
            json!({
                "structogram": structogram_schema.clone(),
                "owner": id("Package or class to put it in; the operation's class, else the \
                             project, if omitted."),
                "operation": id("The operation whose method it shows."),
            }),
            &["structogram"],
        ),
        tool(
            "update_structogram",
            "Changes a structogram: what the given tree sets (as for `create_structogram`; \
             `body` replaces the whole content), and the operation it shows (\"\" for none).",
            json!({
                "id": id("The structogram."),
                "structogram": structogram_schema,
                "operation": id("The operation whose method it shows, or \"\" for none."),
            }),
            &["id"],
        ),
        tool(
            "edit_structogram",
            "Changes one element of a structogram: inserts `element` (an element of the tree \
             `create_structogram` takes) at `path`, replaces the element there or removes it. \
             A path names a list and an index, as `get_structogram` nests them: `body.2`, \
             `body.1.then.0`, `body.0.else.3`, `body.4.body.0` (in a loop or try), \
             `body.0.branches.1.body.0` (in a case), `body.0.branches.1.0` (in a parallel \
             element); the index may be the list's length to append.",
            json!({
                "id": id("The structogram."),
                "action": { "type": "string", "enum": ["insert", "replace", "remove"] },
                "path": text("Where, e.g. `body.1.then.0`."),
                "element": { "type": "object",
                             "description": "For insert and replace: the element, with `kind`." },
            }),
            &["id", "action", "path"],
        ),
        tool(
            "add_operand",
            "Adds an operand at the bottom of a combined fragment (`alt`, `par`, …) of a \
             sequence diagram, with room for it in the fragment's frames.",
            json!({
                "fragment": id("The combined fragment."),
                "guard": text("The operand's guard, without brackets, e.g. `x > 0` or `else`."),
            }),
            &["fragment"],
        ),
        tool(
            "update_element",
            "Changes an element: its name, a member's text (as for `add_member`), its \
             documentation or its stereotypes; a message's sort, guard, arguments, return \
             value and operation; a combined fragment's operator (an `alt` gets an `else` \
             operand) and the lifelines a fragment or interaction use covers (its frame then \
             spans them); the guard of an operand, flow or transition; the type, state, \
             ordering, upper bound, stream, control, effect and exception of an object node, \
             pin or activity parameter (a control pin, an exception pin); \
             the activity a call behavior action calls; the state machine a submachine state \
             stands for; a state's entry, do and exit activities and its orthogonal regions \
             (`regions`; `get_diagram` gives their bounds, a state created at `x`, `y` in one \
             goes into it); the `trigger [guard] / \
             effect` of a transition or internal transition (as `text`); the constraints of an element (members show them after their text, \
             lines below their name); on every diagram showing it, the shared style of a \
             generalization (one triangle for all generalizations to its general element) \
             or realization (one triangle for all realizations of its interface) \
             and whether a class «boundary», «control» or «entity» is drawn as its icon, \
             an interface as a circle or socket; \
             whether a sequence diagram shows message numbers, return values and its frame; \
             whether a state machine diagram draws simple states with their name only; \
             the ends of associations and links (role, multiplicity, navigability, \
             aggregation); abstract classes and operations, static attributes and operations; \
             an object's class and the values of its slots; the settings of ER entities, attributes, relationships, IS-As and participations \
             (weak, key, cardinality, …); the route of a line (`waypoints`, anchors, \
             `line_shape`, `auto_route`, as `get_diagram` lists them), also of a line given \
             by its presentation, such as a note anchor; the condition and extension points of \
             an extend; the text of a comment (note); the identifier and text of a \
             requirement, the identifier of a test case; a mind map topic's text (`name`), \
             `parent`, `index`, `side`, `folded`, `cloud` and branch `color`; on timing \
             diagrams a lifeline's `states` and `timeline`, the axis of the diagram (`ticks`, \
             `unit`, `show_unit`), when a message is sent and received (`send`, `receive`), \
             a duration constraint's `from`, `to` and `y`, a time constraint's `at` (also \
             given by their presentation).",
            merged(
                json!({
                    "id": id("The element."),
                    "name": text("New name."),
                    "text": text("Attributes and operations: the whole member as text; \
                                  transitions and internal transitions: `trigger [guard] / \
                                  effect`; comments (notes): the text they show, lines \
                                  joined with \\n (`name` sets it too); requirements: what \
                                  they require, shown as `text = …` and broken into lines \
                                  to the box's width."),
                    "identifier": text("Requirements and test cases: their id, shown as \
                                        `Id = …`, e.g. `REQ-1`. Data flow processes: their \
                                        number, e.g. `1.2`."),
                    "entry": text("States: the entry activity, without `entry /`; \"\" for none."),
                    "do": text("States: the do activity, without `do /`; \"\" for none."),
                    "exit": text("States: the exit activity, without `exit /`; \"\" for none."),
                    "regions": integer("States: divide into this many orthogonal \
                                        regions (more than it has; `delete_element` \
                                        removes one). Its substates go into the region \
                                        they are drawn in. The reply lists the \
                                        regions.", 2, Some(99)),
                    "side_by_side": flag("States divided into regions for the first time: the \
                                          regions side by side instead of one below the other."),
                    "documentation": text("New documentation."),
                    "stereotypes": { "type": "array", "items": { "type": "string" } },
                    "guard": text("Messages, operands, flows, transitions: the guard, without brackets."),
                    "rate": text("Flows, object nodes, pins and activity parameters: SysML's rate, \
                                  e.g. `5/s`; empty for none."),
                    "probability": text("Flows out of a decision or an object node: SysML's \
                                         probability, e.g. `0.9`; empty for none."),
                    "activator": text("Messages of communication diagrams: the id of the message \
                                       whose handling sends this one, which numbers it after \
                                       that one (2.1 after 2); empty for none."),
                    "detail": text("Data flow processes: the id of the data flow diagram that \
                                    shows their inside; empty for none."),
                    "both_ways": flag("Data flows: the data flows both ways, with an arrowhead \
                                       at either end."),
                    "sort": { "type": "string", "enum": names(&SORTS) },
                    "arguments": { "type": ["string", "null"],
                                   "description": "Messages: the arguments, written between the \
                                                   parentheses; null for no parentheses, as a \
                                                   signal is written (an asynchronous message \
                                                   named without them has none)." },
                    "return_value": text("Replies: the value they return."),
                    "operation": text("Messages: the id of the operation it calls, or \"\" for none. \
                                       Data flow processes: who or what performs them, shown \
                                       in Gane and Sarson's notation."),
                    "operator": { "type": "string", "enum": operators },
                    "covered": strings("Fragments and interaction uses: the lifelines \
                                        covered; all if empty."),
                    "submachine": text("Submachine states: the id of the state machine they stand \
                                        for, or of its diagram."),
                    "constraints": strings("The element's constraints without braces, \
                                            e.g. [\"age >= 18\"]; [] for none."),
                    "shared_style": { "type": "string",
                                      "enum": names(&SHARED_STYLES),
                                      "description": "Generalizations: share one triangle with \
                                                      the other generalizations to the same \
                                                      general element, joining on a horizontal \
                                                      (vertical style) or vertical line. \
                                                      Realizations alike, with the other \
                                                      realizations of the same interface (not \
                                                      one drawn as a circle). An element has \
                                                      one shared tree: sharing one kind makes \
                                                      the other separate lines again." },
                    "icon": { "type": "boolean",
                              "description": "Interfaces: drawn as a circle (ball) with the \
                                              name below instead of a box. Classes whose \
                                              first stereotype is boundary, control \
                                              or entity: drawn as the robustness icon. \
                                              Lifelines standing for an actor or such a \
                                              class: the head drawn as its icon (an actor's \
                                              is on by default)." },
                    "socket": { "type": "boolean",
                                "description": "Interfaces: drawn as the socket of a required \
                                                interface, a half circle open away from its \
                                                line (true also sets `icon`); false makes a \
                                                socket a circle again." },
                }),
                &[
                    &activity_node,
                    &er,
                    &er_diagram,
                    &sequence,
                    &ends,
                    &classes,
                    &route,
                    &extend,
                    &topics,
                    &trace,
                    &axis,
                    &lane,
                    &times,
                    &json!({
                        "y": number("Duration constraints on timing diagrams: the height of \
                                     their line."),
                        "static": flag("Attributes and operations: static (underlined)."),
                        "diagram": id("Lines: the diagram whose drawing of the line takes the \
                                       route; needed only when several diagrams show it."),
                    }),
                ],
            ),
            &["id"],
        ),
        tool(
            "move_node",
            "Moves a node of a diagram, or gives it another size, as dragging does: what lies \
             in it (substates, the contents of a package or swimlane) moves along, and on \
             state machine diagrams a state moved into another one becomes its substate (out \
             of it, no longer). In a sequence diagram it also moves a message (to height `y`) or a fragment (its top to `y`) as dragging \
             does: into the interaction or operand found there, with the bar a message starts; \
             `get_diagram` gives the heights of messages and operands. An activation bar (its \
             presentation from `get_diagram`) takes a new top `y` and `height`, e.g. one bar \
             from a lifeline's first message to its last; bars it then covers stay nested in \
             it until `remove_from_diagram` removes them, and messages added later start their \
             own bars as usual. A lifeline's `height` is how far down it runs from the top of \
             its head, as when its end is dragged, though not above its last message, bar or \
             fragment; its head keeps its size. A box given a `width` or `height` keeps that \
             size instead of fitting its content.",
            json!({
                "diagram": id("The diagram."),
                "node": id("The element or its presentation: a node, a message, or an \
                            activation bar's presentation."),
                "x": number("Left edge; kept if omitted. Not for activation bars."),
                "y": number("Top edge, kept if omitted; or a message's height, which a message \
                             needs."),
                "width": number("New width. Not for activation bars."),
                "height": number("New height; for a lifeline, its length from the top of its \
                                  head."),
            }),
            &["diagram", "node"],
        ),
        tool(
            "arrange_diagram",
            "Lays out a diagram other than a sequence diagram in layers (generals above their \
             specifics, wholes above their parts, flows and transitions from step to step, \
             actors beside the system boundary; partitions stay columns and regions keep what \
             they hold) and routes its lines; with `nodes` only those, where they are, pushing \
             others aside. Without a direction, state machines, use case and ER diagrams run \
             to the right and the others down. Timing diagrams lay themselves out; arranging \
             one changes nothing.",
            json!({
                "diagram": id("The diagram."),
                "direction": { "type": "string", "enum": ["down", "right"] },
                "nodes": strings("Elements or presentations to arrange; all if omitted."),
            }),
            &["diagram"],
        ),
        tool(
            "tidy_diagram",
            "Tidies a diagram without changing where its nodes are relative to each other: \
             lines up what is almost lined up, makes almost straight lines straight, evens out \
             almost equal gaps, moves overlapping nodes apart by as little as it can and puts \
             the nodes on the 10 px grid; containers grow around what they hold, and \
             right-angled lines at what moved are routed again. With `nodes` only those move. \
             Not for sequence and timing diagrams, mind maps, tables, matrices and \
             traceability maps.",
            json!({
                "diagram": id("The diagram."),
                "nodes": strings("Elements or presentations to tidy; all if omitted."),
            }),
            &["diagram"],
        ),
        tool(
            "route_lines",
            "Routes lines of a diagram at right angles around the nodes; they follow their \
             nodes from then on.",
            json!({
                "diagram": id("The diagram."),
                "lines": strings("Line presentations or relationships; all if omitted."),
            }),
            &["diagram"],
        ),
        tool(
            "delete_element",
            "Deletes an element from the model, with what it owns and the relationships to it, \
             on every diagram. A presentation without element (note anchor, free text) is \
             removed from its diagram.",
            json!({ "id": id("The element or presentation.") }),
            &["id"],
        ),
        tool(
            "remove_from_diagram",
            "Removes a node or line from a diagram, or an activation bar of a sequence diagram; \
             the element stays in the model.",
            json!({
                "diagram": id("The diagram."),
                "id": id("The element or its presentation (bars: from `get_diagram`)."),
            }),
            &["diagram", "id"],
        ),
        tool(
            "batch",
            "Runs several tools one after the other as one change, which one undo takes back. \
             If one fails, the model is not changed (files exported before stay). A string \
             argument `$2.element` stands for the field `element` of the reply of the call at \
             index 2 (from 0), so later calls can use what earlier ones created; a leading \
             `$$` is a plain `$` (`$$0` is the text `$0`). Not for undo, \
             redo, batch, open_file, new_document, save_file and set_display.",
            json!({
                "calls": {
                    "type": "array",
                    "items": {
                        "type": "object",
                        "properties": {
                            "tool": text("The tool's name."),
                            "arguments": { "type": "object" },
                        },
                        "required": ["tool"],
                    },
                },
                "label": text("What the change is called in the undo history."),
            }),
            &["calls"],
        ),
        tool("undo", "Undoes the last change.", json!({}), &[]),
        tool("redo", "Redoes the last undone change.", json!({}), &[]),
        tool(
            "open_diagram",
            "Shows a diagram or structogram (in the app: brings its tab to the front).",
            json!({ "diagram": id("The diagram or structogram.") }),
            &["diagram"],
        ),
        tool(
            "new_document",
            "Starts a new project with one class diagram, or with `sample` the sample project \
             (Velo, every diagram kind; the app's File › Open sample project). In the app only \
             when the open project has no unsaved changes.",
            json!({
                "name": text("The project's name."),
                "sample": { "type": "boolean", "description": "The sample project." },
            }),
            &[],
        ),
        tool(
            "import_mermaid",
            "Makes diagrams from Mermaid code (`text`): class diagrams (classDiagram), state \
             machines (stateDiagram-v2), sequence diagrams (sequenceDiagram, fragments \
             included), ER diagrams in IE notation (erDiagram), requirement diagrams \
             (requirementDiagram), flowcharts (flowchart, graph) and mind maps (mindmap); \
             Markdown with ```mermaid blocks makes one per block. The diagrams are laid out \
             by UmlCraft, as one undo step, the last one shown. The reply lists them, the \
             lines not read (`skipped`: styling is left out silently) and what \
             UmlCraft refused to draw (`failed`).",
            json!({
                "text": text("The Mermaid code, or Markdown with Mermaid blocks."),
                "owner": id("Package to put the diagrams in; the model's root if omitted."),
                "name": text("The name of a diagram without a title; `Mermaid` if omitted."),
            }),
            &["text"],
        ),
        tool(
            "open_file",
            "Opens a UmlCraft project (.ucraft) from a read or write folder. In the app only when \
             the open project has no unsaved changes.",
            json!({ "path": text("The file.") }),
            &["path"],
        ),
        tool(
            "save_file",
            "Saves the project as .ucraft: to `path` in a write folder (making the folders on \
             the way that are missing), or to its own file unless that lies in a folder that \
             may only be read. Another file that exists is replaced only with `overwrite`.",
            json!({
                "path": text("Where to save; the project's file if omitted."),
                "overwrite": flag("Replace another file at `path` if it exists."),
            }),
            &[],
        ),
        tool(
            "export_image",
            "Writes a diagram or structogram as an SVG, PNG or PDF image to a write folder (by \
             the extension); a structogram also as a Structorizer file (.nsd). A very large \
             diagram comes out as a smaller PNG. A PDF keeps lines and text as vectors, its \
             text searchable, and can hold several diagrams, a page each. With `lifelines_only` \
             a sequence diagram becomes a template to complete by hand, for a worksheet or an \
             exam; the diagram itself stays as it is. An existing file is replaced only with \
             `overwrite`.",
            json!({
                "diagram": id("The diagram or structogram; the one shown if omitted."),
                "diagrams": { "type": "array", "items": { "type": "string" },
                              "description": "Instead of `diagram`, for a .pdf: the diagrams \
                                              and structograms, a page each, in this order." },
                "page": { "type": "string", "enum": ["fit", "a4", "a3", "letter"],
                          "description": "For a .pdf: pages as large as each drawing (fit, \
                                          the default), or sheets of paper, turned to the \
                                          drawing, which keeps its size unless it is larger." },
                "lifelines_only": flag("Sequence diagrams: only the lifelines, their heads and \
                                        dashed lines, and the frame if shown, where they \
                                        are; no messages, activation bars, fragments or \
                                        notes."),
                "lifeline_height": number("With `lifelines_only`: how long the dashed lines \
                                           are, in the diagram's units (72 an inch), from \
                                           below the topmost head; all end at the same height. \
                                           The frame's bottom edge follows. As in the diagram if \
                                           omitted."),
                "path": text("The file: .svg, .png, .pdf, or .nsd for a structogram."),
                "overwrite": flag("Replace the file if it exists."),
            }),
            &["path"],
        ),
        tool(
            "export_sql",
            "Writes the entities of an ER diagram as CREATE TABLE statements: relationships \
             become foreign keys, many-to-many relationships tables of their own, subtypes take \
             their supertype's key. Returns the SQL, or writes it to `path` in a write folder \
             (an existing file only with `overwrite`).",
            json!({
                "diagram": id("The ER diagram; the one shown if omitted."),
                "dialect": { "type": "string", "enum": names(&DIALECTS),
                             "description": "The SQL dialect; the one the diagram was \
                                             imported from if omitted, else mysql." },
                "path": text("The .sql file (`.sql` is added if missing); the SQL comes back \
                              in the reply if omitted."),
                "overwrite": flag("Replace the file if it exists."),
            }),
            &[],
        ),
    ]
}

/// The schema of each argument, by tool.
fn arguments() -> &'static HashMap<String, serde_json::Map<String, Value>> {
    static ARGUMENTS: OnceLock<HashMap<String, serde_json::Map<String, Value>>> = OnceLock::new();
    ARGUMENTS.get_or_init(|| {
        list()
            .iter()
            .filter_map(|tool| {
                let name = tool["name"].as_str()?.to_owned();
                let properties = tool["inputSchema"]["properties"].as_object()?;
                Some((name, properties.clone()))
            })
            .collect()
    })
}

/// Why `args` do not suit tool `name`: an argument of another JSON type than its schema says
/// (`"true"` for a boolean, `"primary"` for one), or a text its schema's `enum` does not list,
/// which the tools would otherwise read as missing and ignore. Only the arguments themselves
/// are checked, not what objects and lists hold.
pub(super) fn wrong_arguments(name: &str, args: &Value) -> Option<String> {
    let schemas = arguments().get(name)?;
    let mut why = Vec::new();
    for (key, value) in args.as_object()? {
        let Some(schema) = schemas.get(key) else { continue };
        let types: Vec<&str> = match &schema["type"] {
            Value::String(t) => vec![t.as_str()],
            Value::Array(ts) => ts.iter().filter_map(Value::as_str).collect(),
            _ => continue,
        };
        if !types.iter().any(|t| is_type(value, t)) {
            why.push(format!("`{key}` is {}, not {}", types.join(" or "), json_type(value)));
        } else if let (Some(allowed), Some(text)) = (schema["enum"].as_array(), value.as_str())
            // Exactly as listed: the tools compare them so.
            && !allowed.iter().any(|a| a.as_str() == Some(text))
        {
            let allowed: Vec<&str> = allowed.iter().filter_map(Value::as_str).collect();
            why.push(format!("`{key}` is one of {}, not `{text}`", backticked(&allowed)));
        }
    }
    (!why.is_empty()).then(|| format!("`{name}`: {}", why.join("; ")))
}

fn is_type(value: &Value, t: &str) -> bool {
    match t {
        "string" => value.is_string(),
        "number" => value.is_number(),
        "integer" => value.is_i64() || value.is_u64(),
        "boolean" => value.is_boolean(),
        "array" => value.is_array(),
        "object" => value.is_object(),
        "null" => value.is_null(),
        _ => true,
    }
}

fn json_type(value: &Value) -> String {
    match value {
        Value::Null => "null".to_owned(),
        Value::Bool(b) => format!("a boolean ({b})"),
        Value::Number(n) => format!("a number ({n})"),
        Value::String(s) => format!("a string (\"{s}\")"),
        Value::Array(_) => "an array".to_owned(),
        Value::Object(_) => "an object".to_owned(),
    }
}

/// Why `args` do not suit tool `name`: an argument its schema does not name, which would
/// otherwise be ignored without a word (a misspelt key, or a setting the tool does not have).
pub(super) fn unknown_arguments(name: &str, args: &Value) -> Option<String> {
    let known = arguments().get(name)?;
    let unknown: Vec<&str> =
        args.as_object()?.keys().map(String::as_str).filter(|k| !known.contains_key(*k)).collect();
    match unknown[..] {
        [] => None,
        [key] => Some(format!("`{name}` has no argument `{key}`")),
        _ => Some(format!("`{name}` has no arguments {}", backticked(&unknown))),
    }
    .map(|why| {
        let mut known: Vec<&str> = known.keys().map(String::as_str).collect();
        known.sort_unstable();
        format!("{why}; it takes {}", backticked(&known))
    })
}
