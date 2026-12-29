//! Shared layouts of ordinary objects with default string data properties.
//! A site caches positions, including absence on the current object. It always
//! reads the current value and follows the current prototype on a miss.

use super::*;
use crate::portable::codec::{Portable, Reader, Res, Writer};
use std::ops::{Deref, DerefMut};
use std::rc::Rc;

const MAX_KEYS: usize = 64;
const EDGES: usize = 1024;
const SITES: usize = 512;
const ABSENT: u8 = u8::MAX;
const _: () = assert!(MAX_KEYS <= ABSENT as usize);

struct Shape {
    id: u32,
    parent: u32,
    keys: Box<[StrRef]>,
    positions: OnceCell<Box<[u8; MAX_KEYS * 2]>>,
}

impl Shape {
    // Cache only slot numbers. The immutable keys are traced by the
    // objects sharing this layout. At most half of the buckets are used.
    #[inline]
    fn position(&self, name: StrRef) -> Option<usize> {
        if self.keys.len() <= 16 {
            return self.keys.iter().position(|&k| k == name);
        }
        self.wide_position(name)
    }

    fn wide_position(&self, name: StrRef) -> Option<usize> {
        const N: usize = 2 * MAX_KEYS;
        let hash = |k: StrRef| (k.0 as usize).wrapping_mul(53) % N;
        let slots = self.positions.get_or_init(|| {
            let mut slots = Box::new([ABSENT; N]);
            for (i, &k) in self.keys.iter().enumerate() {
                let mut at = hash(k);
                while slots[at] != ABSENT { at = (at + 1) % N; }
                slots[at] = i as u8;
            }
            slots
        });
        let mut at = hash(name);
        while slots[at] != ABSENT {
            let i = slots[at] as usize;
            if self.keys[i] == name { return Some(i); }
            at = (at + 1) % N;
        }
        None
    }
}

/// A checked list of distinct fields for an ordinary constructor. Its
/// lifetime in the entry cache ends at the next full collection.
pub(crate) struct FieldLayout(Rc<Shape>);

impl FieldLayout {
    pub(crate) const MAX: usize = MAX_KEYS;

    pub(crate) fn keys(&self) -> &[StrRef] { &self.0.keys }

    pub(crate) fn bind(&self, values: impl ExactSizeIterator<Item = JsValue>) -> ObjectProps {
        assert_eq!(self.0.keys.len(), values.len());
        let values = Values::from_values(values);
        ObjectProps(Storage::Shared { shape: self.0.clone(), values, view: OnceCell::new() })
    }
}

#[derive(Clone, Copy, Default)]
struct Site {
    name: u32,
    ids: [u32; 4],
    slots: [u8; 4],
}

impl Site {
    #[inline(always)]
    fn cached(&self, id: u32, name: StrRef) -> Option<u8> {
        if self.name != name.0 { return None; }
        if self.ids[0] == id { return Some(self.slots[0]); }
        if self.ids[1] == id { return Some(self.slots[1]); }
        if self.ids[2] == id { return Some(self.slots[2]); }
        if self.ids[3] == id { return Some(self.slots[3]); }
        None
    }
}

#[derive(Default)]
pub(crate) struct Shapes {
    next: u32,
    edges: Vec<Option<Rc<Shape>>>,
    sites: Vec<Site>,
}

impl Shapes {
    pub(crate) fn layout(&mut self, names: &[StrRef]) -> Option<FieldLayout> {
        let mut shape = None;
        for &name in names {
            shape = Some(self.extend(shape.as_deref(), name)?);
        }
        Some(FieldLayout(shape?))
    }

    /// Before the string pool recycles a key, discard all untraced names.
    /// Objects keep their own layouts alive. Identifiers are never recycled.
    pub(super) fn sweep(&mut self) {
        self.edges.fill(None);
        self.sites.fill(Site::default());
    }

    #[inline]
    fn extend(&mut self, shape: Option<&Shape>, name: StrRef) -> Option<Rc<Shape>> {
        let (parent, keys) = shape.map_or((0, &[][..]), |s| (s.id, s.keys.as_ref()));
        if keys.len() >= MAX_KEYS { return None; }
        if self.edges.is_empty() {
            self.edges.resize(EDGES, None);
            self.sites.resize(SITES, Site::default());
        }
        let hash = parent.wrapping_mul(0x9e37_79b9) ^ name.0;
        let edge = &mut self.edges[hash as usize % EDGES];
        if let Some(next) = edge {
            if next.parent == parent && next.keys.last() == Some(&name) {
                return Some(next.clone());
            }
        }
        if keys.contains(&name) { return None; }
        self.next = self.next.checked_add(1)?;
        let mut list = Vec::with_capacity(keys.len() + 1);
        list.extend_from_slice(keys);
        list.push(name);
        let next = Rc::new(Shape {
            id: self.next,
            parent,
            keys: list.into_boxed_slice(),
            positions: OnceCell::new(),
        });
        *edge = Some(next.clone());
        Some(next)
    }

