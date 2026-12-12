//! Elements on the clipboard. They go there as a whole `.nsd` file holding them, the form in
//! which Structorizer puts a diagram on the system clipboard; so a diagram copied there pastes
//! its elements here, and text from anywhere else pastes as one instruction.

use crate::model::{Diagram, Element, Sequence};
use crate::{read, write};

/// The clipboard text for `elements`, taken from `from` (whose header it keeps).
pub fn copy(from: &Diagram, elements: Vec<Element>) -> String {
    let d = Diagram { attrs: from.attrs.clone(), children: Sequence::new(elements) };
    write(&d)
}

/// The clipboard text for a whole diagram.
pub fn copy_diagram(d: &Diagram) -> String {
    write(d)
}

/// What pasting `text` inserts: the elements of a diagram, or one instruction with the text's
/// lines (ended by `\n`, `\r\n` or `\r`). Nothing for empty text, an empty diagram, or a
/// diagram that cannot be read (one nested too deep).
pub fn paste(text: &str) -> Vec<Element> {
    match read(text) {
        Ok(d) => return d.children.elements,
        Err(_) if is_diagram(text) => return Vec::new(),
        Err(_) => {}
    }
    let text = text.replace("\r\n", "\n").replace('\r', "\n");
    let text = text.trim_end_matches('\n');
    if text.trim().is_empty() {
        return Vec::new();
    }
    let lines: Vec<String> = text.split('\n').map(str::to_owned).collect();
    vec![Element::instruction(&lines)]
}

/// Whether `text` is markup of a Structorizer diagram (`<?xml …?><root …>` or `<root …>`).
fn is_diagram(text: &str) -> bool {
    let text = text.trim_start_matches('\u{feff}').trim_start();
    text.starts_with('<') && text.contains("<root")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::create::test_diagram;
    use crate::lines;

    #[test]
    fn elements_come_back_as_they_went() {
        let d = test_diagram(Vec::new());
        let mut alt = Element::alternative(&lines(&["a > b"]));
        alt.branches[0] = Sequence::new(vec![Element::call(&lines(&["f(x)"]))]);
        let elements = vec![Element::instruction(&lines(&["a", "b"])), alt];
        let text = copy(&d, elements.clone());
        assert_eq!(paste(&text), elements);
        assert!(paste(&copy_diagram(&d)).is_empty());
    }

    #[test]
    fn other_text_is_an_instruction() {
        let pasted = paste("int x = 1;\r\nx++;\n");
        assert_eq!(pasted, vec![Element::instruction(&lines(&["int x = 1;", "x++;"]))]);
        assert!(paste(" \n").is_empty());
        let old_mac = vec![Element::instruction(&lines(&["a", "b", "c"]))];
        assert_eq!(paste("a\rb\r\nc\r"), old_mac);
    }

    /// A diagram nested deeper than a file may is not pasted, not even as text.
    #[test]
    fn a_diagram_that_cannot_be_read_is_not_pasted() {
        let mut deep = Element::instruction(&lines(&["x"]));
        for _ in 0..crate::read::MAX_DEPTH {
            let mut outer = Element::forever_loop();
            outer.branches[0] = Sequence::new(vec![deep]);
            deep = outer;
        }
        let text = copy(&test_diagram(Vec::new()), vec![deep]);
        assert!(paste(&text).is_empty());
        assert!(paste(&format!("\u{feff}  {text}")).is_empty());
        // Other markup is text.
        assert_eq!(paste("<b>x</b>"), vec![Element::instruction(&lines(&["<b>x</b>"]))]);
    }
}
