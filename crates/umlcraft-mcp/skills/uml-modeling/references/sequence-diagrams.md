# Sequence diagrams

A sequence diagram lives in an interaction of the same name, which `create_diagram` makes.
`arrange_diagram` does not lay them out: the order of the calls places everything.

## Build one

1. Create the lifelines left to right in the order they first take part, with the tool
   `lifeline` and a name such as `shop : Shop` or `: Bank`.
2. Add the messages from top to bottom with `connect`. Each goes below the ones before unless
   `y` gives its height, so the order of the calls is the order on the diagram.
   - `message`: a synchronous call. Write the name with its arguments, `pay(amount)`; UmlCraft
     keeps the name and the arguments apart.
   - `asyncMessage`: a signal or call that does not wait.
   - `reply`: the answer to a call, from the called lifeline back to the caller; its name is
     what it returns (`ok`). `update_element` sets `return_value` later.
   - `createMessage` and `destroyMessage`: a lifeline made or ended by another.
   - `foundMessage` and `lostMessage`: from or to outside the interaction; they take one
     lifeline, as `source`.
   Activation bars follow the calls: a message sent from a lifeline that waits for an answer
   continues that call's bar.
3. Group messages with `wrap_in_fragment` (`items` are the messages, fragments or interaction
   uses; everything drawn between them comes along): `alt` for if/else (it gets an `else`
   operand), `opt` for if, `loop`, `par`, `break`, `critical`. `guard` is the first operand's
   condition without brackets. `add_operand` adds a case to an `alt` or `par`;
   `update_element` sets an operand's `guard`.
4. `render_diagram` and look.

## Good to know

- `get_diagram` gives every message's height `y`, each fragment's operands with their range,
  and the activation bars. Use the heights to insert a message between two others (`y`
  between theirs) or to move one with `move_node`.
- Message numbers (`1:`, `1.1:`), return values and the `sd` frame are on by default; turn
  them off with `create_diagram` or `update_element` (`message_numbers`, `return_values`,
  `frame`), or number from top to bottom with `flat_numbers`.
- A `stateInvariant` (its name is the condition) and a `termination` (the × that ends a
  lifeline) go on the lifeline `on`.
- Do not draw the same call twice to show a loop: wrap it in a `loop` fragment with the
  condition as its guard.
- Keep one scenario per diagram. Several paths through the same steps belong in an `alt`; a
  separate story gets its own diagram, and an `interactionUse` refers to it.
