use super::*;

#[derive(Clone, Copy)]
struct IteratorSlots {
    iter: i32,
    entry: i32,
    done: i32,
}

#[derive(Default)]
struct Layout {
    count: i32,
    names: usize,
}
impl Layout {
    fn temp(&mut self) -> i32 {
        let n = self.count;
        self.count += 1;
        self.names += 1;
        n
    }
}

fn bare<'a>(
    pattern: &'a BindingPattern<'a>,
) -> (&'a BindingPattern<'a>, Option<&'a Expression<'a>>) {
    if let BindingPattern::AssignmentPattern(d) = pattern {
        (&d.left, Some(&d.right))
    } else {
        (pattern, None)
    }
}

fn measure(pattern: &BindingPattern) -> Layout {
    let mut layout = Layout::default();
    let mut add = |child: &BindingPattern, temps: i32| {
        let (p, _) = bare(child);
        let nested = measure(p);
        let n = temps + i32::from(matches!(p, BindingPattern::BindingIdentifier(_)));
        layout.count += nested.count + n;
        layout.names += nested.names + n as usize;
    };
    match pattern {
        BindingPattern::ArrayPattern(a) => {
            for p in &a.elements {
                if let Some(p) = p.as_binding_pattern() {
                    add(p, 1);
                }
            }
            if let Some(rest) = &a.rest {
                add(&rest.argument, 2);
            }
            layout.count += 3;
            layout.names += 4;
        }
        BindingPattern::ObjectPattern(o) => {
            for p in &o.properties {
                add(&p.value, 2);
            }
            if let Some(rest) = &o.rest {
                add(&rest.argument, 1);
            }
        }
        _ => (),
    }
    layout
}

