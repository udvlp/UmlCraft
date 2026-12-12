//! The functions of a C++ or C file with a body, for choosing one: free functions, methods
//! defined in the class or outside it (`void Cart::add(…)`), constructors, destructors,
//! operators and templates, grouped by their namespaces and classes as written (`shop::Cart`).

use std::collections::BTreeSet;

use tree_sitter::Node;

use super::parameter_names;
use crate::text::{documentation, node_text, squeeze};
use crate::{MethodRef, SourceLanguage, operator_name};

const CLASSES: [&str; 3] = ["class_specifier", "struct_specifier", "union_specifier"];

/// A function with a body.
pub struct Member<'t> {
    pub reference: MethodRef,
    /// The diagram's title: `add(a, b)`, `~Cart()`, `operator +=(o)`.
    pub title: String,
    pub doc: Option<Vec<String>>,
    pub body: Node<'t>,
    /// A constructor's `: x_(x), Base(x)`.
    pub initializers: Option<Node<'t>>,
}

pub fn methods(root: Node, src: &str) -> Vec<MethodRef> {
    members(root, src).into_iter().map(|m| m.reference).collect()
}

/// The names of the functions the file declares or defines (outside function bodies), for
/// telling the program's own calls from the library's.
pub fn function_names(root: Node, src: &str) -> BTreeSet<String> {
    let mut names = BTreeSet::new();
    let mut stack = vec![root];
    while let Some(node) = stack.pop() {
        if node.kind() == "compound_statement" {
            continue;
        }
        if node.kind() == "function_declarator"
            && let Some(name) = node.child_by_field_name("declarator")
        {
            let name = match name.kind() {
                "qualified_identifier" => last_name(name),
                _ => name,
            };
            names.insert(node_text(name, src).to_owned());
        }
        let mut cursor = node.walk();
        stack.extend(node.named_children(&mut cursor));
    }
    names
}

/// The functions with a body, in file order.
pub fn members<'t>(root: Node<'t>, src: &str) -> Vec<Member<'t>> {
    let mut out = Vec::new();
    declarations(root, src, &mut Vec::new(), &mut out);
    out.sort_by_key(|m| m.reference.start);
    out
}

/// Functions among `node`'s children, in namespaces, classes and templates too.
fn declarations<'t>(node: Node<'t>, src: &str, scope: &mut Vec<String>, out: &mut Vec<Member<'t>>) {
    let mut cursor = node.walk();
    for child in node.named_children(&mut cursor) {
        match child.kind() {
            "namespace_definition" => {
                let name = child.child_by_field_name("name").map(|n| node_text(n, src));
                if let Some(name) = name {
                    scope.push(name.to_owned());
                }
                if let Some(body) = child.child_by_field_name("body") {
                    declarations(body, src, scope, out);
                }
                if name.is_some() {
                    scope.pop();
                }
            }
            "linkage_specification"
            | "template_declaration"
            | "declaration_list"
            | "friend_declaration" => match child.child_by_field_name("body") {
                Some(body) => declarations(body, src, scope, out),
                None => declarations(child, src, scope, out),
            },
            kind if CLASSES.contains(&kind) => class(child, None, src, scope, out),
            "declaration" | "field_declaration" | "type_definition" => {
                if let Some(t) = child.child_by_field_name("type")
                    && CLASSES.contains(&t.kind())
                {
                    // `typedef struct { … } Point;` names the class.
                    let alias = (child.kind() == "type_definition")
                        .then(|| child.child_by_field_name("declarator"))
                        .flatten()
                        .filter(|d| d.kind() == "type_identifier");
                    class(t, alias, src, scope, out);
                }
            }
            "function_definition" => {
                if let Some(m) = function(child, src, scope) {
                    out.push(m);
                }
            }
            _ => {}
        }
    }
}

