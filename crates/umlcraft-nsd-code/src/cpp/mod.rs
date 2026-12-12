//! C++ (and C): functions, methods, constructors, destructors and operators of a source or
//! header file and their bodies as structograms.

mod build;
mod methods;

use tree_sitter::Node;

use crate::pseudo::assign;
use crate::text::{declared_name, lines_at, node_text, squeeze};

pub use build::diagram;
pub use methods::{function_names, members, methods};

/// C++'s grammar (`core::Grammar`, in `build`).
pub struct Cpp;

/// The names of a parameter list's parameters: `(int a, const T& b = 1, ...)` → `a, b, ...`;
/// unnamed parameters have none.
fn parameter_names(parameters: Option<Node>, src: &str) -> Vec<String> {
    let Some(parameters) = parameters else { return Vec::new() };
    let mut cursor = parameters.walk();
    parameters
        .children(&mut cursor)
        .filter_map(|p| match p.kind() {
            "..." => Some("...".to_owned()),
            "parameter_declaration"
            | "optional_parameter_declaration"
            | "variadic_parameter_declaration" => p
                .child_by_field_name("declarator")
                .and_then(declared_name)
                .map(|n| node_text(n, src).to_owned()),
            _ => None,
        })
        .collect()
}

/// The assignments of a declaration, one per variable with a value: `int a = 1, b(2), c{3};`
/// → `a := 1`, `b := 2`, `c := 3`; `Foo f(x, y);` → `f := Foo(x, y)`, and so is a class
/// with one argument: `std::vector<int> v(10);` → `v := std::vector<int>(10)`; `int d;` →
/// none.
pub fn declaration(node: Node, src: &str) -> Vec<Vec<String>> {
    let column = node.start_position().column;
    let type_node = node.child_by_field_name("type");
    let type_text = type_node.map(|t| squeeze(node_text(t, src))).unwrap_or_default();
    // A value of a built-in type is just its value.
    let built_in = type_node.is_some_and(|t| {
        matches!(t.kind(), "primitive_type" | "sized_type_specifier" | "placeholder_type_specifier")
    });
    let mut cursor = node.walk();
    let declarators: Vec<Node> = node.children_by_field_name("declarator", &mut cursor).collect();
    declarators
        .into_iter()
        .filter_map(|d| match d.kind() {
            "init_declarator" => {
                let declarator = d.child_by_field_name("declarator")?;
                let name = node_text(declared_name(declarator)?, src);
                let value = d.child_by_field_name("value")?;
                let mut c = d.walk();
                let copies = d.children(&mut c).any(|t| t.kind() == "=");
                // A pointer or reference (`Foo* p(q)`) takes its one value as it is.
                let plain = built_in || declarator.kind() != "identifier";
                let value = match value.kind() {
                    // `int x(1)`, `int x{1}`: one value is the value, several make an object;
                    // so does one for a class (`std::vector<int> v(10)` holds ten zeros).
                    "argument_list" | "initializer_list" if !copies => {
                        let mut c = value.walk();
                        let items: Vec<Node> = value
                            .named_children(&mut c)
                            .filter(|i| i.kind() != "comment")
                            .collect();
                        match items.as_slice() {
                            [one] if plain => lines_at(*one, src, column),
                            _ => vec![format!("{type_text}{}", squeeze(node_text(value, src)))],
                        }
                    }
                    _ => lines_at(value, src, column),
                };
                Some(assign(name, value))
            }
            // `Foo f(x, y);` reads as a function; in a body it makes an object. Where a
            // parameter can only be a type (`int helper(int);`, `void log();`, `T t(const U&)`)
            // it declares a function, which makes nothing.
            "function_declarator" => {
                let name = node_text(declared_name(d.child_by_field_name("declarator")?)?, src);
                let parameters = d.child_by_field_name("parameters")?;
                let mut c = parameters.walk();
                let arguments: Vec<Node> = parameters.named_children(&mut c).collect();
                let objects = !arguments.is_empty() && arguments.iter().all(|&p| may_be_value(p));
                objects.then(|| {
                    assign(
                        name,
                        vec![format!("{type_text}{}", squeeze(node_text(parameters, src)))],
                    )
                })
            }
            _ => None,
        })
        .collect()
}

/// Whether a parameter of a declared function may be a value passed to a constructor: a lone
/// name (`x`, `a::b`), which the parser reads as a type; not a built-in or template type, nor
/// one with a name, a qualifier or a pointer.
fn may_be_value(parameter: Node) -> bool {
    let mut cursor = parameter.walk();
    let parts: Vec<Node> = parameter.named_children(&mut cursor).collect();
    let lone_name = |p: &Node| matches!(p.kind(), "type_identifier" | "qualified_identifier");
    parameter.kind() == "parameter_declaration"
        && matches!(parts.as_slice(), [one] if lone_name(one))
}