impl Generator<'_> {
    fn temp_read(&mut self, n: i32) {
        self.int(self.temp_depth);
        self.int(n);
        self.op(GET_STATIC_UNCHECKED);
    }
    fn temp_write(&mut self, n: i32) {
        self.int(self.temp_depth);
        self.int(n);
        self.op(SET_STATIC_UNCHECKED);
        self.op(POP);
    }
    fn temp_bool(&mut self, n: i32, value: bool) {
        self.lit(Literal::Boolean(value));
        self.temp_write(n);
    }
    fn advance(&mut self, t: IteratorSlots) {
        let skip = self.out.label();
        self.offset(skip);
        self.temp_read(t.done);
        self.op(JUMP_IF);
        self.temp_bool(t.done, true);
        self.temp_read(t.iter);
        self.op(ITERATOR_NEXT);
        self.temp_write(t.entry);
        self.temp_read(t.entry);
        self.op(ENTRY_IS_DONE);
        self.temp_write(t.done);
        self.out.bind(skip);
    }
    fn element_value(&mut self, t: IteratorSlots, value: i32) {
        let done = self.out.label();
        let end = self.out.label();
        self.offset(done);
        self.temp_read(t.done);
        self.op(JUMP_IF);
        self.temp_bool(t.done, true);
        self.temp_read(t.entry);
        self.op(ENTRY_GET_VALUE);
        self.temp_write(value);
        self.temp_bool(t.done, false);
        self.offset(end);
        self.op(JUMP);
        self.out.bind(done);
        self.op(UNDEFINED_LITERAL);
        self.temp_write(value);
        self.out.bind(end);
    }
    fn iterator_rest(&mut self, t: IteratorSlots, array: i32, value: i32) {
        self.op(ARRAY_LITERAL);
        self.temp_write(array);
        let head = self.out.label();
        let exit = self.out.label();
        self.out.bind(head);
        self.advance(t);
        self.offset(exit);
        self.temp_read(t.done);
        self.op(JUMP_IF);
        self.element_value(t, value);
        self.temp_read(array);
        self.op(DUPLICATE);
        self.lit("length");
        self.op(GET);
        self.temp_read(value);
        self.op(DEFINE_KEEP_CTX);
        self.temp_write(array);
        self.offset(head);
        self.op(JUMP);
        self.out.bind(exit);
    }
    fn iterator_close(&mut self, t: IteratorSlots, suppress: bool) {
        let skip = self.out.label();
        self.temp_depth = i32::from(suppress);
        self.offset(skip);
        self.temp_read(t.done);
        self.op(JUMP_IF);
        self.temp_bool(t.done, true);
        self.temp_read(t.iter);
        self.lit(Literal::Boolean(suppress));
        self.op(ITERATOR_CLOSE);
        self.out.bind(skip);
        self.temp_depth = 0;
    }
    fn iterator_pattern(
        &mut self,
        t: IteratorSlots,
        src: i32,
        error: &str,
        body: impl FnOnce(&mut Self) -> Result,
    ) -> Result {
        self.temp_read(src);
        self.op(GET_ITERATOR);
        self.temp_write(t.iter);
        self.temp_bool(t.done, false);
        let exit = self.out.label();
        let catch = self.out.label();
        let finally = self.out.label();
        self.offset(exit);
        self.offset(catch);
        self.offset(finally);
        self.lit(error);
        self.op(INIT_TRY_CATCH);
        body(self)?;
        self.op(EXIT_TRY_CATCH_FINALLY);
        self.out.bind(catch);
        self.iterator_close(t, true);
        self.reference(error, self.span);
        self.op(GET);
        self.op(THROW);
        self.out.bind(finally);
        self.iterator_close(t, false);
        self.op(EXIT_TRY_CATCH_FINALLY);
        self.out.bind(exit);
        Ok(())
    }
    fn default_value(&mut self, value: i32, init: &Expression, hint: Option<&str>) -> Result {
        let skip = self.out.label();
        self.offset(skip);
        self.temp_read(value);
        self.op(UNDEFINED_LITERAL);
        self.op(B_EQUALS_EQUALS_EQUALS);
        self.op(JUMP_IF_NOT);
        if let Some(name) = hint {
            self.named(init, name)?;
        } else {
            self.expr(init)?;
        }
        self.temp_write(value);
        self.out.bind(skip);
        Ok(())
    }
    fn capture(&mut self, p: &BindingPattern, target: Option<i32>) {
        if let (BindingPattern::BindingIdentifier(id), Some(n)) = (p, target) {
            if self.access(id.name.as_str()).is_none() {
                self.reference(id.name.as_str(), self.span);
                self.op(RESOLVE_SCOPE);
                self.op(POP);
                self.temp_write(n);
            }
        }
    }
    fn binding_key(&mut self, key: &PropertyKey) -> Result {
        let old = self.span;
        match key {
            PropertyKey::StaticNumericLiteral(n) => {
                self.span = n.span;
                self.lit(n.value);
            }
            PropertyKey::StaticStringLiteral(n) => {
                self.span = n.span;
                self.lit(Literal::String(n.value.encode_utf16().collect()));
            }
            k => self.key(k)?,
        }
        self.span = old;

        Ok(())
    }
    fn binding(
        &mut self,
        p: &BindingPattern,
        src: i32,
        kind: i32,
        target: Option<i32>,
        layout: &mut Layout,
    ) -> Result {
        let (p, init) = bare(p);
        if let Some(init) = init {
            self.default_value(src, init, binding_id(p).ok())?;
        }
        match p {
            BindingPattern::BindingIdentifier(id) => {
                let name = id.name.as_str();
                let slot = self.access(name);
                let reference = |g: &mut Self| {
                    if let Some(t) = target {
                        g.temp_read(t);
                    } else {
                        g.op(GET_RECORD);
                    }
                    g.lit(name);
                };
                if let Some(a) = slot {
                    self.temp_read(src);
                    self.slot(a);
                    self.op(SET_INITIALIZED_STATIC);
                } else {
                    reference(self);
                    self.temp_read(src);
                    self.op(if kind == var_type::VAR {
                        SET
                    } else {
                        SET_INITIALIZED
                    });
                }
                self.op(POP);
                if kind == var_type::CONST {
                    self.internal = true;
                    if let Some(a) = slot {
                        self.slot(a);
                        self.op(FREEZE_VARIABLE_STATIC);
                    } else {
                        reference(self);
                        self.op(FREEZE_VARIABLE);
                        self.op(POP);
                        self.op(POP);
                    }
                    self.internal = false;
                }
            }
            BindingPattern::ArrayPattern(a) => {
                let error = format!(
                    "[binding.error:{}]",
                    self.temp_base + layout.names + measure(p).names - 1
                );
                let t = IteratorSlots {
                    iter: layout.temp(),
                    entry: layout.temp(),
                    done: layout.temp(),
                };
                self.iterator_pattern(t, src, &error, |g| {
                    for item in &a.elements {
                        let Some(child) = item.as_binding_pattern() else {
                            g.advance(t);
                            continue;
                        };
                        let (raw, _) = bare(child);
                        let value = layout.temp();
                        let target = binding_id(raw).ok().map(|_| layout.temp());
                        g.capture(raw, target);
                        g.advance(t);
                        g.element_value(t, value);
                        g.binding(child, value, kind, target, layout)?;
                    }
                    if let Some(rest) = &a.rest {
                        let raw = &rest.argument;
                        let value = layout.temp();
                        let target = binding_id(raw).ok().map(|_| layout.temp());
                        g.capture(raw, target);
                        g.iterator_rest(t, value, layout.temp());
                        g.binding(raw, value, kind, target, layout)?;
                    }
                    Ok(())
                })?;
                layout.names += 1;
            }
            BindingPattern::ObjectPattern(o) => {
                self.temp_read(src);
                self.op(REQUIRE_OBJECT_COERCIBLE);
                self.op(POP);
                let mut keys = vec![];
                for prop in &o.properties {
                    let (raw, _) = bare(&prop.value);
                    let target = binding_id(raw).ok().map(|_| layout.temp());
                    let value = layout.temp();
                    let key = layout.temp();
                    self.binding_key(&prop.key)?;
                    self.temp_write(key);
                    self.capture(raw, target);
                    self.temp_read(src);
                    self.temp_read(key);
                    self.op(GET);
                    self.temp_write(value);
                    self.binding(&prop.value, value, kind, target, layout)?;
                    keys.push(key);
                }
                if let Some(rest) = &o.rest {
                    let raw = &rest.argument;
                    let target = binding_id(raw).ok().map(|_| layout.temp());
                    self.capture(raw, target);
                    let value = layout.temp();
                    self.temp_read(src);
                    for &k in &keys {
                        self.temp_read(k);
                    }
                    self.int(keys.len() as i32);
                    self.op(OBJECT_REST);
                    self.temp_write(value);
                    self.binding(raw, value, kind, target, layout)?;
                }
            }
            BindingPattern::AssignmentPattern(_) => unreachable!(),
        }
        Ok(())
    }
    fn synthetic(&mut self, count: i32) {
        self.internal = true;
        self.lit("[syntheticScope]");
        self.int(var_type::VAR);
        for _ in 0..count {
            self.lit("");
            self.int(var_type::VAR);
        }
        self.int(count + 1);
        self.op(ENTER_SCOPE);
        self.internal = false;
        self.shift += 1;
    }
    fn synthetic_end(&mut self) {
        self.shift -= 1;
        self.internal = true;
        self.op(LEAVE_SCOPE);
        self.internal = false;
    }
    pub(super) fn initialize(
        &mut self,
        p: &BindingPattern,
        kind: i32,
        init: Option<&Expression>,
        source: impl FnOnce(&mut Self) -> Result,
    ) -> Result {
        let size = measure(p);
        let mut layout = Layout::default();
        let src = layout.temp();
        let old_base = self.temp_base;
        self.temp_base = self.name_counter;
        self.name_counter += size.names + 1;
        self.synthetic(size.count + 1);
        source(self)?;
        self.temp_write(src);
        if let Some(expr) = init {
            self.default_value(src, expr, binding_id(p).ok())?;
        }
        self.binding(p, src, kind, None, &mut layout)?;
        self.synthetic_end();
        self.temp_base = old_base;
        debug_assert_eq!(layout.count, size.count + 1);
        Ok(())
    }
}