    #[inline]
    fn position(&mut self, shape: &Shape, name: StrRef, site: usize, hint: &mut u32) -> Option<usize> {
        let entry = &mut self.sites[site % SITES];
        let slot = entry.cached(shape.id, name).unwrap_or_else(|| {
            let slot = if shape.keys.get(*hint as usize) == Some(&name) {
                *hint as u8
            } else if let Some(i) = shape.position(name) {
                *hint = i as u32;
                i as u8
            } else {
                ABSENT
            };
            if entry.name == name.0 {
                entry.ids.copy_within(0..3, 1);
                entry.slots.copy_within(0..3, 1);
            } else {
                entry.ids = [0; 4];
            }
            entry.name = name.0;
            entry.ids[0] = shape.id;
            entry.slots[0] = slot;
            slot
        });
        (slot != ABSENT).then_some(slot as usize)
    }
}

/// Reflection and descriptor operations borrow a regular property list.
/// Normal loads, stores, marking and serialization need only keys and values.
pub struct ObjectProps(Storage);

enum Storage {
    Dictionary(PropList),
    Shared {
        shape: Rc<Shape>,
        values: Values,
        view: OnceCell<Box<PropList>>,
    },
}

// Small ordinary objects can use the space already reserved for larger
// heap variants. Keep overflow in a growable list for later additions.
const INLINE: usize = 4;

enum Values {
    Inline { len: u8, slots: [JsValue; INLINE] },
    Large(Vec<JsValue>),
}

impl Values {
    fn from_values(values: impl ExactSizeIterator<Item = JsValue>) -> Self {
        let len = values.len();
        if len > INLINE { return Self::Large(values.collect()); }
        let mut slots = [JsValue::UNDEFINED; INLINE];
        for (to, value) in slots.iter_mut().zip(values) { *to = value; }
        Self::Inline { len: len as u8, slots }
    }

    fn push(&mut self, value: JsValue) {
        match self {
            Self::Inline { len, slots } if (*len as usize) < INLINE => {
                slots[*len as usize] = value;
                *len += 1;
            }
            Self::Inline { slots, .. } => {
                let mut values = Vec::with_capacity(INLINE * 2);
                values.extend_from_slice(slots);
                values.push(value);
                *self = Self::Large(values);
            }
            Self::Large(values) => values.push(value),
        }
    }
}

impl Deref for Values {
    type Target = [JsValue];
    #[inline(always)]
    fn deref(&self) -> &[JsValue] {
        match self {
            Self::Inline { len, slots } => &slots[..*len as usize],
            Self::Large(values) => values,
        }
    }
}

impl DerefMut for Values {
    #[inline(always)]
    fn deref_mut(&mut self) -> &mut [JsValue] {
        match self {
            Self::Inline { len, slots } => &mut slots[..*len as usize],
            Self::Large(values) => values,
        }
    }
}

impl<'a> IntoIterator for &'a Values {
    type Item = &'a JsValue;
    type IntoIter = std::slice::Iter<'a, JsValue>;

    fn into_iter(self) -> Self::IntoIter { self.iter() }
}

impl From<PropList> for ObjectProps {
    fn from(props: PropList) -> Self { Self(Storage::Dictionary(props)) }
}

impl ObjectProps {
    fn expand(shape: &Shape, values: &[JsValue]) -> PropList {
        // Grow the index as on an ordinary dictionary. Starting the index
        // at the full layout size would double it on the next addition.
        let mut props = PropList::with_capacity(values.len());
        for (&name, &value) in shape.keys.iter().zip(values) {
            props.push((PropKey::Str(name), PropDesc::data(value)));
        }
        props
    }

    #[inline]
    pub fn len(&self) -> usize {
        match &self.0 {
            Storage::Dictionary(p) => p.len(),
            Storage::Shared { values, .. } => values.len(),
        }
    }

    pub fn is_empty(&self) -> bool { self.len() == 0 }

    pub(crate) fn shared_data(&self) -> Option<(&[StrRef], &[JsValue])> {
        match &self.0 {
            Storage::Dictionary(_) => None,
            Storage::Shared { shape, values, .. } => Some((&shape.keys, values)),
        }
    }

