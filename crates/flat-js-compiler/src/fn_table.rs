//! Portable function identities and enclosing scopes for cross-build snapshots.
use crate::analysis::{function_span, Analysis};
use crate::offsets::Offsets;
use oxc_ast::{ast::*, AstKind};
use oxc_semantic::AstNodes;
use oxc_span::GetSpan;
use oxc_span::Span;
use oxc_syntax::node::NodeId;
use std::collections::HashMap;

/// Keep labels and hashes in JS code units, including raw lone surrogates.
struct Names<'a> {
    source: crate::offsets::Source<'a>,
    offsets: &'a Offsets,
}

impl Names<'_> {
    fn single_line(&self, span: Span) -> Vec<u16> {
        let mut units = self.offsets.raw(self.source.text, span);
        let mut space = false;
        units.retain_mut(|u| {
            let whitespace = char::from_u32(u32::from(*u))
                .is_some_and(|c| (c.is_whitespace() && c != '\u{85}') || c == '\u{feff}');
            let skip = space && whitespace;
            space = whitespace;
            if space {
                *u = 32;
            }
            !skip
        });
        units
    }

    fn key(&self, key: &PropertyKey) -> Vec<u16> {
        let mut span = key.span();
        if key.is_expression() {
            span.start = self.source.before(span.start) - 1;
            span.end = self.source.after(span.end) + 1;
        }
        self.single_line(span)
    }

    fn inferred(&self, nodes: &AstNodes, id: NodeId) -> Vec<u16> {
        let span = match nodes.parent_kind(id) {
            AstKind::VariableDeclarator(d) => d.id.span(),
            AstKind::ObjectProperty(p) if oxc_syntax::node::GetNodeId::node_id(&p.value) == id => {
                return self.key(&p.key)
            }
            AstKind::AssignmentTargetWithDefault(d) => {
                self.source
                    .assignment_target(d.span.start, d.init.span().start, "=")
            }
            AstKind::AssignmentExpression(e) => self.source.assignment_target(
                e.span.start,
                e.right.span().start,
                e.operator.as_str(),
            ),
            // TypeScript represents a comma list as left-associated binary nodes.
            AstKind::SequenceExpression(e) => {
                let Some(prev) = e
                    .expressions
                    .iter()
                    .take_while(|n| oxc_syntax::node::GetNodeId::node_id(*n) != id)
                    .last()
                else {
                    return vec![];
                };
                Span::new(e.span.start, prev.span().end)
            }
            AstKind::BinaryExpression(e)
                if oxc_syntax::node::GetNodeId::node_id(&e.right) == id =>
            {
                e.left.span()
            }
            AstKind::LogicalExpression(e)
                if oxc_syntax::node::GetNodeId::node_id(&e.right) == id =>
            {
                e.left.span()
            }
            _ => return vec![],
        };
        self.single_line(span)
    }

    fn label(&self, nodes: &AstNodes, id: NodeId) -> Vec<u16> {
        if id == NodeId::ROOT {
            return "program".encode_utf16().collect();
        }
        let mut prefix = "";
        let mut member = None;
        let mut constructor = false;
        match nodes.kind(id) {
            AstKind::Function(f) => {
                if let Some(id) = &f.id {
                    return self.single_line(id.span);
                }
                match nodes.parent_kind(id) {
                    AstKind::MethodDefinition(m) if m.value.node_id.get() == id => {
                        prefix = match m.kind {
                            MethodDefinitionKind::Get => "get ",
                            MethodDefinitionKind::Set => "set ",
                            _ => "",
                        };
                        constructor = m.kind == MethodDefinitionKind::Constructor;
                        member = Some(&m.key);
                    }
                    AstKind::ObjectMethodProperty(p) if p.value.node_id.get() == id => {
                        let prefix = match p.kind {
                            ObjectMethodKind::Get => "get ",
                            ObjectMethodKind::Set => "set ",
                            _ => "",
                        };
                        return prefix.encode_utf16().chain(self.key(&p.key)).collect();
                    }
                    _ => (),
                }
            }
            AstKind::PropertyDefinition(p) => member = Some(&p.key),
            AstKind::AccessorProperty(p) => member = Some(&p.key),
            _ => (),
        }
        if let Some(key) = member {
            let mut owner = nodes
                .ancestor_kinds(id)
                .find_map(|n| {
                    let AstKind::Class(c) = n else { return None };
                    Some(c.id.as_ref().map_or_else(
                        || self.inferred(nodes, c.node_id.get()),
                        |id| id.name.as_str().encode_utf16().collect(),
                    ))
                })
                .unwrap_or_default();
            owner.push(46);
            owner.extend(prefix.encode_utf16());
            if constructor {
                owner.extend("constructor".encode_utf16());
            } else {
                owner.extend(self.key(key));
            }
            return owner;
        }
        self.inferred(nodes, id)
    }
}