/// The functions of a class, named by its name or else by `alias` (a `typedef`'s). A class
/// without either is left out, as the class import leaves it out.
fn class<'t>(
    node: Node<'t>,
    alias: Option<Node>,
    src: &str,
    scope: &mut Vec<String>,
    out: &mut Vec<Member<'t>>,
) {
    let Some(body) = node.child_by_field_name("body") else { return };
    let Some(name) = node.child_by_field_name("name").or(alias) else { return };
    scope.push(scope_name(name, src));
    declarations(body, src, scope, out);
    scope.pop();
}

fn function<'t>(node: Node<'t>, src: &str, scope: &[String]) -> Option<Member<'t>> {
    let body = node.child_by_field_name("body")?;
    let declarator = node.child_by_field_name("declarator")?;
    // A conversion operator (`operator bool() const`, `A::operator int()`) has no function
    // declarator: the parameters are in the `operator_cast`.
    let (named, parameters, declarator) = match function_declarator(declarator) {
        Some(d) => (d.child_by_field_name("declarator")?, d.child_by_field_name("parameters"), d),
        None => {
            let cast = Some(last_name(declarator)).filter(|c| c.kind() == "operator_cast")?;
            // `operator const char*()`: the function declarator is in the pointer's.
            let mut at = cast.child_by_field_name("declarator")?;
            while at.kind() != "abstract_function_declarator" {
                at = at.child_by_field_name("declarator")?;
            }
            let parameters = at.child_by_field_name("parameters");
            (declarator, parameters, cast)
        }
    };
    // `shop::Cart::run`: the scopes as written join the enclosing ones.
    let mut path: Vec<String> = scope.to_vec();
    let mut at = named;
    while at.kind() == "qualified_identifier" {
        if let Some(s) = at.child_by_field_name("scope") {
            path.push(scope_name(s, src));
        }
        match at.child_by_field_name("name") {
            Some(n) => at = n,
            None => break,
        }
    }
    let written = squeeze(node_text(at, src));
    let names = parameter_names(parameters, src).join(", ");
    let (name, title) = match at.kind() {
        "operator_name" => {
            let op = written.trim_start_matches("operator").trim();
            // A member operator (in its class or defined as `A::operator-`) has `this` as its
            // first operand.
            let member = named.kind() == "qualified_identifier" || in_class(node);
            let operands = parameter_count(parameters, src) + usize::from(member);
            (operator_name(op, operands == 2), format!("operator {op}({names})"))
        }
        "operator_cast" => {
            // The target type as written: `operator const char*()` → `const char*`.
            let to = parameters.map_or(at.end_byte(), |p| p.start_byte());
            let target = squeeze(&src[at.start_byte()..to]);
            let target = target.trim_start_matches("operator").trim();
            let mut cursor = node.walk();
            let explicit =
                node.children(&mut cursor).any(|c| c.kind() == "explicit_function_specifier");
            let kind = if explicit { "op_Explicit" } else { "op_Implicit" };
            let name = format!("{kind}_{}", target.replace(' ', "_"));
            (name, format!("operator {target}({names})"))
        }
        "destructor_name" => (written.replace(' ', ""), format!("{}()", written.replace(' ', ""))),
        _ => (written.clone(), format!("{written}({names})")),
    };
    let start = node.child_by_field_name("type").map_or(named.start_byte(), |t| t.start_byte());
    let end = parameters.map_or(declarator.end_byte(), |p| p.end_byte());
    let mut cursor = node.walk();
    let initializers =
        node.named_children(&mut cursor).find(|c| c.kind() == "field_initializer_list");
    Some(Member {
        reference: MethodRef {
            class: if path.is_empty() { Vec::new() } else { vec![path.join("::")] },
            name,
            signature: squeeze(&src[start..end.max(start)]),
            line: node.start_position().row + 1,
            start: node.start_byte(),
            end: node.end_byte(),
            module_code: false,
        },
        title,
        doc: doc(node, src),
        body,
        initializers,
    })
}

/// Whether a definition stands in a class body (a template's too).
fn in_class(node: Node) -> bool {
    let mut parent = node.parent();
    while let Some(p) = parent.filter(|p| p.kind() == "template_declaration") {
        parent = p.parent();
    }
    parent.is_some_and(|p| p.kind() == "field_declaration_list")
}