    /// None requests normal lookup. Some(None) confirms absence through
    /// a cached ABSENT slot or an empty dictionary.
    #[inline(always)]
    pub(crate) fn cached_value(&self, table: &Shapes, site: usize, name: StrRef, hint: u32) -> Option<Option<JsValue>> {
        match &self.0 {
            Storage::Shared { shape, values, .. } => {
                // Sites may collide, especially in large unrolled programs.
                // A name hint is valid only if this layout confirms the key.
                let slot = match table.sites[site % SITES].cached(shape.id, name) {
                    Some(slot) => slot,
                    None if shape.keys.get(hint as usize) == Some(&name) => hint as u8,
                    None => return None,
                };
                Some(values.get(slot as usize).copied())
            }
            // Prototypes with methods often have non-default descriptors.
            // A position is usable only if both its key and kind still match.
            Storage::Dictionary(p) => match p.at(hint as usize) {
                Some((key, PropDesc { kind: PropKind::Data { value, .. }, .. }))
                    if *key == PropKey::Str(name) => Some(Some(*value)),
                _ if p.is_empty() => Some(None),
                _ => None,
            },
        }
    }

    pub(crate) fn trace(&self, tracer: &mut Tracer) {
        match &self.0 {
            Storage::Dictionary(p) => tracer.props(p),
            Storage::Shared { shape, values, .. } => {
                for &name in &shape.keys { tracer.str(name); }
                tracer.vals(values);
            }
        }
    }

    #[inline]
    pub(crate) fn kind(&self, name: StrRef) -> Option<PropKind> {
        match &self.0 {
            Storage::Dictionary(p) => Some(p.get(PropKey::Str(name))?.kind),
            Storage::Shared { shape, values, .. } => {
                let i = shape.position(name)?;
                Some(PropKind::Data { value: values[i], writable: true })
            }
        }
    }

    #[inline]
    pub(crate) fn read(&self, name: StrRef, table: &mut Shapes, site: usize, hint: &mut u32) -> Option<PropKind> {
        match &self.0 {
            Storage::Dictionary(p) => Some(p.get_hinted(name, hint)?.kind),
            Storage::Shared { shape, values, .. } => {
                let i = table.position(shape, name, site, hint)?;
                Some(PropKind::Data { value: values[i], writable: true })
            }
        }
    }

    /// Returns None when there is no own property. Some(false) needs OrdinarySet.
    #[inline]
    pub(crate) fn write(&mut self, name: StrRef, val: JsValue, table: &mut Shapes, site: usize, hint: &mut u32) -> Option<bool> {
        match &mut self.0 {
            Storage::Dictionary(p) => match &mut p.get_hinted_mut(name, hint)?.kind {
                PropKind::Data { value, writable: true } => *value = val,
                _ => return Some(false),
            },
            Storage::Shared { shape, values, view } => {
                let i = table.position(shape, name, site, hint)?;
                values[i] = val;
                view.take();
            }
        }
        Some(true)
    }

    /// CreateDataProperty on a fresh literal, or a verified addition by OrdinarySet.
    pub(crate) fn define(&mut self, name: StrRef, val: JsValue, table: &mut Shapes) {
        match &mut self.0 {
            Storage::Dictionary(p) if p.is_empty() => {
                if let Some(shape) = table.extend(None, name) {
                    let values = Values::from_values(std::iter::once(val));
                    self.0 = Storage::Shared { shape, values, view: OnceCell::new() };
                    return;
                }
            }
            Storage::Shared { shape, values, view } => {
                if let Some(next) = table.extend(Some(shape), name) {
                    view.take();
                    *shape = next;
                    values.push(val);
                    return;
                }
                if let Some(i) = shape.position(name) {
                    view.take();
                    values[i] = val;
                    return;
                }
            }
            _ => {}
        }
        prop_list_define(self, PropKey::Str(name), PropDesc::data(val));
    }
}

impl Deref for ObjectProps {
    type Target = PropList;
    fn deref(&self) -> &PropList {
        match &self.0 {
            Storage::Dictionary(p) => p,
            Storage::Shared { shape, values, view } => view.get_or_init(|| Box::new(Self::expand(shape, values))),
        }
    }
}

impl DerefMut for ObjectProps {
    fn deref_mut(&mut self) -> &mut PropList {
        // Arbitrary descriptor changes, including delete, use dictionary mode.
        if let Storage::Shared { shape, values, view } = &mut self.0 {
            self.0 = Storage::Dictionary(view.take().map_or_else(|| Self::expand(shape, values), |v| *v));
        }
        let Storage::Dictionary(p) = &mut self.0 else { unreachable!() };
        p
    }
}

