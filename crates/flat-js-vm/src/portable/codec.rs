//! The primitives of the format, and macros that make both directions out of one list of fields.

use std::collections::{HashMap, VecDeque};

use super::boot::Reference;
use super::code::BuiltinCode;
use crate::heap::{PropDesc, PropKey, PropKind, PropList, StringPool, LAST_WELL_KNOWN_SYMBOL};
use crate::value::{GcRef, JsValue, StrRef};

pub type Res<T> = Result<T, String>;

pub fn damaged<T>() -> Res<T> {
    Err("The snapshot is damaged".to_string())
}

/// Programs from the start: none, those of `builtins-js`, and the kernel of the host. Others belong to scripts.
pub const FIRST_USER_PROGRAM: usize = 3;

/// Something that a snapshot contains. `load` reads what `save` wrote.
pub trait Portable: Sized {
    fn save(&self, w: &mut Writer);
    fn load(r: &mut Reader) -> Res<Self>;
}

/// The same for a type that means something special in one field, such as a number that differs between builds
pub trait Adapter<T> {
    fn save(value: &T, w: &mut Writer);
    fn load(r: &mut Reader) -> Res<T>;
}

macro_rules! save_field {
    ($w:ident, $f:ident) => { $crate::portable::codec::Portable::save($f, $w) };
    ($w:ident, $f:ident, $A:ty) => { <$A as $crate::portable::codec::Adapter<_>>::save($f, $w) };
}
macro_rules! load_field {
    ($r:ident) => { $crate::portable::codec::Portable::load($r)? };
    ($r:ident, $A:ty) => { <$A as $crate::portable::codec::Adapter<_>>::load($r)? };
}

/// All fields of a struct, in the order of the format. A field that is missing here does not compile.
macro_rules! portable_struct {
    ($($T:ident { $($f:ident $(: $A:ty)?),* $(,)? })*) => { $(
        impl $crate::portable::codec::Portable for $T {
            fn save(&self, w: &mut $crate::portable::codec::Writer) {
                let $T { $($f),* } = self;
                $( save_field!(w, $f $(, $A)?); )*
            }
            fn load(r: &mut $crate::portable::codec::Reader) -> $crate::portable::codec::Res<Self> {
                Ok($T { $($f: load_field!(r $(, $A)?)),* })
            }
        }
    )* };
}

/// All variants of an enum, with their numbers in the format
macro_rules! portable_enum {
    (@any $E:ident $V:ident) => { $E::$V };
    (@any $E:ident $V:ident ( $($t:ident),* )) => { $E::$V(..) };
    (@any $E:ident $V:ident { $($s:ident),* }) => { $E::$V { .. } };
    ($($E:ident { $($n:literal $V:ident $(( $($t:ident $(: $TA:ty)?),* ))? $({ $($s:ident $(: $SA:ty)?),* })?),* $(,)? })*) => { $(
        impl $crate::portable::codec::Portable for $E {
            fn save(&self, w: &mut $crate::portable::codec::Writer) {
                match self { $(
                    $E::$V $(( $($t),* ))? $({ $($s),* })? => {
                        w.byte($n);
                        $( $( save_field!(w, $t $(, $TA)?); )* )?
                        $( $( save_field!(w, $s $(, $SA)?); )* )?
                    }
                )* }
            }
            fn load(r: &mut $crate::portable::codec::Reader) -> $crate::portable::codec::Res<Self> {
                Ok(match r.byte()? {
                    $( $n => {
                        $( $( let $t = load_field!(r $(, $TA)?); )* )?
                        $( $( let $s = load_field!(r $(, $SA)?); )* )?
                        $E::$V $(( $($t),* ))? $({ $($s),* })?
                    } )*
                    _ => return $crate::portable::codec::damaged(),
                })
            }
        }
        impl $E {
            #[allow(dead_code)]
            pub(crate) fn tag(&self) -> u8 {
                match self { $( portable_enum!(@any $E $V $(( $($t),* ))? $({ $($s),* })?) => $n, )* }
            }
        }
    )* };
}