struct Table<'a> {
    analysis: &'a Analysis,
    indices: Vec<Option<i32>>,
    rows: Vec<String>,
}
impl Table<'_> {
    fn scope(&mut self, id: usize) -> i32 {
        if let Some(i) = self.indices[id] {
            return i;
        }
        let scope = &self.analysis.scopes[id];
        let mut at = scope.parent.map_or(-1, |p| self.scope(p));
        for _ in 0..scope.hidden {
            self.rows.push(format!("{at}\t?"));
            at = self.rows.len() as i32 - 1;
        }
        if id == scope.owner
            || self.analysis.scopes[scope.owner].body_scope == Some(id)
            || !scope.bindings.is_empty()
        {
            let mut row = at.to_string();
            if self.analysis.catches.contains(&id) {
                row.push_str("\t?");
            } else {
                for (name, _) in scope.bindings.iter().rev() {
                    row.push('\t');
                    row.push_str(name);
                }
            }
            self.rows.push(row);
            at = self.rows.len() as i32 - 1;
        }
        self.indices[id] = Some(at);
        at
    }
}

pub fn describe(
    nodes: &AstNodes,
    a: &Analysis,
    source: crate::offsets::Source,
    offsets: &Offsets,
    places: &[(usize, usize)],
) -> Vec<u16> {
    let names = Names { source, offsets };
    let mut table = Table {
        analysis: a,
        indices: vec![None; a.scopes.len()],
        rows: vec![],
    };
    let numbers: HashMap<_, _> = a.roots.iter().enumerate().map(|(i, &id)| (id, i)).collect();
    let mut count = HashMap::new();
    let mut rows = vec![];
    for &id in &a.roots {
        let parent = nodes
            .ancestor_ids(id)
            .find_map(|p| {
                // The TypeScript tree places the computed key under the method itself.
                let enclosing = match nodes.kind(p) {
                    AstKind::MethodDefinition(m) if m.value.node_id.get() != id => {
                        m.value.node_id.get()
                    }
                    AstKind::ObjectMethodProperty(m) if m.value.node_id.get() != id => {
                        m.value.node_id.get()
                    }
                    _ => p,
                };
                numbers.get(&enclosing)
            })
            .map_or(-1, |&i| i as i32);
        let scope = a.scopes[a.scope_at[&id]]
            .parent
            .map_or(-1, |p| table.scope(p));
        let name = names.label(nodes, id);
        *count.entry((parent, name.clone())).or_insert(0) += 1;
        rows.push((parent, scope, name));
    }
    let mut text = table.rows.join("\n").encode_utf16().collect::<Vec<_>>();
    text.extend([10, 10]);
    let mut seen = HashMap::new();
    for (i, (parent, scope, mut name)) in rows.into_iter().enumerate() {
        if name.is_empty() || count[&(parent, name.clone())] > 1 {
            let code = names.single_line(function_span(nodes, a.roots[i]));
            let hash = code.into_iter().fold(0x811c9dc5u32, |h, u| {
                (h ^ u32::from(u)).wrapping_mul(0x01000193)
            });
            name.extend(format!("~{hash:x}").encode_utf16());
        }
        let n = seen.entry((parent, name.clone())).or_insert(0);
        if *n != 0 {
            name.extend(format!("#{n}").encode_utf16());
        }
        *n += 1;
        let (entry, body) = places[i];
        text.extend(format!("{entry}\t{body}\t{parent}\t{scope}\t").encode_utf16());
        text.extend(name);
        text.push(10);
    }
    text
}
