//! Shared layouts of ordinary objects with default string data properties.
//! A site caches positions, including absence on the current object. It always
//! reads the current value and follows the current prototype on a miss.

use super::*;
use crate::portable::codec::{Portable, Reader, Res, Writer};
use std::ops::{Deref, DerefMut};
use std::rc::Rc;

const MAX_KEYS: usize = 16;
const EDGES: usize = 1024;
const SITES: usize = 512;
const ABSENT: u8 = u8::MAX;

struct Shape {
    id: u32,
    parent: u32,
    keys: Box<[StrRef]>,
}

/// A checked list of distinct fields for an ordinary constructor. Its
/// lifetime in the entry cache ends at the next full collection.
pub(crate) struct FieldLayout(Rc<Shape>);

impl FieldLayout {
    pub(crate) const MAX: usize = MAX_KEYS;

    pub(crate) fn keys(&self) -> &[StrRef] { &self.0.keys }

    pub(crate) fn bind(&self, values: Vec<JsValue>) -> ObjectProps {
        assert_eq!(self.0.keys.len(), values.len());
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
        let next = Rc::new(Shape { id: self.next, parent, keys: list.into_boxed_slice() });
        *edge = Some(next.clone());
        Some(next)
    }

    #[inline]
    fn position(&mut self, shape: &Shape, name: StrRef, site: usize) -> Option<usize> {
        let entry = &mut self.sites[site % SITES];
        let slot = entry.cached(shape.id, name).unwrap_or_else(|| {
            let slot = shape.keys.iter().position(|&k| k == name).map_or(ABSENT, |i| i as u8);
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
        values: Vec<JsValue>,
        view: OnceCell<Box<PropList>>,
    },
}

impl From<PropList> for ObjectProps {
    fn from(props: PropList) -> Self { Self(Storage::Dictionary(props)) }
}

impl ObjectProps {
    fn expand(shape: &Shape, values: &[JsValue]) -> PropList {
        shape.keys.iter().zip(values).map(|(&k, &v)| (PropKey::Str(k), PropDesc::data(v))).collect()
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

    /// None means the site needs a fresh lookup. Some(None) means the site
    /// already recorded ABSENT, a slot outside the range of any shared layout.
    #[inline(always)]
    pub(crate) fn cached_value(&self, table: &Shapes, site: usize, name: StrRef) -> Option<Option<JsValue>> {
        let Storage::Shared { shape, values, .. } = &self.0 else { return None };
        let slot = table.sites[site % SITES].cached(shape.id, name)?;
        Some(values.get(slot as usize).copied())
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
                let i = shape.keys.iter().position(|&k| k == name)?;
                Some(PropKind::Data { value: values[i], writable: true })
            }
        }
    }

    #[inline]
    pub(crate) fn read(&self, name: StrRef, table: &mut Shapes, site: usize, hint: &mut u32) -> Option<PropKind> {
        match &self.0 {
            Storage::Dictionary(p) => Some(p.get_hinted(name, hint)?.kind),
            Storage::Shared { shape, values, .. } => {
                let i = table.position(shape, name, site)?;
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
                let i = table.position(shape, name, site)?;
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
                    let mut values = Vec::with_capacity(4);
                    values.push(val);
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
                if let Some(i) = shape.keys.iter().position(|&k| k == name) {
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
