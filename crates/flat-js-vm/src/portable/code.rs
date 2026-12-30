//! Names for the code of the built-ins, which has other numbers and positions in each build.

use std::cell::OnceCell;
use std::collections::HashMap;

use super::codec::{Portable, Reader, Res, Writer};
use crate::heap::fields::mix;

/// Written by `scripts/build-vm-builtins.cjs`; see `describeFunctions` in `src/compiler/function-table.ts`
const BUILTIN_FUNCTIONS: &str = include_str!("../builtin_functions.txt");
const NATIVE_IDS: &str = include_str!("../builtins/ids.rs");

/// Groups of constants that snapshots contain: modules of `flat-js-bytecode`, and what comes before the first `_` in other names.
/// Within each of them, new ones have to come last, or snapshots from before will be refused.
const NUMBERED: [&str; 21] = [
    "op", "fn_type", "var_type", "set_flag", "literal_kind", "resolve_type", "eval_flag", SYMBOLS, "SLOT", "ENV", "CLS", "FB", "GEN", "PROMISE",
    "INVOKE", "DEFERRED", "MOD", "AWAIT", "ARRAY", "YS", "TP",
];
const SYMBOLS: &str = "SYM";
const NUMBERED_IN: [&str; 3] = [include_str!("../../../flat-js-bytecode/src/lib.rs"), include_str!("../heap.rs"), include_str!("../vm/mod.rs")];

/// The value of a constant such as `16`, `0x10` or `1 << 4`
fn parse_value(text: &str) -> Option<u32> {
    if let Some((a, b)) = text.split_once(" << ") {
        return parse_value(a)?.checked_shl(parse_value(b)?);
    }
    match text.strip_prefix("0x") {
        Some(digits) => u32::from_str_radix(digits, 16).ok(),
        None => text.parse().ok(),
    }
}

/// The names and values of the constants in a source text, each with the module around it
fn constants(text: &str) -> impl Iterator<Item = (Option<&str>, &str, u32)> {
    let mut module = None;
    text.lines().filter_map(move |line| {
        if let Some(name) = line.strip_prefix("pub mod ") {
            module = name.strip_suffix(" {");
        } else if line == "}" {
            module = None;
        }
        let (visibility, rest) = line.split_once("const ")?;
        if !matches!(visibility.trim(), "" | "pub" | "pub(crate)") {
            return None;
        }
        let (name, value) = rest.split_once(": ")?.1.split_once(" = ").map(|(_, value)| (rest.split_once(": "), value))?;
        Some((module, name?.0, parse_value(value.split_once(';')?.0)?))
    })
}

pub fn hash_text(text: &str) -> u64 {
    text.bytes().fold(text.len() as u64, |hash, b| mix(hash, b as u64))
}

