# ER diagrams

`create_diagram` with `kind` `entity_relationship` and a `notation`:

- `chen` (the default): entities, attributes and relationships as boxes, ellipses and
  diamonds, joined with `erLine`. Suits the conceptual model, as taught.
- `ie` (crow's feet) or `idef1x`: entities as tables with their columns. Suits the database
  design and is what `export_sql` turns into tables.

## IE and IDEF1X

1. `create_element` with `erEntity` (or `erWeakEntity`) for each table, named as the table.
2. `add_member` for each column, `name : TYPE` or `name : TYPE(length)`
   (`email : VARCHAR(120)`), with `key: true` for the columns of the primary key.
   Name a key after its table (`customer_id`, not `id`): a relationship copies the parent's
   key into the child, and two columns called `id` become `id` and `id2`.
3. `connect` from parent to child:
   - `erIdentifying`: the parent's key becomes part of the child's key.
   - `erNonIdentifying`: the parent's key becomes a plain foreign key column of the child.
   - `erManyToMany`: becomes a table of its own in SQL.
   - `erSubtype`: the subtype takes its supertype's key.
4. `update_element` sets more of a column: `not_null`, `unique`, `datatype`,
   `default_value`.
5. `arrange_diagram`, `render_diagram`, then `export_sql` with `dialect` `mysql`, `mariadb`,
   `postgres` or `sqlite`. Its reply lists in `left_out` what it could not turn into SQL, such as a
   relationship to an entity without a primary key; fix those and export again.

## Chen

Entities (`erEntity`, `erWeakEntity`, `erAssociativeEntity`), attributes (`erAttribute`,
`erKeyAttribute`, `erPartialKeyAttribute`, `erMultivaluedAttribute`, `erDerivedAttribute`),
relationships (`erRelationship`, `erIdentifyingRelationship`) and `erIsA` are all boxes of
their own, joined with `erLine`. Cardinalities sit on the participations: `update_element`
with `cardinality` (`[0,1]`, `[1,n]`, read look-across) or `cardinality_here` (`(1,n)`, read
at the entity, shown with `look_here`), and `total` for a double line.
