# Mind maps

A mind map (`mind_map`) collects ideas around one central topic. Its topics are drawings, not
model elements: they appear in `get_diagram`'s `nodes` (kind `topic`), not in the model tree.
UmlCraft lays them out by itself, as Astah does: main topics to the left and right of the
central topic, each branch in its own color, subtopics beside their parent. There is no need
for `arrange_diagram` or positions, except for floating topics.

## Topics

- `create_diagram` with `kind: "mind_map"` replies with the `central` topic, named like the
  diagram; its text can be changed with `update_element` (`name`).
- `create_element` with `tool: "topic"` and the topic's text as `name` adds a topic below
  `parent` (the central topic if omitted), last among its siblings or at `index`. A main
  topic goes on the `side` (`left` or `right`) given, else on the side with fewer topics, and
  takes the next branch color unless `color` gives one.
- `floating: true` with `x`, `y` makes a floating topic, a small map of its own beside the
  central one; topics can branch off it as `parent`.
- `update_element` on a topic changes its text (`name`), moves it with its subtopics
  (`parent`, `index`), switches a main topic's `side`, folds it (`folded`), draws a cloud
  around it and its subtopics (`cloud`) or sets its branch `color`.
- `delete_element` removes a topic with all its subtopics; the central topic stays.

`connect` with `tool: "topicLink"` draws a dashed arrow from topic `source` to topic `target`,
for a relation across branches.

Keep topic texts short, a few words each; put detail into subtopics rather than long texts.
Five to eight main topics read well; more are better grouped under a new main topic.

## Example

```json
{ "calls": [
  { "tool": "create_diagram", "arguments": { "kind": "mind_map", "name": "Release 2.0" } },
  { "tool": "create_element", "arguments": { "diagram": "$0.diagram", "tool": "topic", "name": "Features" } },
  { "tool": "create_element", "arguments": { "diagram": "$0.diagram", "tool": "topic", "name": "Export", "parent": "$1.element" } },
  { "tool": "create_element", "arguments": { "diagram": "$0.diagram", "tool": "topic", "name": "Search", "parent": "$1.element" } },
  { "tool": "create_element", "arguments": { "diagram": "$0.diagram", "tool": "topic", "name": "Risks", "side": "left" } },
  { "tool": "create_element", "arguments": { "diagram": "$0.diagram", "tool": "topic", "name": "Deadline", "parent": "$4.element" } },
  { "tool": "connect", "arguments": { "diagram": "$0.diagram", "tool": "topicLink", "source": "$5.element", "target": "$2.element" } },
  { "tool": "update_element", "arguments": { "id": "$4.element", "cloud": true } }
] }
```