/// The numbers that mean something in snapshots: how many of each group there are, and a hash of the first ones
pub struct Numbers(Vec<Vec<(u32, &'static str)>>);

impl Numbers {
    pub fn new() -> Self {
        let mut groups: Vec<Vec<_>> = vec![Vec::new(); NUMBERED.len()];
        for (module, name, value) in NUMBERED_IN.into_iter().flat_map(constants) {
            let group = module.unwrap_or_else(|| name.split('_').next().unwrap_or(name));
            if let Some(i) = NUMBERED.iter().position(|known| *known == group) {
                groups[i].push((value, name));
            }
        }
        groups.iter_mut().for_each(|group| group.sort_unstable());
        Numbers(groups)
    }

    pub fn save(&self, w: &mut Writer) {
        for group in &self.0 {
            group.len().save(w);
            w.number(Self::hash(group) & u64::from(u32::MAX));
        }
    }

    /// Returns the last well-known symbol of the snapshot, unless it uses numbers with another meaning.
    pub fn load(&self, r: &mut Reader) -> Res<u32> {
        let mut last_symbol = 0;
        for (group, name) in self.0.iter().zip(NUMBERED) {
            let count = usize::load(r)?;
            let hash = r.number()?;
            if group.get(..count).is_none_or(|first| Self::hash(first) & u64::from(u32::MAX) != hash) {
                return Err(format!("The snapshot was made by another version of the VM: the numbers of `{name}` changed"));
            }
            if name == SYMBOLS {
                last_symbol = count as u32 - 1;
            }
        }
        Ok(last_symbol)
    }

    fn hash(group: &[(u32, &str)]) -> u64 {
        group.iter().fold(0, |hash, (value, name)| mix(mix(hash, hash_text(name)), *value as u64))
    }
}

pub struct FunctionInfo {
    pub entry: usize,
    pub body: usize,
    /// The line of the scope that the function is made in
    pub scope: Option<usize>,
}

struct Table<'a> {
    /// The scope around it, and the names of its variables
    scopes: Vec<(Option<usize>, Vec<&'a str>)>,
    functions: HashMap<String, FunctionInfo>,
    names: HashMap<usize, String>,
}

impl<'a> Table<'a> {
    fn parse(text: &'a str) -> Self {
        let mut lines = text.lines();
        let line_number = |text: &str| text.parse::<usize>().ok();
        let mut paths: Vec<String> = Vec::new();
        let mut table = Table { scopes: Vec::new(), functions: HashMap::new(), names: HashMap::new() };
        for line in lines.by_ref().take_while(|line| !line.is_empty()) {
            let mut parts = line.split('\t');
            table.scopes.push((parts.next().and_then(line_number), parts.collect()));
        }
        let rows: Vec<Vec<&str>> = lines.map(|line| line.split('\t').collect()).collect();
        // A function can come before the one around it
        for row in &rows {
            let mut path = Vec::new();
            let mut at = Some(row);
            while let Some(&[_, _, parent, _, label]) = at.map(|r| &r[..]) {
                path.push(label);
                at = line_number(parent).and_then(|i| rows.get(i));
            }
            path.reverse();
            paths.push(path.join("/"));
        }
        for (row, path) in rows.iter().zip(paths) {
            let &[entry, body, _, scope, _] = &row[..] else { continue };
            let (Some(entry), Some(body)) = (line_number(entry), line_number(body)) else { continue };
            table.names.insert(entry, path.clone());
            table.functions.insert(path, FunctionInfo { entry, body, scope: line_number(scope) });
        }
        table
    }
}

pub struct BuiltinCode<'a> {
    texts: [&'a str; 2],
    /// Only read if something refers to them
    tables: [OnceCell<Table<'a>>; 2],
    natives: OnceCell<(HashMap<u16, &'static str>, HashMap<&'static str, u16>)>,
}

impl<'a> BuiltinCode<'a> {
    /// `kernel` describes the functions of the kernel, which belongs to the host.
    pub fn new(kernel: &'a str) -> Self {
        BuiltinCode { texts: [BUILTIN_FUNCTIONS, kernel], tables: Default::default(), natives: OnceCell::new() }
    }

    fn table(&self, program: usize) -> &Table<'a> {
        self.tables[program - 1].get_or_init(|| Table::parse(self.texts[program - 1]))
    }

    pub fn function_name(&self, program: usize, entry: usize) -> Option<&str> {
        self.table(program).names.get(&entry).map(|name| &name[..])
    }

    pub fn function(&self, program: usize, name: &str) -> Option<&FunctionInfo> {
        self.table(program).functions.get(name)
    }

    pub fn scope(&self, program: usize, scope: usize) -> Option<(Option<usize>, &[&'a str])> {
        self.table(program).scopes.get(scope).map(|(parent, names)| (*parent, &names[..]))
    }

    fn natives(&self) -> &(HashMap<u16, &'static str>, HashMap<&'static str, u16>) {
        self.natives.get_or_init(|| {
            let list = || constants(NATIVE_IDS).filter_map(|(_, name, id)| Some((name.strip_prefix("B_")?, id as u16)));
            (list().map(|(name, id)| (id, name)).collect(), list().collect())
        })
    }

    pub fn native_name(&self, id: u16) -> Option<&'static str> {
        self.natives().0.get(&id).copied()
    }

    pub fn native_id(&self, name: &str) -> Option<u16> {
        self.natives().1.get(name).copied()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::heap::LAST_WELL_KNOWN_SYMBOL;

    #[test]
    fn code_has_unique_names() {
        let code = BuiltinCode::new("");
        let (by_id, by_name) = code.natives();
        assert_eq!(by_id.len(), by_name.len());
        assert_eq!(by_id.len(), NATIVE_IDS.lines().filter(|line| line.starts_with("pub const B_")).count());
        let table = code.table(1);
        assert_eq!(table.functions.len(), table.names.len());
        assert_eq!(table.names.len(), BUILTIN_FUNCTIONS.lines().skip_while(|line| !line.is_empty()).count() - 1);
        let numbers = Numbers::new();
        assert!(numbers.0.iter().all(|group| !group.is_empty()));
        assert!(numbers.0[0].len() > 100 && numbers.0[7].last() == Some(&(LAST_WELL_KNOWN_SYMBOL, "SYM_MATCH_ALL")));
    }
}