/// Some fields of a struct that exists already. The others have to be listed as well.
macro_rules! portable_fields {
    ($T:ident: $save:ident, $load:ident; saved { $($f:ident $(: $A:ty)?),* $(,)? } not_saved { $($(#[$m:meta])* $o:ident),* $(,)? }) => {
        impl $T {
            pub(crate) fn $save(&self, w: &mut $crate::portable::codec::Writer) {
                let $T { $($f,)* $($(#[$m])* $o: _,)* } = self;
                $( save_field!(w, $f $(, $A)?); )*
            }
            pub(crate) fn $load(&mut self, r: &mut $crate::portable::codec::Reader) -> $crate::portable::codec::Res<()> {
                $( self.$f = load_field!(r $(, $A)?); )*
                Ok(())
            }
        }
    };
}

pub(crate) use {load_field, portable_enum, portable_fields, portable_struct, save_field};

// --- Writing ---

/// What the number of an object stands for
#[derive(Clone, Copy)]
pub enum Known {
    New(GcRef),
    /// The number of a boot object
    Boot(u32),
}

pub struct Writer<'a> {
    pub out: Vec<u8>,
    pub strings: &'a StringPool,
    pub code: &'a BuiltinCode<'a>,
    pub reference: &'a Reference,
    /// The number of each boot object plus one, by slot
    pub boot_numbers: &'a [u32],
    /// The number of each object that was mentioned plus one, by slot
    object_numbers: Vec<u32>,
    boot_mentioned: HashMap<u32, u32>,
    pub objects: Vec<Known>,
    string_numbers: Vec<u32>,
    pub string_list: Vec<StrRef>,
    symbol_numbers: HashMap<u32, u32>,
    pub symbol_list: Vec<u32>,
    program_numbers: HashMap<usize, usize>,
    pub programs: Vec<usize>,
    /// Whether positions in the code of the built-ins and of the kernel are in here
    pub positions: [bool; 2],
    pub problem: Option<String>,
}

impl<'a> Writer<'a> {
    pub fn new(strings: &'a StringPool, code: &'a BuiltinCode<'a>, reference: &'a Reference, boot_numbers: &'a [u32]) -> Self {
        Writer {
            out: Vec::new(), strings, code, reference, boot_numbers,
            object_numbers: vec![0; boot_numbers.len()],
            boot_mentioned: HashMap::new(), objects: Vec::new(), string_numbers: Vec::new(), string_list: Vec::new(),
            symbol_numbers: HashMap::new(), symbol_list: Vec::new(), program_numbers: HashMap::new(), programs: Vec::new(),
            positions: [false; 2], problem: None,
        }
    }

    /// The snapshot cannot be made. Only the first reason counts.
    pub fn refuse(&mut self, reason: impl Into<String>) {
        self.problem.get_or_insert_with(|| reason.into());
    }

    pub fn byte(&mut self, b: u8) {
        self.out.push(b);
    }

    pub fn number(&mut self, n: u64) {
        put_number(&mut self.out, n);
    }

    pub fn bytes(&mut self, bytes: &[u8]) {
        self.number(bytes.len() as u64);
        self.out.extend_from_slice(bytes);
    }

    pub fn text(&mut self, text: &str) {
        self.bytes(text.as_bytes());
    }

    pub fn object(&mut self, r: GcRef) {
        let slot = r.0 as usize;
        let boot = self.boot_numbers.get(slot).copied().unwrap_or(0);
        let number = if boot > 0 {
            self.boot_object(boot - 1)
        } else {
            if self.object_numbers[slot] == 0 {
                self.objects.push(Known::New(r));
                self.object_numbers[slot] = self.objects.len() as u32;
            }
            self.object_numbers[slot] - 1
        };
        self.number(number as u64 + 1);
    }

    /// The number of a boot object in this snapshot. Those on the way to it come first.
    fn boot_object(&mut self, boot: u32) -> u32 {
        if let Some(&n) = self.boot_mentioned.get(&boot) {
            return n;
        }
        if let Some(parent) = self.reference.objects[boot as usize].parent {
            self.boot_object(parent);
        }
        self.objects.push(Known::Boot(boot));
        let n = self.objects.len() as u32 - 1;
        self.boot_mentioned.insert(boot, n);
        n
    }

    pub fn boot_number(&self, boot: u32) -> u32 {
        self.boot_mentioned[&boot]
    }

    pub fn string(&mut self, s: StrRef) {
        let at = s.0 as usize;
        if self.string_numbers.len() <= at {
            self.string_numbers.resize(at + 1, 0);
        }
        if self.string_numbers[at] == 0 {
            self.string_list.push(s);
            self.string_numbers[at] = self.string_list.len() as u32;
        }
        self.number(self.string_numbers[at] as u64);
    }

    pub fn symbol(&mut self, id: u32) {
        if id <= LAST_WELL_KNOWN_SYMBOL {
            return self.number(id as u64);
        }
        let list = &mut self.symbol_list;
        let n = *self.symbol_numbers.entry(id).or_insert_with(|| {
            list.push(id);
            LAST_WELL_KNOWN_SYMBOL + list.len() as u32
        });
        self.number(n as u64);
    }

    pub fn program(&mut self, id: usize) {
        let programs = &mut self.programs;
        let n = if id < FIRST_USER_PROGRAM { id } else {
            *self.program_numbers.entry(id).or_insert_with(|| {
                programs.push(id);
                FIRST_USER_PROGRAM + programs.len() - 1
            })
        };
        self.number(n as u64);
    }
}

pub fn put_number(out: &mut Vec<u8>, mut n: u64) {
    while n >= 0x80 {
        out.push(n as u8 | 0x80);
        n >>= 7;
    }
    out.push(n as u8);
}

// --- Reading ---

pub struct Reader<'a> {
    pub data: &'a [u8],
    pub at: usize,
    pub objects: Vec<GcRef>,
    pub strings: Vec<StrRef>,
    pub symbols: Vec<u32>,
    /// The symbols up to this one have the same number everywhere
    pub last_well_known: u32,
    pub programs: Vec<usize>,
    pub code: &'a BuiltinCode<'a>,
    pub pool: &'a mut StringPool,
    /// Functions of the built-ins, with the scope they captured and the one they expect
    pub captured: Vec<(GcRef, usize, usize, String)>,
}

impl<'a> Reader<'a> {
    pub fn new(data: &'a [u8], code: &'a BuiltinCode<'a>, pool: &'a mut StringPool) -> Self {
        Reader {
            data, at: 0, objects: Vec::new(), strings: Vec::new(), symbols: Vec::new(), last_well_known: 0,
            programs: Vec::new(), code, pool,
            captured: Vec::new(),
        }
    }

    pub fn byte(&mut self) -> Res<u8> {
        let b = *self.data.get(self.at).ok_or("The snapshot is damaged")?;
        self.at += 1;
        Ok(b)
    }

    pub fn number(&mut self) -> Res<u64> {
        let (mut n, mut shift) = (0u64, 0);
        loop {
            let b = self.byte()?;
            if shift > 63 {
                return damaged();
            }
            n |= u64::from(b & 0x7f) << shift;
            if b < 0x80 {
                return Ok(n);
            }
            shift += 7;
        }
    }

    /// The length of a list. Every item takes at least a byte, so a damaged length cannot ask for a lot of memory.
    pub fn length(&mut self) -> Res<usize> {
        let n = self.number()? as usize;
        if n > self.data.len() - self.at { damaged() } else { Ok(n) }
    }

    pub fn bytes(&mut self) -> Res<&'a [u8]> {
        let n = self.length()?;
        self.at += n;
        Ok(&self.data[self.at - n..self.at])
    }

    pub fn text(&mut self) -> Res<String> {
        String::from_utf8(self.bytes()?.to_vec()).or_else(|_| damaged())
    }

    fn numbered<T: Copy>(list: &[T], n: u64) -> Res<T> {
        list.get((n as usize).wrapping_sub(1)).copied().map_or_else(damaged, Ok)
    }

    pub fn object(&mut self) -> Res<GcRef> {
        let n = self.number()?;
        Self::numbered(&self.objects, n)
    }

    pub fn string(&mut self) -> Res<StrRef> {
        let n = self.number()?;
        Self::numbered(&self.strings, n)
    }

    pub fn symbol(&mut self) -> Res<u32> {
        let n = self.number()?;
        match n.checked_sub(u64::from(self.last_well_known)) {
            None | Some(0) => Ok(n as u32),
            Some(n) => Self::numbered(&self.symbols, n),
        }
    }

    pub fn program(&mut self) -> Res<usize> {
        let n = self.number()? as usize;
        if n < FIRST_USER_PROGRAM { Ok(n) } else { self.programs.get(n - FIRST_USER_PROGRAM).copied().map_or_else(damaged, Ok) }
    }
}

// --- Simple types ---

macro_rules! portable_numbers {
    ($($T:ty)*) => { $(
        impl Portable for $T {
            fn save(&self, w: &mut Writer) {
                w.number(*self as u64);
            }
            fn load(r: &mut Reader) -> Res<Self> {
                <$T>::try_from(r.number()?).or_else(|_| damaged())
            }
        }
    )* };
}
portable_numbers!(u16 u32 u64);

impl Portable for u8 {
    fn save(&self, w: &mut Writer) {
        w.byte(*self);
    }
    fn load(r: &mut Reader) -> Res<Self> {
        r.byte()
    }
}

/// `usize::MAX` often means none, so it is short, and the same for all sizes of a word.
impl Portable for usize {
    fn save(&self, w: &mut Writer) {
        w.number(self.wrapping_add(1) as u64);
    }
    fn load(r: &mut Reader) -> Res<Self> {
        let n = usize::try_from(r.number()?).or_else(|_| damaged())?;
        Ok(n.wrapping_sub(1))
    }
}

impl Portable for i32 {
    fn save(&self, w: &mut Writer) {
        w.number(((*self << 1) ^ (*self >> 31)) as u32 as u64);
    }
    fn load(r: &mut Reader) -> Res<Self> {
        let n = u32::load(r)?;
        Ok((n >> 1) as i32 ^ -((n & 1) as i32))
    }
}

impl Portable for bool {
    fn save(&self, w: &mut Writer) {
        w.byte(*self as u8);
    }
    fn load(r: &mut Reader) -> Res<Self> {
        match r.byte()? {
            0 => Ok(false),
            1 => Ok(true),
            _ => damaged(),
        }
    }
}

impl Portable for f64 {
    fn save(&self, w: &mut Writer) {
        w.out.extend_from_slice(&self.to_bits().to_le_bytes());
    }
    fn load(r: &mut Reader) -> Res<Self> {
        let Some(bytes) = r.data.get(r.at..r.at + 8).and_then(|b| b.try_into().ok()) else { return damaged() };
        r.at += 8;
        Ok(f64::from_bits(u64::from_le_bytes(bytes)))
    }
}

impl Portable for String {
    fn save(&self, w: &mut Writer) {
        w.text(self);
    }
    fn load(r: &mut Reader) -> Res<Self> {
        r.text()
    }
}

impl<T: Portable> Portable for Box<T> {
    fn save(&self, w: &mut Writer) {
        (**self).save(w);
    }
    fn load(r: &mut Reader) -> Res<Self> {
        Ok(Box::new(T::load(r)?))
    }
}

impl<T: Portable> Portable for Option<T> {
    fn save(&self, w: &mut Writer) {
        w.byte(self.is_some() as u8);
        if let Some(value) = self {
            value.save(w);
        }
    }
    fn load(r: &mut Reader) -> Res<Self> {
        Ok(if bool::load(r)? { Some(T::load(r)?) } else { None })
    }
}

fn save_all<'t, T: Portable + 't>(len: usize, items: impl Iterator<Item = &'t T>, w: &mut Writer) {
    w.number(len as u64);
    items.for_each(|item| item.save(w));
}

impl<T: Portable> Portable for Vec<T> {
    fn save(&self, w: &mut Writer) {
        save_all(self.len(), self.iter(), w);
    }
    fn load(r: &mut Reader) -> Res<Self> {
        let n = r.length()?;
        (0..n).map(|_| T::load(r)).collect()
    }
}

impl<T: Portable> Portable for VecDeque<T> {
    fn save(&self, w: &mut Writer) {
        save_all(self.len(), self.iter(), w);
    }
    fn load(r: &mut Reader) -> Res<Self> {
        Vec::load(r).map(VecDeque::from)
    }
}

impl<T: Portable, const N: usize> Portable for [T; N] {
    fn save(&self, w: &mut Writer) {
        self.iter().for_each(|item| item.save(w));
    }
    fn load(r: &mut Reader) -> Res<Self> {
        let items: Vec<T> = (0..N).map(|_| T::load(r)).collect::<Res<_>>()?;
        items.try_into().or_else(|_| damaged())
    }
}

macro_rules! portable_tuples {
    ($(($($T:ident $i:tt),*))*) => { $(
        impl<$($T: Portable),*> Portable for ($($T,)*) {
            fn save(&self, w: &mut Writer) {
                $( self.$i.save(w); )*
            }
            fn load(r: &mut Reader) -> Res<Self> {
                Ok(($($T::load(r)?,)*))
            }
        }
    )* };
}
portable_tuples!((A 0, B 1) (A 0, B 1, C 2) (A 0, B 1, C 2, D 3));

// --- Values ---

impl Portable for GcRef {
    fn save(&self, w: &mut Writer) {
        w.object(*self);
    }
    fn load(r: &mut Reader) -> Res<Self> {
        r.object()
    }
}

/// No string, as the name of a deleted variable
const NO_STRING: StrRef = StrRef(u32::MAX);

impl Portable for StrRef {
    fn save(&self, w: &mut Writer) {
        if *self == NO_STRING { w.number(0) } else { w.string(*self) }
    }
    fn load(r: &mut Reader) -> Res<Self> {
        if r.data.get(r.at) == Some(&0) {
            r.at += 1;
            return Ok(NO_STRING);
        }
        r.string()
    }
}

const VALUE_UNDEFINED: u8 = 0;
const VALUE_NULL: u8 = 1;
const VALUE_FALSE: u8 = 2;
const VALUE_TRUE: u8 = 3;
const VALUE_EMPTY: u8 = 4;
const VALUE_INT: u8 = 5;
const VALUE_DOUBLE: u8 = 6;
const VALUE_OBJECT: u8 = 7;
const VALUE_STRING: u8 = 8;
const VALUE_SYMBOL: u8 = 9;
const VALUE_BIGINT: u8 = 10;
const VALUE_HOST: u8 = 11;

impl Portable for JsValue {
    fn save(&self, w: &mut Writer) {
        let v = *self;
        if v.is_int32() {
            w.byte(VALUE_INT);
            v.as_i32_unchecked().save(w);
        } else if v.is_f64() {
            w.byte(VALUE_DOUBLE);
            v.as_f64_unchecked().save(w);
        } else if let Some(r) = v.as_gc_ref() {
            w.byte(if v.is_obj() { VALUE_OBJECT } else { VALUE_BIGINT });
            w.object(r);
        } else if let Some(s) = v.as_str() {
            w.byte(VALUE_STRING);
            w.string(s);
        } else if let Some(id) = v.as_sym() {
            w.byte(VALUE_SYMBOL);
            w.symbol(id);
        } else if v.is_host() {
            w.byte(VALUE_HOST);
            w.number(v.as_host_unchecked() as u64);
        } else {
            w.byte(match v {
                JsValue::NULL => VALUE_NULL,
                JsValue::FALSE => VALUE_FALSE,
                JsValue::TRUE => VALUE_TRUE,
                JsValue::EMPTY => VALUE_EMPTY,
                _ => VALUE_UNDEFINED,
            });
        }
    }

    fn load(r: &mut Reader) -> Res<Self> {
        Ok(match r.byte()? {
            VALUE_UNDEFINED => JsValue::UNDEFINED,
            VALUE_NULL => JsValue::NULL,
            VALUE_FALSE => JsValue::FALSE,
            VALUE_TRUE => JsValue::TRUE,
            VALUE_EMPTY => JsValue::EMPTY,
            VALUE_INT => JsValue::from_i32(i32::load(r)?),
            // Also makes sure that a damaged number is not taken for a reference
            VALUE_DOUBLE => JsValue::from_f64(f64::load(r)?),
            VALUE_OBJECT => JsValue::from_obj(r.object()?),
            VALUE_STRING => JsValue::from_str(r.string()?),
            VALUE_SYMBOL => JsValue::from_sym(r.symbol()?),
            VALUE_BIGINT => JsValue::from_bigint(r.object()?),
            VALUE_HOST => JsValue::from_host(r.number()? as u32),
            _ => return damaged(),
        })
    }
}

impl Portable for PropKey {
    fn save(&self, w: &mut Writer) {
        match *self {
            PropKey::Str(s) => {
                w.byte(0);
                w.string(s);
            }
            PropKey::Sym(id) => {
                w.byte(1);
                w.symbol(id);
            }
        }
    }
    fn load(r: &mut Reader) -> Res<Self> {
        Ok(match r.byte()? {
            0 => PropKey::Str(r.string()?),
            1 => PropKey::Sym(r.symbol()?),
            _ => return damaged(),
        })
    }
}

portable_enum! {
    PropKind { 0 Data { value, writable }, 1 Accessor { get, set } }
}
portable_struct! {
    PropDesc { kind, enumerable, configurable }
}

impl Portable for PropList {
    fn save(&self, w: &mut Writer) {
        w.number(self.len() as u64);
        for (key, desc) in self {
            key.save(w);
            desc.save(w);
        }
    }
    fn load(r: &mut Reader) -> Res<Self> {
        Ok(Vec::<(PropKey, PropDesc)>::load(r)?.into_iter().collect())
    }
}

/// The number of a program that code does not run in
pub struct Program;

impl Adapter<usize> for Program {
    fn save(value: &usize, w: &mut Writer) {
        w.program(*value);
    }
    fn load(r: &mut Reader) -> Res<usize> {
        r.program()
    }
}

/// The number of a program, next to a position in its code
pub struct Running;

impl Adapter<usize> for Running {
    fn save(value: &usize, w: &mut Writer) {
        if (1..FIRST_USER_PROGRAM).contains(value) {
            w.positions[value - 1] = true;
        }
        w.program(*value);
    }
    fn load(r: &mut Reader) -> Res<usize> {
        r.program()
    }
}

/// The number of a native function, which is written by name
pub struct Native;

impl Adapter<u16> for Native {
    fn save(value: &u16, w: &mut Writer) {
        match w.code.native_name(*value) {
            Some(name) => w.text(name),
            None => w.refuse(format!("The native function {value} has no name")),
        }
    }
    fn load(r: &mut Reader) -> Res<u16> {
        let name = r.text()?;
        r.code.native_id(&name).ok_or_else(|| format!("The snapshot needs the native function {name}, which this version does not have"))
    }
}