/// The portable format represents the ordered descriptors, independent of layout.
impl Portable for ObjectProps {
    fn save(&self, w: &mut Writer) {
        match &self.0 {
            Storage::Dictionary(p) => p.save(w),
            Storage::Shared { shape, values, .. } => {
                w.number(values.len() as u64);
                for (&k, &v) in shape.keys.iter().zip(values) {
                    PropKey::Str(k).save(w);
                    PropDesc::data(v).save(w);
                }
            }
        }
    }

    fn load(r: &mut Reader) -> Res<Self> { Ok(PropList::load(r)?.into()) }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cached_positions_follow_growth_and_descriptor_changes() {
        let mut table = Shapes::default();
        let mut props = ObjectProps::from(PropList::new());
        let site = 13;
        let mut hint = 0;
        // Force every wide-layout lookup to start in the same bucket.
        let name = |i: usize| StrRef((2 * MAX_KEYS * i) as u32);
        let key = name(1);
        for n in 0..MAX_KEYS {
            props.define(name(n), JsValue::from_i32(n as i32), &mut table);
            let found = props.read(key, &mut table, site, &mut hint);
            let value = (n > 0).then_some(JsValue::from_i32(1));
            assert_eq!(found.is_some(), value.is_some());
            assert_eq!(props.cached_value(&table, site, key, hint), Some(value));
            assert_eq!(props.shared_data().unwrap().1.len(), n + 1);
        }
        assert!(props.kind(name(MAX_KEYS)).is_none());
        assert!(matches!(props.kind(name(MAX_KEYS - 1)), Some(PropKind::Data { value, .. })
            if value == JsValue::from_i32(MAX_KEYS as i32 - 1)));
        assert_eq!(props.write(key, JsValue::TRUE, &mut table, site, &mut hint), Some(true));
        assert_eq!(props.cached_value(&table, site, key, hint), Some(Some(JsValue::TRUE)));
        props.define(StrRef(1000), JsValue::NULL, &mut table);
        assert!(props.shared_data().is_none());
        props.read(key, &mut table, site, &mut hint).unwrap();
        assert_eq!(props.cached_value(&table, site, key, hint), Some(Some(JsValue::TRUE)));
        let name = PropKey::Str(key);
        props.get_mut(name).unwrap().kind = PropKind::Accessor { get: None, set: None };
        assert_eq!(props.cached_value(&table, site, key, hint), None);
        prop_list_delete(&mut props, name);
        assert_eq!(props.cached_value(&table, site, key, hint), None);
        props.define(key, JsValue::FALSE, &mut table);
        assert_eq!(props.cached_value(&table, site, key, hint), None);
        props.read(key, &mut table, site, &mut hint).unwrap();
        assert_eq!(props.cached_value(&table, site, key, hint), Some(Some(JsValue::FALSE)));
    }

    #[test]
    fn share_keys_without_sharing_values_or_views() {
        let mut table = Shapes::default();
        let key = StrRef(123);
        let build = |table: &mut Shapes, value| {
            let mut props = ObjectProps::from(PropList::new());
            props.define(key, value, table);
            props
        };
        let mut a = build(&mut table, JsValue::TRUE);
        let mut b = build(&mut table, JsValue::FALSE);
        let (Storage::Shared { shape: x, .. }, Storage::Shared { shape: y, .. }) = (&a.0, &b.0) else { panic!() };
        assert!(Rc::ptr_eq(x, y));
        let mut hint = 0;
        let inspect = |p: &ObjectProps| match p.get(PropKey::Str(key)).unwrap().kind {
            PropKind::Data { value, .. } => value,
            _ => panic!(),
        };
        assert!(inspect(&a) == JsValue::TRUE);
        assert_eq!(a.write(key, JsValue::NULL, &mut table, 1, &mut hint), Some(true));
        assert!(inspect(&a) == JsValue::NULL && inspect(&b) == JsValue::FALSE);
        prop_list_delete(&mut b, PropKey::Str(key));
        assert!(matches!(b.0, Storage::Dictionary(_)));
        table.sweep();
        let mut c = build(&mut table, JsValue::TRUE);
        c.define(StrRef(321), JsValue::TRUE, &mut table);
        assert!(a.read(StrRef(321), &mut table, 1, &mut hint).is_none());
        assert!(c.read(StrRef(321), &mut table, 1, &mut hint).is_some());
        assert!(a.read(StrRef(321), &mut table, 1, &mut hint).is_none());
        for i in 0..MAX_KEYS { a.define(StrRef(i as u32), JsValue::NULL, &mut table); }
        assert!(matches!(a.0, Storage::Dictionary(_)));
        assert_eq!(a.len(), MAX_KEYS + 1);
    }
}
