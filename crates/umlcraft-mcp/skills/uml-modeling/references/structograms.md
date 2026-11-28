# Structograms

A structogram (Nassi-Shneiderman diagram) shows one algorithm as nested blocks. UmlCraft keeps
it as a JSON tree: `create_structogram` takes it, `get_structogram` returns it,
`update_structogram` replaces parts of it and `edit_structogram` changes one element.

## The tree

```json
{
  "title": "average(a, n)",
  "kind": "sub",
  "keywords": "en",
  "body": [
    { "kind": "instruction", "text": "sum := 0" },
    { "kind": "for", "text": "for i := 1 to n", "body": [
      { "kind": "instruction", "text": "sum := sum + a[i]" }
    ] },
    { "kind": "if", "text": "n > 0?", "then": [
      { "kind": "jump", "text": "return sum / n" }
    ], "else": [
      { "kind": "jump", "text": "return 0" }
    ] }
  ]
}
```

- `kind` of the root: `program` (the default), `sub` for a method or function, `includable`.
- `keywords`: `en` (`for`, `while`, `until`, `return`), `de` (`für`, `solange`, `bis`, `gib`)
  or `fr`. Pick the language the user writes in.
- Elements: `instruction`, `call` (`sort(a)`), `jump` (`return x`, `exit`), `if` with `then`
  and `else`, `case` with `branches` (each `label` and `body`; the last is the default, label
  `%` for none), `while`, `repeat` (its `text` is the end condition, `until x = 0`), `for`,
  `forever`, `try` with `body`, `catch` and `finally` (its `text` names the exception),
  `parallel` with `branches` as lists.
- Any element may carry `comment`, `disabled` and `color` (six hex digits).

## Write as structograms write

- No types and no semicolons: `x := 0`, not `int x = 0;`.
- Conditions as questions: `n > 0?`.
- Several lines in one element are joined with `\n`.
- Keep the steps at the level of the algorithm. One element per statement of the source is
  too fine when it hides the idea; fold a few plain statements into one instruction.

## Change one

`edit_structogram` takes a `path` that names a list and an index, as `get_structogram` nests
them: `body.2`, `body.1.then.0`, `body.0.else.3`, `body.4.body.0` (in a loop or try),
`body.0.branches.1.body.0` (in a case), `body.0.branches.1.0` (in a parallel element). The
index may be the list's length, to append. Read the tree with `get_structogram` first, as
paths shift when elements come or go.

`render_diagram` draws a structogram too; `export_image` writes it as SVG, PNG or a
Structorizer `.nsd` file.