/// How many parameters a parameter list has, named or not; `(void)` has none.
fn parameter_count(parameters: Option<Node>, src: &str) -> usize {
    let Some(parameters) = parameters else { return 0 };
    let mut cursor = parameters.walk();
    parameters
        .named_children(&mut cursor)
        .filter(|p| p.kind().ends_with("parameter_declaration"))
        .filter(|p| {
            p.child_by_field_name("declarator").is_some()
                || p.child_by_field_name("type").is_none_or(|t| node_text(t, src) != "void")
        })
        .count()
}

/// The function declarator inside a definition's declarator (`Cart& operator+=(…)` wraps it
/// in a reference declarator).
fn function_declarator(mut declarator: Node) -> Option<Node> {
    while declarator.kind() != "function_declarator" {
        declarator = declarator.child_by_field_name("declarator").or_else(|| {
            let mut cursor = declarator.walk();
            declarator.named_children(&mut cursor).find(|c| !c.kind().ends_with("qualifier"))
        })?;
    }
    Some(declarator)
}

/// A class or namespace name for grouping, without template arguments: `get_idx<Key, …>` →
/// `get_idx`, `SkipList<K, C>::Node` → `SkipList::Node`.
fn scope_name(node: Node, src: &str) -> String {
    match node.kind() {
        "template_type" => match node.child_by_field_name("name") {
            Some(name) => scope_name(name, src),
            None => squeeze(node_text(node, src)),
        },
        "qualified_identifier" => {
            let parts = [node.child_by_field_name("scope"), node.child_by_field_name("name")];
            let parts: Vec<String> =
                parts.into_iter().flatten().map(|p| scope_name(p, src)).collect();
            parts.join("::")
        }
        "type_identifier"
        | "identifier"
        | "namespace_identifier"
        | "nested_namespace_specifier" => node_text(node, src).to_owned(),
        // Code the parser could not read: its first name only.
        _ => {
            let text = node_text(node, src).trim_start();
            let end = text
                .find(|c: char| !(c.is_alphanumeric() || c == '_' || c == ':'))
                .unwrap_or(text.len());
            text[..end].to_owned()
        }
    }
}

/// The last name of `a::b::c`.
fn last_name(mut node: Node) -> Node {
    while node.kind() == "qualified_identifier" {
        match node.child_by_field_name("name") {
            Some(n) => node = n,
            None => break,
        }
    }
    node
}

/// The documentation right before a definition (or its `template <…>`), as the class import
/// takes it: a run of `///` or `//!` comments or a `/** … */` or `/*! … */` comment.
fn doc(node: Node, src: &str) -> Option<Vec<String>> {
    let anchor = match node.parent() {
        Some(p) if p.kind() == "template_declaration" => p,
        _ => node,
    };
    documentation(SourceLanguage::Cpp, anchor, src)
}

#[cfg(test)]
mod tests {
    use crate::{Source, SourceLanguage};

