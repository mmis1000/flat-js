//! Variables and declarations

use super::*;

/// Whether the object of a `with` statement supplies a name. `Ask` has the function that finds out.
pub(super) enum InWith {
    Yes,
    No,
    Ask(GcRef),
}

impl Vm {
    pub(super) fn type_error(&mut self, message: &str) -> JsValue {
        make_error_obj(&mut self.heap, &mut self.strings, &self.wk, self.realm.type_error_proto, "TypeError", message)
    }

    pub(super) fn syntax_error(&mut self, message: &str) -> JsValue {
        make_error_obj(&mut self.heap, &mut self.strings, &self.wk, self.realm.syntax_error_proto, "SyntaxError", message)
    }

    /// Names like `[this]` are from the compiler. No object of a `with` statement has them.
    pub(super) fn is_internal_name(&self, name: StrRef) -> bool {
        self.strings.get(name).code_unit_at(0) == Some(b'[' as u16)
    }

    pub(super) fn is_private_name(&self, name: StrRef) -> bool {
        self.is_internal_name(name) && self.strings.get(name).code_unit_at(1) == Some(b'#' as u16)
    }

    /// Whether only a call can tell what `obj` or its prototypes have, or `lookup_proto_prop` does not see all of it
    pub(super) fn has_exotic_lookup(&self, obj: GcRef) -> bool {
        self.is_exotic(obj)
            || match self.heap.get(obj) {
                HeapObj::Array(_) => true,
                HeapObj::Object(o) => o.primitive.is_some_and(|p| p.is_str()),
                _ => false,
            }
            || self.has_exotic_proto(obj)
    }

    /// HasBinding of an object environment: whether `wo`, the object of a `with` statement, supplies `name`
    pub(super) fn with_object_has(&mut self, wo: GcRef, name: StrRef) -> InWith {
        if self.is_internal_name(name) {
            return InWith::No;
        }
        let key = PropKey::Str(name);
        let found = |has| if has { InWith::Yes } else { InWith::No };
        let mut plain = found(self.lookup_proto_prop(Some(wo), key).is_some());
        let mut asks = self.has_exotic_lookup(wo);
        if !asks && matches!(plain, InWith::Yes) {
            match self.lookup_proto_prop(Some(wo), PropKey::Sym(SYM_UNSCOPABLES)).map(|d| d.kind) {
                Some(PropKind::Accessor { get, .. }) => asks = get.is_some(),
                Some(PropKind::Data { value, .. }) => {
                    if let Some(list) = value.as_obj() {
                        match self.lookup_proto_prop(Some(list), key).map(|d| d.kind) {
                            _ if self.has_exotic_lookup(list) => asks = true,
                            Some(PropKind::Accessor { get, .. }) => asks = get.is_some(),
                            Some(PropKind::Data { value, .. }) => plain = found(!self.is_truthy(value)),
                            None => {}
                        }
                    }
                }
                None => {}
            }
        }
        match self.root_hook("[withHas]") {
            Some(hook) if asks => InWith::Ask(hook),
            _ => plain,
        }
    }

    /// Whether the search for `name` from `scope` on gets to the object of a `with` statement
    pub(super) fn meets_with_object(&self, scope: GcRef, name: StrRef) -> bool {
        let mut cur = Some(scope);
        while let Some(er) = cur {
            let env = self.heap.get_env(er);
            if env.with_obj.is_some() {
                return env.parent.is_some();
            }
            if env.resolve_index(name).is_some() || env.indirect.as_ref().is_some_and(|ind| ind.iter().any(|(ln, _, _)| *ln == name)) {
                return false;
            }
            cur = env.parent;
        }
        false
    }

    /// Whether the variables in this scope are parameters of a `catch`. Those of a pattern have a scope of their own,
    /// within the one that has the thrown value under a name of the compiler.
    fn is_catch_scope(&self, env: &JsEnv) -> bool {
        env.env_kind == ENV_CATCH
            || env.parent.is_some_and(|p| {
                let parent = self.heap.get_env(p);
                parent.env_kind == ENV_CATCH && parent.names().first().is_some_and(|&n| self.is_internal_name(n))
            })
    }

    /// The variable environment that `var` declarations in `scope` belong to.
    pub(super) fn variable_env(&self, scope: GcRef) -> GcRef {
        let mut cur = Some(scope);
        while let Some(er) = cur {
            let env = self.heap.get_env(er);
            if matches!(env.env_kind, ENV_VAR | ENV_PARAM | ENV_GLOBAL) {
                return er;
            }
            cur = env.parent;
        }
        self.root_env
    }

