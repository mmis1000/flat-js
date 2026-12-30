use crate::CompileError;
use oxc_ast::ast::*;

#[derive(Default, Debug)]
pub struct Module {
    pub requests: Vec<Request>,
    pub imports: Vec<(String, Reference)>,
    pub exports: Vec<(String, Reference)>,
    pub stars: Vec<u32>,
    pub has_await: bool,
    pub body_offset: u32,
}

#[derive(Debug)]
pub struct Request {
    pub specifier: Vec<u16>,
    pub attributes: Vec<(Vec<u16>, Vec<u16>)>,
    pub phase: &'static str,
}

#[derive(Clone, Debug)]
pub struct Reference {
    pub request: Option<u32>,
    pub name: Option<String>,
}

fn name(n: &ModuleExportName) -> String {
    match n {
        ModuleExportName::IdentifierName(n) => n.name.to_string(),
        ModuleExportName::IdentifierReference(n) => n.name.to_string(),
        ModuleExportName::StringLiteral(n) => {
            n.value.as_str().expect("validated export name").to_string()
        }
    }
}

impl Module {
    fn request(
        &mut self,
        source: &StringLiteral,
        clause: Option<&WithClause>,
        phase: Option<ImportPhase>,
    ) -> u32 {
        let specifier = source.value.encode_utf16().collect::<Vec<_>>();
        let phase = match phase {
            Some(ImportPhase::Defer) => "defer",
            Some(ImportPhase::Source) => "source",
            None => "evaluation",
        };
        let mut attributes = vec![];
        if let Some(c) = clause {
            for attr in &c.with_entries {
                let key = match &attr.key {
                    ImportAttributeKey::Identifier(n) => n.name.as_str().encode_utf16().collect(),
                    ImportAttributeKey::StringLiteral(s) => s.value.encode_utf16().collect(),
                };
                attributes.push((key, attr.value.value.encode_utf16().collect()));
            }
        }
        if let Some(i) = self.requests.iter().position(|r| {
            r.specifier == specifier
                && r.phase == phase
                && r.attributes.len() == attributes.len()
                && r.attributes.iter().all(|a| attributes.contains(a))
        }) {
            return i as u32;
        }
        let i = self.requests.len();
        self.requests.push(Request {
            specifier,
            attributes,
            phase,
        });
        i as u32
    }
    fn local(&mut self, export: &str, local: &str) {
        self.exports.push((
            export.into(),
            Reference {
                request: None,
                name: Some(local.into()),
            },
        ));
    }
    pub(crate) fn collect(program: &Program) -> Result<Self, CompileError> {
        let mut m = Module::default();
        for s in &program.body {
            use Statement::*;
            match s {
                ImportDeclaration(d) => {
                    let request = Some(m.request(&d.source, d.with_clause.as_deref(), d.phase));
                    for item in d.specifiers.iter().flatten() {
                        use ImportDeclarationSpecifier::*;
                        let (local, name) = match item {
                            ImportSpecifier(i) => (i.local.name, Some(name(&i.imported))),
                            ImportDefaultSpecifier(i) => (i.local.name, Some("default".into())),
                            ImportNamespaceSpecifier(i) => (i.local.name, None),
                        };
                        m.imports
                            .push((local.to_string(), Reference { request, name }));
                    }
                }
                ExportAllDeclaration(d) => {
                    let i = m.request(&d.source, d.with_clause.as_deref(), None);
                    if let Some(n) = &d.exported {
                        m.exports.push((
                            name(n),
                            Reference {
                                request: Some(i),
                                name: None,
                            },
                        ));
                    } else {
                        m.stars.push(i);
                    }
                }
                ExportDeclaration(d) => match &d.declaration {
                    Declaration::VariableDeclaration(v) => {
                        for decl in &v.declarations {
                            for id in decl.id.get_binding_identifiers() {
                                m.local(id.name.as_str(), id.name.as_str());
                            }
                        }
                    }
                    Declaration::FunctionDeclaration(f) => {
                        let id = f.id.as_ref().unwrap().name.as_str();
                        m.local(id, id);
                    }
                    Declaration::ClassDeclaration(c) => {
                        let id = c.id.as_ref().unwrap().name.as_str();
                        m.local(id, id);
                    }
                    _ => {
                        return Err(CompileError::Unsupported {
                            offset: d.span.start,
                            construct: "export declaration",
                        })
                    }
                },
                ExportFromDeclaration(d) => {
                    let request = Some(m.request(&d.source, d.with_clause.as_deref(), None));
                    for item in &d.specifiers {
                        m.exports.push((
                            name(&item.exported),
                            Reference {
                                request,
                                name: Some(name(&item.local)),
                            },
                        ));
                    }
                }
                ExportNamedDeclaration(d) => {
                    for item in &d.specifiers {
                        m.local(&name(&item.exported), &name(&item.local));
                    }
                }
                ExportDefaultDeclaration(d) => {
                    let id = match &d.declaration {
                        ExportDefaultDeclarationKind::FunctionDeclaration(f) => f.id.as_ref(),
                        ExportDefaultDeclarationKind::ClassDeclaration(c) => c.id.as_ref(),
                        _ => None,
                    };
                    m.local("default", id.map_or("*default*", |id| id.name.as_str()));
                }
                _ => (),
            }
        }
        for (_, link) in &mut m.exports {
            if link.request.is_none() {
                if let Some((_, import)) = m
                    .imports
                    .iter()
                    .find(|(n, _)| Some(n) == link.name.as_ref())
                {
                    if m.requests[import.request.unwrap() as usize].phase == "evaluation" {
                        *link = import.clone();
                    }
                }
            }
        }
        Ok(m)
    }
}
