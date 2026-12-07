use crate::{OperatorContent, ParseError, ParseNode, SourceLocation};

// Layout and HTML serialization both recurse. One level of LaTeX can add
// several AST and layout levels (e.g. an array and its styled cell), so the
// parser's recursion limit is not enough to bound the renderer's stack use.
const MAX_HTML_NESTING: usize = 48;

pub(super) fn check_nesting(nodes: &[ParseNode]) -> Result<(), ParseError> {
    check_nodes(nodes, 1, None)
}

fn check_nodes(
    nodes: &[ParseNode],
    depth: usize,
    parent_loc: Option<&SourceLocation>,
) -> Result<(), ParseError> {
    for node in nodes {
        check_node(node, depth, parent_loc)?;
    }
    Ok(())
}

fn check_node(
    node: &ParseNode,
    depth: usize,
    parent_loc: Option<&SourceLocation>,
) -> Result<(), ParseError> {
    use ParseNode::*;
    let loc = match node {
        Accent { loc, .. }
        | AccentToken { loc, .. }
        | Atom { loc, .. }
        | Infix { loc, .. }
        | MathOrd { loc, .. }
        | OperatorToken { loc, .. }
        | OrdGroup { loc, .. }
        | Spacing { loc, .. }
        | TextOrd { loc, .. }
        | Verb { loc, .. } => loc.as_ref().or(parent_loc),
        _ => parent_loc,
    };
    if depth > MAX_HTML_NESTING {
        return Err(ParseError::InvalidArgument {
            message: format!("HTML math nesting exceeds the limit of {MAX_HTML_NESTING}"),
            loc: loc.cloned(),
        });
    }

    let child = |node: &ParseNode| check_node(node, depth + 1, loc);
    let children = |nodes: &[ParseNode]| check_nodes(nodes, depth + 1, loc);
    match node {
        Unsupported { fallback, .. } => child(fallback),
        Accent { base, .. } | AccentUnder { base, .. } | HorizBrace { base, .. } => child(base),
        CdLabel { label, .. } | CdParent { fragment: label, .. } => child(label),
        Enclose { body, .. }
        | Font { body, .. }
        | Lap { body, .. }
        | Overline { body, .. }
        | RaiseBox { body, .. }
        | ReflectBox { body, .. }
        | Smash { body, .. }
        | Underline { body, .. }
        | VCenter { body, .. }
        | VPhantom { body, .. } => child(body),
        Color { body, .. }
        | HBox { body, .. }
        | Href { body, .. }
        | Html { body, .. }
        | LeftRight { body, .. }
        | MClass { body, .. }
        | OperatorName { body, .. }
        | OrdGroup { body, .. }
        | Phantom { body, .. }
        | Pmb { body, .. }
        | Sizing { body, .. }
        | Styling { body, .. }
        | Text { body, .. }
        | Op {
            content: OperatorContent::BodyOperator(body),
            ..
        } => children(body),
        Sqrt { body, index, .. } | XArrow { body, below: index, .. } => {
            child(body)?;
            if let Some(index) = index {
                child(index)?;
            }
            Ok(())
        }
        GenFrac { numer, denom, .. } => {
            child(numer)?;
            child(denom)
        }
        SupSub { base, sup, sub, .. } => {
            for node in [base, sup, sub].into_iter().flatten() {
                child(node)?;
            }
            Ok(())
        }
        Tag { body, tag, .. } => {
            children(body)?;
            children(tag)
        }
        Array { body, tags, .. } => {
            for row in body {
                children(row)?;
            }
            if let Some(tags) = tags {
                for tag in tags.iter().flatten() {
                    children(tag)?;
                }
            }
            Ok(())
        }
        HtmlMathML { html, mathml, .. } => {
            children(html)?;
            children(mathml)
        }
        MathChoice {
            display,
            text,
            script,
            scriptscript,
            ..
        } => {
            for branch in [display, text, script, scriptscript] {
                children(branch)?;
            }
            Ok(())
        }
        AccentToken { .. }
        | Atom { .. }
        | ColorToken { .. }
        | Cr { .. }
        | DelimSizing { .. }
        | EnvironmentEnd { .. }
        | IncludeGraphics { .. }
        | Infix { .. }
        | Internal { .. }
        | Kern { .. }
        | LeftRightRight { .. }
        | MathOrd { .. }
        | Middle { .. }
        | Op {
            content: OperatorContent::SymbolOperator(_) | OperatorContent::NamedOperator(_),
            ..
        }
        | OperatorToken { .. }
        | Raw { .. }
        | Rule { .. }
        | Size { .. }
        | Spacing { .. }
        | TextOrd { .. }
        | Url { .. }
        | Verb { .. } => Ok(()),
    }
}