    /// Whether `name` is bound between `scope` and `var_env` so that a `var` cannot pass it.
    pub(super) fn blocks_var(&self, scope: GcRef, var_env: GcRef, name: StrRef) -> bool {
        let mut walk = Some(scope);
        while let Some(er) = walk {
            if er == var_env {
                break;
            }
            let e = self.heap.get_env(er);
            if e.with_obj.is_none() && !self.is_catch_scope(e) && e.resolve_index(name).is_some() {
                return true;
            }
            walk = e.parent;
        }
        if var_env != self.root_env {
            let e = self.heap.get_env(var_env);
            if e.resolve_index(name).map_or(false, |slot| (e.get_flag(slot) & SLOT_LEXICAL) != 0) {
                return true;
            }
        }
        // In a parameter initializer (ENV_PARAM), var cannot shadow any parameter or `arguments` binding
        self.heap.get_env(var_env).env_kind == ENV_PARAM
            && (self.heap.get_env(var_env).resolve_index(name).is_some()
                || (name == self.wk.arguments
                    && self.heap.get_env(var_env).parent.map_or(false, |p| self.heap.get_env(p).resolve_index(name).is_some())))
    }

    /// The hidden binding in which an eval records whether its function in a block was hoisted.
    pub(super) fn block_func_marker(&mut self, name: StrRef) -> StrRef {
        let marker = format!("[annexB:{}]", self.strings.get(name).to_rust_string());
        self.strings.intern_str(&marker)
    }

    /// Annex B.3.3: turns the scratch entries for functions in blocks into `var` entries,
    /// or drops them if they would conflict. Returns each name with the outcome.
    #[inline(never)]
    pub(super) fn hoist_block_functions(&mut self, scope: GcRef, var_env: GcRef) -> Vec<(StrRef, bool)> {
        let mut outcomes = Vec::new();
        for i in 0..self.name_scratch.len() {
            if self.flag_scratch[i] != SLOT_BLOCK_FUNC {
                continue;
            }
            let name = self.name_scratch[i];
            let mut hoisted = !self.blocks_var(scope, var_env, name);
            if hoisted && var_env == self.root_env {
                let declarable = match self.heap.get(self.realm.global_obj) {
                    HeapObj::Object(o) => o.extensible,
                    _ => true,
                } || self.heap.own_props(self.realm.global_obj)
                    .and_then(|p| prop_list_get(p, PropKey::Str(name)))
                    .is_some();
                hoisted = declarable && !crate::limits::scanned(&self.global_lex_names).contains(&name);
            }
            if hoisted {
                self.flag_scratch[i] = SLOT_VAR;
            }
            outcomes.push((name, hoisted));
        }
        if !outcomes.is_empty() {
            let mut i = 0;
            while i < self.name_scratch.len() {
                if self.flag_scratch[i] == SLOT_BLOCK_FUNC {
                    self.name_scratch.remove(i);
                    self.flag_scratch.remove(i);
                } else {
                    i += 1;
                }
            }
        }
        outcomes
    }

    /// Opcode 163: the environment a function in a block is also stored in, if it was hoisted.
    #[inline(never)]
    pub(super) fn resolve_function_var(&mut self, scope: GcRef, name: StrRef) -> JsValue {
        let var_env = self.variable_env(scope);
        let marker = self.block_func_marker(name);
        let mut walk = Some(scope);
        while let Some(er) = walk {
            if er == var_env {
                break;
            }
            let e = self.heap.get_env(er);
            if e.with_obj.is_none() {
                if let Some(slot) = e.resolve_index(marker) {
                    if e.get_slot(slot) == JsValue::FALSE {
                        return JsValue::UNDEFINED;
                    }
                    break;
                }
            }
            walk = e.parent;
        }
        if var_env == self.root_env && crate::limits::scanned(&self.global_lex_names).contains(&name) {
            return JsValue::UNDEFINED;
        }
        JsValue::from_obj(var_env)
    }

    /// CanDeclareGlobalFunction and CanDeclareGlobalVar for the scratch names, functions first
    fn check_global_vars(&mut self, is_extensible: bool) -> Result<(), JsValue> {
        for functions in [true, false] {
            for i in 0..self.name_scratch.len() {
                let flag = self.flag_scratch[i];
                if flag & SLOT_VAR == 0 || (flag & SLOT_FUNC_DECL != 0) != functions {
                    continue;
                }
                let name = PropKey::Str(self.name_scratch[i]);
                let message = match self.heap.own_props(self.realm.global_obj).and_then(|p| prop_list_get(p, name)) {
                    None if !is_extensible && functions => "Cannot declare global function on non-extensible global object",
                    None if !is_extensible => "Cannot declare global variable on non-extensible global object",
                    Some(d) if functions && !d.configurable && !(d.enumerable && matches!(d.kind, PropKind::Data { writable: true, .. })) => {
                        "Cannot redeclare non-configurable global function"
                    }
                    _ => continue,
                };
                return Err(self.type_error(message));
            }
        }
        Ok(())
    }