enum Assign<'a> {
    Name(&'a str, Option<i32>),
    Member(&'a MemberExpression<'a>, i32, i32),
    Array(
        IteratorSlots,
        Vec<Option<Part<'a>>>,
        Option<(Box<Part<'a>>, i32)>,
        String,
    ),
    Object(
        Vec<(Option<&'a PropertyKey<'a>>, i32, Part<'a>)>,
        Option<Box<Part<'a>>>,
    ),
}
struct Part<'a> {
    value: i32,
    target: Assign<'a>,
    infer: bool,
    default: Option<&'a Expression<'a>>,
}

impl Generator<'_> {
    fn plan_name<'a>(&self, name: &'a str, l: &mut Layout) -> Assign<'a> {
        Assign::Name(name, self.access(name).is_none().then(|| l.temp()))
    }
    fn plan_part<'a>(
        &self,
        t: &'a AssignmentTargetMaybeDefault<'a>,
        value: i32,
        l: &mut Layout,
    ) -> Result<Part<'a>> {
        let (raw, default) = match t {
            AssignmentTargetMaybeDefault::AssignmentTargetWithDefault(d) => {
                (&d.binding, Some(&d.init))
            }
            other => (other.to_assignment_target(), None),
        };
        Ok(Part {
            value,
            target: self.plan_assignment(raw, l)?,
            default,
            infer: t.span().start == raw.span().start,
        })
    }
    fn plan_assignment<'a>(
        &self,
        t: &'a AssignmentTarget<'a>,
        l: &mut Layout,
    ) -> Result<Assign<'a>> {
        Ok(match t {
            AssignmentTarget::AssignmentTargetIdentifier(id) => self.plan_name(id.name.as_str(), l),
            AssignmentTarget::ArrayAssignmentTarget(a) => {
                let iter = IteratorSlots {
                    iter: l.temp(),
                    entry: l.temp(),
                    done: l.temp(),
                };
                let mut parts = vec![];
                for item in &a.elements {
                    let part = if let Some(t) = item.as_assignment_target_maybe_default() {
                        Some(self.plan_part(t, l.temp(), l)?)
                    } else {
                        None
                    };
                    parts.push(part);
                }
                let rest = if let Some(r) = &a.rest {
                    let value = l.temp();
                    let rest_value = if r.target.as_simple_assignment_target().is_none() {
                        Some(l.temp())
                    } else {
                        None
                    };
                    let p = Part {
                        infer: true,
                        value,
                        target: self.plan_assignment(&r.target, l)?,
                        default: None,
                    };
                    Some((Box::new(p), rest_value.unwrap_or_else(|| l.temp())))
                } else {
                    None
                };
                let error = format!("[assign.error:{}]", self.name_counter + l.names);
                l.names += 1;
                Assign::Array(iter, parts, rest, error)
            }
            AssignmentTarget::ObjectAssignmentTarget(o) => {
                let mut parts = vec![];
                for item in &o.properties {
                    let value = l.temp();
                    let key = l.temp();
                    parts.push(match item {
                        AssignmentTargetProperty::AssignmentTargetPropertyIdentifier(p) => (
                            None,
                            key,
                            Part {
                                infer: true,
                                value,
                                target: self.plan_name(p.binding.name.as_str(), l),
                                default: p.init.as_ref(),
                            },
                        ),
                        AssignmentTargetProperty::AssignmentTargetPropertyProperty(p) => {
                            (Some(&p.name), key, self.plan_part(&p.binding, value, l)?)
                        }
                    });
                }
                let rest = if let Some(r) = &o.rest {
                    Some(Box::new(Part {
                        infer: true,
                        value: l.temp(),
                        target: self.plan_assignment(&r.target, l)?,
                        default: None,
                    }))
                } else {
                    None
                };
                Assign::Object(parts, rest)
            }
            other => Assign::Member(
                other
                    .as_member_expression()
                    .ok_or_else(|| unsupported(other, "assignment reference"))?,
                l.temp(),
                l.temp(),
            ),
        })
    }
    fn capture_part(&mut self, part: &Part) -> Result {
        match &part.target {
            Assign::Name(n, Some(temp)) => {
                self.reference(n, self.span);
                self.op(RESOLVE_SCOPE);
                self.op(POP);
                self.temp_write(*temp);
            }
            Assign::Member(m, base, key) => {
                self.member(m)?;
                self.temp_write(*key);
                self.temp_write(*base);
            }
            _ => (),
        }
        Ok(())
    }
    fn apply_part(&mut self, part: &Part) -> Result {
        let src = part.value;
        if let Some(expr) = part.default {
            self.default_value(
                src,
                expr,
                match part.target {
                    Assign::Name(n, _) if part.infer => Some(n),
                    _ => None,
                },
            )?;
        }
        match &part.target {
            Assign::Name(name, slot) => {
                if let Some(temp) = slot {
                    self.temp_read(*temp);
                    self.lit(*name);
                    self.temp_read(src);
                    self.op(SET);
                } else {
                    let a = self.access(name).unwrap();
                    self.temp_read(src);
                    self.slot(a);
                    self.op(if a.2 {
                        SET_STATIC_UNCHECKED
                    } else {
                        SET_STATIC
                    });
                }
                self.op(POP);
            }
            Assign::Member(_, base, key) => {
                self.temp_read(*base);
                self.temp_read(*key);
                self.temp_read(src);
                self.op(SET);
                self.op(POP);
            }
            Assign::Array(t, parts, rest, error) => {
                self.iterator_pattern(*t, src, error, |g| {
                    for item in parts {
                        if let Some(p) = item {
                            g.capture_part(p)?;
                            g.advance(*t);
                            g.element_value(*t, p.value);
                            g.apply_part(p)?;
                        } else {
                            g.advance(*t);
                        }
                    }
                    if let Some((p, value)) = rest {
                        g.capture_part(p)?;
                        g.iterator_rest(*t, p.value, *value);
                        g.apply_part(p)?;
                    }
                    Ok(())
                })?;
            }
            Assign::Object(parts, rest) => {
                self.temp_read(src);
                self.op(REQUIRE_OBJECT_COERCIBLE);
                self.op(POP);
                for (key, slot, p) in parts {
                    if let Some(k) = key {
                        self.binding_key(k)?;
                    } else if let Assign::Name(n, _) = p.target {
                        self.lit(n);
                    }
                    self.temp_write(*slot);
                    self.capture_part(p)?;
                    self.temp_read(src);
                    self.temp_read(*slot);
                    self.op(GET);
                    self.temp_write(p.value);
                    self.apply_part(p)?;
                }
                if let Some(p) = rest {
                    self.capture_part(p)?;
                    self.temp_read(src);
                    for (_, slot, _) in parts {
                        self.temp_read(*slot);
                    }
                    self.int(parts.len() as i32);
                    self.op(OBJECT_REST);
                    self.temp_write(p.value);
                    self.apply_part(p)?;
                }
            }
        }
        Ok(())
    }
    pub(super) fn assign_pattern(
        &mut self,
        target: &AssignmentTarget,
        preserve: bool,
        source: impl FnOnce(&mut Self) -> Result,
    ) -> Result {
        let mut l = Layout::default();
        let value = l.temp();
        let part = Part {
            infer: true,
            value,
            target: self.plan_assignment(target, &mut l)?,
            default: None,
        };
        self.name_counter += l.names;
        self.synthetic(l.count);
        source(self)?;
        self.temp_write(value);
        self.apply_part(&part)?;
        if preserve {
            self.temp_read(value);
        }
        self.synthetic_end();
        Ok(())
    }
}