    #[test]
    fn functions_in_namespaces_classes_and_outside() {
        let src = r#"
#include <vector>
int helper(int a, int b);
namespace shop {
/// Adds.
int add(int a, int b) { return a + b; }
class Cart : public Base {
public:
    Cart(int n) : count_(n) { }
    ~Cart() { }
    Cart& operator+=(const Cart& o) { return *this; }
    template <typename T> T first(const std::vector<T>& xs) { return xs[0]; }
    void declared();
    struct Item { int price() const { return 1; } };
};
}
void shop::Cart::run(int n, ...) const { }
static int main(void) { return 0; }
"#;
        let s = Source::parse(SourceLanguage::Cpp, src);
        let found: Vec<(String, String, String)> =
            s.methods().into_iter().map(|m| (m.class_name(), m.name, m.signature)).collect();
        let expected = [
            ("shop", "add", "int add(int a, int b)"),
            ("shop::Cart", "Cart", "Cart(int n)"),
            ("shop::Cart", "~Cart", "~Cart()"),
            ("shop::Cart", "op_AdditionAssignment", "Cart& operator+=(const Cart& o)"),
            ("shop::Cart", "first", "T first(const std::vector<T>& xs)"),
            ("shop::Cart::Item", "price", "int price()"),
            ("shop::Cart", "run", "void shop::Cart::run(int n, ...)"),
            ("", "main", "int main(void)"),
        ];
        let expected: Vec<(String, String, String)> = expected
            .iter()
            .map(|(c, n, s)| ((*c).to_owned(), (*n).to_owned(), (*s).to_owned()))
            .collect();
        assert_eq!(found, expected);
        let made = crate::TEST_MADE;
        let titles: Vec<Vec<String>> =
            s.methods().iter().map(|m| s.diagram(m, &made).unwrap().0.text()).collect();
        assert_eq!(titles[0], ["add(a, b)"]);
        assert_eq!(titles[3], ["operator +=(o)"]);
        assert_eq!(titles[6], ["run(n, ...)"]);
        assert_eq!(titles[7], ["main()"]);
        let (add, _) = s.diagram(&s.methods()[0], &made).unwrap();
        assert_eq!(add.comment(), ["Adds."]);
        assert_eq!(s.methods()[6].file_name(), "shop.Cart.run.nsd");
    }

    /// A class without a name adds no empty scope (`shop::`); one a `typedef` names is
    /// named so, as the class import names it.
    #[test]
    fn an_unnamed_class_is_named_by_its_typedef_or_left_out() {
        let src = r#"
namespace shop {
struct { void f() { } } s;
typedef struct { int g() { return 1; } } Point;
class Cart { struct { void h() { } } inner; };
}
"#;
        let s = Source::parse(SourceLanguage::Cpp, src);
        let found: Vec<(String, String)> =
            s.methods().into_iter().map(|m| (m.class_name(), m.name)).collect();
        assert_eq!(found, [("shop::Point".to_owned(), "g".to_owned())]);
    }

    /// Conversion operators are named by their target type, `explicit` ones as such, so
    /// that two in one class have files of their own.
    #[test]
    fn conversion_operators_are_named_by_their_type() {
        let src = r#"
struct A {
    operator bool() const { return true; }
    explicit operator int() const { return 1; }
    operator const char*() const { return ""; }
};
A::operator long() const { return 2; }
"#;
        let s = Source::parse(SourceLanguage::Cpp, src);
        let names: Vec<String> = s.methods().into_iter().map(|m| m.file_name()).collect();
        let expected = [
            "A.op_Implicit_bool.nsd",
            "A.op_Explicit_int.nsd",
            "A.op_Implicit_const_char_.nsd",
            "A.op_Implicit_long.nsd",
        ];
        assert_eq!(names, expected);
        let methods = s.methods();
        assert_eq!(methods[2].signature, "operator const char*()");
        let (d, _) = s.diagram(&methods[2], &crate::TEST_MADE).unwrap();
        assert_eq!(d.text(), ["operator const char*()"]);
        assert_eq!(d.children.elements[0].text(), ["return \"\""]);
    }

    #[test]
    fn operators_count_their_operands() {
        let src = r#"
struct Vec {
    Vec operator-(const Vec& o) const { return o; }
    Vec operator-() const { return *this; }
    friend Vec operator+(const Vec& a, const Vec& b) { return a; }
};
Vec Vec::operator+(const Vec&) const { return *this; }
Vec operator+(const Vec&, const Vec&) { return Vec(); }
Vec operator-(const Vec&) { return Vec(); }
"#;
        let s = Source::parse(SourceLanguage::Cpp, src);
        let names: Vec<String> = s.methods().into_iter().map(|m| m.name).collect();
        let expected = [
            "op_Subtraction",
            "op_UnaryNegation",
            "op_Addition",
            "op_Addition",
            "op_Addition",
            "op_UnaryNegation",
        ];
        assert_eq!(names, expected);
    }
}