    /// ES262 16.1.7 GlobalDeclarationInstantiation for the names in `name_scratch`/`flag_scratch`.
    #[inline(never)]
    pub(super) fn instantiate_global_declarations(&mut self) -> Result<GcRef, JsValue> {
        self.is_script_eval = false;
        self.hoist_block_functions(self.root_env, self.root_env);
        // ES262 16.1.7 GlobalDeclarationInstantiation validation pass
        let global_extensible = match self.heap.get(self.realm.global_obj) {
            HeapObj::Object(o) => o.extensible,
            _ => true,
        };
        let conflict = "Identifier has already been declared";
        for i in 0..self.name_scratch.len() {
            let name = self.name_scratch[i];
            let is_lexical = self.flag_scratch[i] & SLOT_LEXICAL != 0;
            if (is_lexical || self.flag_scratch[i] & SLOT_VAR != 0) && crate::limits::scanned(&self.global_lex_names).contains(&name) {
                return Err(self.syntax_error(conflict));
            }
            if is_lexical {
                if crate::limits::scanned(&self.global_var_names).contains(&name) {
                    return Err(self.syntax_error(conflict));
                }
                let own = self.heap.own_props(self.realm.global_obj).and_then(|p| prop_list_get(p, PropKey::Str(name)));
                if own.is_some_and(|d| !d.configurable) {
                    return Err(self.syntax_error("Cannot declare lexical binding for non-configurable global property"));
                }
            }
        }
        self.check_global_vars(global_extensible)?;
        // Functions come first, and each kind in the order of the source. The list has the reverse order.
        let mut entries: Vec<(StrRef, u8)> = self.name_scratch.iter().copied().zip(self.flag_scratch.iter().copied()).rev().collect();
        entries.sort_by_key(|&(_, flag)| flag & SLOT_FUNC_DECL == 0);
        (self.name_scratch, self.flag_scratch) = entries.into_iter().unzip();
        // Commit validated global bindings directly into `root_env` and `global_obj`
        for i in 0..self.name_scratch.len() {
            let name = self.name_scratch[i];
            let fl = self.flag_scratch[i];
            if (fl & SLOT_LEXICAL) != 0 {
                if !crate::limits::scanned(&self.global_lex_names).contains(&name) {
                    self.global_lex_names.push(name);
                }
                self.heap.get_env_mut(self.root_env).push_binding(name, JsValue::UNDEFINED, fl);
            } else if (fl & SLOT_VAR) != 0 {
                if !crate::limits::scanned(&self.global_var_names).contains(&name) {
                    self.global_var_names.push(name);
                }
                if (fl & SLOT_FUNC_DECL) == 0 && self.has_global_accessor(name) {
                    continue;
                }
                let existing_val = self.heap.own_props(self.realm.global_obj)
                    .and_then(|p| prop_list_get(p, PropKey::Str(name)))
                    .and_then(|d| match d.kind {
                        PropKind::Data { value, .. } => Some(value),
                        _ => None,
                    });
                if existing_val.is_none() {
                    self.heap.define_own_str_prop(
                        self.realm.global_obj,
                        name,
                        PropDesc {
                            kind: PropKind::Data { value: JsValue::UNDEFINED, writable: true },
                            enumerable: true,
                            configurable: false,
                        },
                    );
                } else if (fl & SLOT_FUNC_DECL) != 0 {
                    let is_cfg = self.heap.own_props(self.realm.global_obj)
                        .and_then(|p| prop_list_get(p, PropKey::Str(name)))
                        .map_or(false, |d| d.configurable);
                    if is_cfg {
                        self.heap.define_own_str_prop(
                            self.realm.global_obj,
                            name,
                            PropDesc {
                                kind: PropKind::Data { value: JsValue::UNDEFINED, writable: true },
                                enumerable: true,
                                configurable: false,
                            },
                        );
                    }
                }
                self.heap.get_env_mut(self.root_env).push_binding(name, existing_val.unwrap_or(JsValue::UNDEFINED), fl);
            } else {
                self.heap.get_env_mut(self.root_env).push_binding(name, JsValue::UNDEFINED, fl);
            }
        }
        Ok(self.root_env)
    }

    /// `delete` of a property of the global object, which may also be a variable
    pub(super) fn delete_global(&mut self, name: StrRef) -> bool {
        let ok = self.heap.own_props_mut(self.realm.global_obj).map_or(true, |props| prop_list_delete(props, PropKey::Str(name)));
        if ok {
            let env = self.heap.get_env_mut(self.root_env);
            if let Some(slot) = env.resolve_index(name).filter(|&slot| env.get_flag(slot) & SLOT_VAR != 0) {
                env.delete_slot(slot);
            }
        }
        ok
    }

    /// Whether `var name` finds an accessor property of the global object. It needs no binding then.
    pub(super) fn has_global_accessor(&self, name: StrRef) -> bool {
        self.heap
            .own_props(self.realm.global_obj)
            .and_then(|p| prop_list_get(p, PropKey::Str(name)))
            .map_or(false, |d| !matches!(d.kind, PropKind::Data { .. }))
    }

    /// ES262 19.2.1.3 EvalDeclarationInstantiation (non-strict) for the scratch names.
    #[inline(never)]
    pub(super) fn instantiate_eval_declarations(&mut self, scope: GcRef) -> Result<GcRef, JsValue> {
        let var_env = self.variable_env(scope);
        let block_functions = self.hoist_block_functions(scope, var_env);
        let global_extensible = match self.heap.get(self.realm.global_obj) {
            HeapObj::Object(o) => o.extensible,
            _ => true,
        };
        for i in 0..self.name_scratch.len() {
            let name = self.name_scratch[i];
            // Step 5.d: check what is bound between the eval and var_env, and var_env's lexical declarations
            if self.flag_scratch[i] & SLOT_VAR != 0
                && (self.blocks_var(scope, var_env, name)
                    || (var_env == self.root_env && crate::limits::scanned(&self.global_lex_names).contains(&name)))
            {
                return Err(self.syntax_error("Identifier has already been declared"));
            }
        }
        if var_env == self.root_env {
            self.check_global_vars(global_extensible)?;
        }
        // Hoist validated var/function declarations into `var_env` (and `global_obj`)
        for i in 0..self.name_scratch.len() {
            let name = self.name_scratch[i];
            let fl = self.flag_scratch[i];
            if (fl & SLOT_VAR) == 0 {
                continue;
            }
            if var_env == self.root_env {
                if (fl & SLOT_FUNC_DECL) == 0 && self.has_global_accessor(name) {
                    continue;
                }
                let existing_val = self.heap.own_props(self.realm.global_obj)
                    .and_then(|p| prop_list_get(p, PropKey::Str(name)))
                    .and_then(|d| match d.kind {
                        PropKind::Data { value, .. } => Some(value),
                        _ => None,
                    });
                if existing_val.is_none() {
                    self.heap.define_own_str_prop(
                        self.realm.global_obj,
                        name,
                        PropDesc {
                            kind: PropKind::Data { value: JsValue::UNDEFINED, writable: true },
                            enumerable: true,
                            configurable: true,
                        },
                    );
                } else if (fl & SLOT_FUNC_DECL) != 0 {
                    let is_cfg = self.heap.own_props(self.realm.global_obj)
                        .and_then(|p| prop_list_get(p, PropKey::Str(name)))
                        .map_or(false, |d| d.configurable);
                    if is_cfg {
                        self.heap.define_own_str_prop(
                            self.realm.global_obj,
                            name,
                            PropDesc {
                                kind: PropKind::Data { value: JsValue::UNDEFINED, writable: true },
                                enumerable: true,
                                configurable: true,
                            },
                        );
                    }
                }
                if self.heap.get_env(self.root_env).resolve_index(name).is_none() {
                    self.heap.get_env_mut(self.root_env).push_binding(
                        name,
                        existing_val.unwrap_or(JsValue::UNDEFINED),
                        SLOT_VAR | SLOT_DELETABLE,
                    );
                }
            } else if self.heap.get_env(var_env).resolve_index(name).is_none() {
                self.heap.get_env_mut(var_env).push_binding(name, JsValue::UNDEFINED, SLOT_DELETABLE);
            }
        }
        // Put ONLY lexical (`let`/`const`/`class`) bindings on eval's own lexical JsEnv;
        // `var`/`function` bindings live exclusively on `var_env` (and `global_obj` when global).
        let mut lex_names = Vec::new();
        let mut lex_flags = Vec::new();
        for i in 0..self.name_scratch.len() {
            if (self.flag_scratch[i] & SLOT_VAR) == 0 {
                lex_names.push(self.name_scratch[i]);
                lex_flags.push(self.flag_scratch[i]);
            }
        }
        let mut env = JsEnv::new_with_flags(Some(scope), &lex_names, &lex_flags);
        for (name, hoisted) in block_functions {
            let marker = self.block_func_marker(name);
            env.push_binding(marker, JsValue::from_bool(hoisted), 0);
        }
        Ok(self.heap.alloc(HeapObj::Env(env)))
    }
}
