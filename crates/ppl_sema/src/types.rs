//! Types as the checker sees them (section 3).
//!
//! Every type is interned once and named by a `TyId`, so comparing two
//! types is comparing two numbers. Unions are kept flat, sorted and without
//! repeats (section 3.4), so `int|(string|null)` and `null|string|int` are
//! the same `TyId`.

use std::collections::HashMap;

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug, PartialOrd, Ord)]
pub struct TyId(pub u32);

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug, PartialOrd, Ord)]
pub struct RecordId(pub u32);

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug, PartialOrd, Ord)]
pub struct EnumId(pub u32);

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug, PartialOrd, Ord)]
pub struct ClassId(pub u32);

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug, PartialOrd, Ord)]
pub struct IfaceId(pub u32);

/// Integer types; `int` is `I64` and `byte` is `U8` (section 3.1).
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug, PartialOrd, Ord)]
pub enum IntTy {
    I8,
    I16,
    I32,
    I64,
    U8,
    U16,
    U32,
    U64,
}

impl IntTy {
    pub fn signed(self) -> bool {
        matches!(self, IntTy::I8 | IntTy::I16 | IntTy::I32 | IntTy::I64)
    }

    pub fn bits(self) -> u32 {
        match self {
            IntTy::I8 | IntTy::U8 => 8,
            IntTy::I16 | IntTy::U16 => 16,
            IntTy::I32 | IntTy::U32 => 32,
            IntTy::I64 | IntTy::U64 => 64,
        }
    }

    pub fn min(self) -> i128 {
        if self.signed() {
            -(1i128 << (self.bits() - 1))
        } else {
            0
        }
    }

    pub fn max(self) -> i128 {
        if self.signed() {
            (1i128 << (self.bits() - 1)) - 1
        } else {
            (1i128 << self.bits()) - 1
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            IntTy::I8 => "int8",
            IntTy::I16 => "int16",
            IntTy::I32 => "int32",
            IntTy::I64 => "int",
            IntTy::U8 => "uint8",
            IntTy::U16 => "uint16",
            IntTy::U32 => "uint32",
            IntTy::U64 => "uint64",
        }
    }
}

/// The thread types of section 11, all held by the runtime behind a pointer.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug, PartialOrd, Ord)]
pub enum Handle {
    /// `thread<T>`: a running thread whose result is a `T` (section 11.1).
    Thread,
    /// `shared T`: data that several threads change, reached only inside
    /// `lock` (section 11.4).
    Shared,
    /// `atomic<T>` (section 11.6).
    Atomic,
    /// `channel<T>`, a resource (section 11.7).
    Channel,
}

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug, PartialOrd, Ord)]
pub enum FloatTy {
    F32,
    F64,
}

#[derive(Clone, PartialEq, Eq, Hash, Debug)]
pub enum Ty {
    /// The type of an expression that already has an error; it is accepted
    /// everywhere, so one mistake gives one message.
    Unknown,
    /// The type of `panic(…)`: no value is ever produced.
    Never,
    Void,
    Bool,
    Int(IntTy),
    Float(FloatTy),
    String,
    Bytes,
    Duration,
    Null,
    Undefined,
    /// `error`: any error record.
    Error,
    Record(RecordId),
    Enum(EnumId),
    /// `array<T>` (section 3.7).
    Array(TyId),
    /// `map<K, V>`
    Map(TyId, TyId),
    /// `set<T>`
    Set(TyId),
    /// `T[N]`, a fixed-size array stored inline (section 9.1).
    Fixed(TyId, u64),
    /// A class instance, held by reference (section 9.2).
    Class(ClassId),
    /// Any instance of a class that implements the interface (section 9.5).
    Iface(IfaceId),
    /// A function type: a named function interface or `fn(int): int`
    /// (section 10.5). Two are the same type when their parameter and
    /// return types are the same.
    /// Parameters, return type, and whether the last parameter is
    /// variadic: an `array<T>` that a call fills with single values and
    /// `...` spreads (section 10.5).
    Func(Vec<TyId>, TyId, bool),
    /// A type parameter in a generic function's signature, used only to
    /// work out the type arguments of a call (section 10.6). Checked code
    /// never holds one: each use of a generic function is checked with
    /// its type parameters replaced.
    Param(String),
    /// A generic class or interface whose type arguments mention a type
    /// parameter, as in `box<T>` in a generic function's signature. Like
    /// `Param`, it is used only to work out type arguments; checked code
    /// holds the concrete class or interface instead.
    Inst {
        name: String,
        iface: bool,
        generic: usize,
        args: Vec<TyId>,
    },
    /// Two or more members, flat, sorted and without repeats.
    Union(Vec<TyId>),
    /// `type<T>`: a class, record or enum named as a value, as in
    /// `json.decode(text, user)` (section 3.9). It holds nothing at run
    /// time; the type is all it carries.
    TypeOf(TyId),
    /// `thread<T>`, `shared T`, `atomic<T>` or `channel<T>` (section 11).
    Handle(Handle, TyId),
    /// `cstring`: a C `char *` (section 15.6). Not counted or freed; only
    /// `extern c` blocks and `unsafe` modules see one.
    CStr,
    /// `cpointer`: a C `void *` (section 15.6).
    CPtr,
}

pub struct Types {
    list: Vec<Ty>,
    map: HashMap<Ty, TyId>,
    record_names: Vec<String>,
    record_is_error: Vec<bool>,
    enum_names: Vec<String>,
    class_names: Vec<String>,
    class_parent: Vec<Option<ClassId>>,
    class_ifaces: Vec<Vec<IfaceId>>,
    class_resource: Vec<bool>,
    iface_resource: Vec<bool>,
    iface_names: Vec<String>,
}

macro_rules! fixed_ids {
    ($($name:ident = $n:expr => $ty:expr;)*) => {
        impl Types {
            $(pub const $name: TyId = TyId($n);)*
            fn fixed_list() -> Vec<Ty> {
                vec![$($ty),*]
            }
        }
    };
}

fixed_ids! {
    UNKNOWN = 0 => Ty::Unknown;
    NEVER = 1 => Ty::Never;
    VOID = 2 => Ty::Void;
    BOOL = 3 => Ty::Bool;
    INT = 4 => Ty::Int(IntTy::I64);
    FLOAT = 5 => Ty::Float(FloatTy::F64);
    STRING = 6 => Ty::String;
    BYTES = 7 => Ty::Bytes;
    DURATION = 8 => Ty::Duration;
    NULL = 9 => Ty::Null;
    UNDEFINED = 10 => Ty::Undefined;
    ERROR = 11 => Ty::Error;
    CSTRING = 12 => Ty::CStr;
    CPOINTER = 13 => Ty::CPtr;
}

impl Default for Types {
    fn default() -> Self {
        Self::new()
    }
}

impl Types {
    pub fn new() -> Types {
        let mut t = Types {
            list: vec![],
            map: HashMap::new(),
            record_names: vec![],
            record_is_error: vec![],
            enum_names: vec![],
            class_names: vec![],
            class_parent: vec![],
            class_ifaces: vec![],
            class_resource: vec![],
            iface_resource: vec![],
            iface_names: vec![],
        };
        for ty in Self::fixed_list() {
            t.intern(ty);
        }
        t
    }

    fn intern(&mut self, ty: Ty) -> TyId {
        if let Some(&id) = self.map.get(&ty) {
            return id;
        }
        let id = TyId(self.list.len() as u32);
        self.list.push(ty.clone());
        self.map.insert(ty, id);
        id
    }

    /// How many types there are; ids run from 0 to `len() - 1`.
    pub fn len(&self) -> usize {
        self.list.len()
    }

    pub fn is_empty(&self) -> bool {
        self.list.is_empty()
    }

    pub fn get(&self, id: TyId) -> &Ty {
        &self.list[id.0 as usize]
    }

    pub fn int(&mut self, i: IntTy) -> TyId {
        self.intern(Ty::Int(i))
    }

    pub fn float(&mut self, f: FloatTy) -> TyId {
        self.intern(Ty::Float(f))
    }

    pub fn add_record(&mut self, name: &str, is_error: bool) -> (RecordId, TyId) {
        let id = RecordId(self.record_names.len() as u32);
        self.record_names.push(name.to_string());
        self.record_is_error.push(is_error);
        (id, self.intern(Ty::Record(id)))
    }

    pub fn add_enum(&mut self, name: &str) -> (EnumId, TyId) {
        let id = EnumId(self.enum_names.len() as u32);
        self.enum_names.push(name.to_string());
        (id, self.intern(Ty::Enum(id)))
    }

    pub fn add_class(&mut self, name: &str) -> (ClassId, TyId) {
        let id = ClassId(self.class_names.len() as u32);
        self.class_names.push(name.to_string());
        self.class_parent.push(None);
        self.class_ifaces.push(vec![]);
        self.class_resource.push(false);
        (id, self.intern(Ty::Class(id)))
    }

    pub fn add_iface(&mut self, name: &str) -> (IfaceId, TyId) {
        let id = IfaceId(self.iface_names.len() as u32);
        self.iface_names.push(name.to_string());
        self.iface_resource.push(false);
        (id, self.intern(Ty::Iface(id)))
    }

    pub fn set_class_parent(&mut self, c: ClassId, parent: Option<ClassId>) {
        self.class_parent[c.0 as usize] = parent;
    }

    /// Marks a class as a resource (section 9.6).
    pub fn set_class_resource(&mut self, c: ClassId) {
        self.class_resource[c.0 as usize] = true;
    }

    pub fn is_resource_class(&self, c: ClassId) -> bool {
        self.class_resource[c.0 as usize]
    }

    /// Marks an interface that resources implement: a value of it is a
    /// resource, with one owner, closed through its own class.
    pub fn set_iface_resource(&mut self, i: IfaceId) {
        self.iface_resource[i.0 as usize] = true;
    }

    pub fn is_resource_iface(&self, i: IfaceId) -> bool {
        self.iface_resource[i.0 as usize]
    }

    /// Whether a value of `t` may be a resource: a resource, or a union
    /// with one among its members. Such a value has one owner.
    pub fn holds_resource(&self, t: TyId) -> bool {
        match self.get(t) {
            Ty::Class(c) => self.is_resource_class(*c),
            Ty::Iface(i) => self.is_resource_iface(*i),
            Ty::Handle(Handle::Channel, _) => true,
            Ty::Union(ms) => ms.iter().any(|&m| self.holds_resource(m)),
            _ => false,
        }
    }

    /// Whether `t` is a resource by itself: not a union with one in it, and
    /// not a channel.
    pub fn is_resource(&self, t: TyId) -> bool {
        matches!(self.get(t), Ty::Class(_) | Ty::Iface(_)) && self.holds_resource(t)
    }

    /// The resources a value of `t` may be, each with its class, or `None`
    /// for a resource interface, whose class is known only when it runs.
    pub fn resource_members(&self, t: TyId) -> Vec<(TyId, Option<ClassId>)> {
        let ms = if self.is_union(t) {
            self.members(t)
        } else {
            vec![t]
        };
        ms.into_iter()
            .filter_map(|m| match self.get(m) {
                Ty::Class(c) if self.is_resource_class(*c) => Some((m, Some(*c))),
                Ty::Iface(i) if self.is_resource_iface(*i) => Some((m, None)),
                _ => None,
            })
            .collect()
    }

    /// Whether `t` holds a resource inside a collection or a function
    /// type, which is not supported yet.
    pub fn resource_inside(&self, t: TyId) -> bool {
        match self.get(t) {
            Ty::Array(e) | Ty::Set(e) | Ty::Fixed(e, _) => {
                self.holds_resource(*e) || self.resource_inside(*e)
            }
            Ty::Map(k, v) => [*k, *v]
                .iter()
                .any(|&x| self.holds_resource(x) || self.resource_inside(x)),
            Ty::Func(ps, r, _) => ps
                .iter()
                .chain(std::iter::once(r))
                .any(|&x| self.resource_inside(x)),
            Ty::Union(ms) => ms.iter().any(|&m| self.resource_inside(m)),
            _ => false,
        }
    }

    pub fn set_class_ifaces(&mut self, c: ClassId, ifaces: Vec<IfaceId>) {
        self.class_ifaces[c.0 as usize] = ifaces;
    }

    pub fn class_ty(&mut self, c: ClassId) -> TyId {
        self.intern(Ty::Class(c))
    }

    pub fn iface_ty(&mut self, i: IfaceId) -> TyId {
        self.intern(Ty::Iface(i))
    }

    pub fn class_parent(&self, c: ClassId) -> Option<ClassId> {
        self.class_parent[c.0 as usize]
    }

    pub fn class_name(&self, c: ClassId) -> &str {
        &self.class_names[c.0 as usize]
    }

    pub fn iface_name(&self, i: IfaceId) -> &str {
        &self.iface_names[i.0 as usize]
    }

    /// Whether `a` is `b` or extends it, directly or not.
    pub fn is_subclass(&self, a: ClassId, b: ClassId) -> bool {
        let mut k = Some(a);
        let mut steps = 0;
        while let Some(c) = k {
            if c == b {
                return true;
            }
            steps += 1;
            if steps > self.class_names.len() {
                return false;
            }
            k = self.class_parent[c.0 as usize];
        }
        false
    }

    /// Whether class `c` or one of its parents implements `i`.
    pub fn implements(&self, c: ClassId, i: IfaceId) -> bool {
        let mut k = Some(c);
        let mut steps = 0;
        while let Some(x) = k {
            if self.class_ifaces[x.0 as usize].contains(&i) {
                return true;
            }
            steps += 1;
            if steps > self.class_names.len() {
                return false;
            }
            k = self.class_parent[x.0 as usize];
        }
        false
    }

    /// A class or interface type: a reference to an object.
    pub fn is_object(&self, t: TyId) -> bool {
        matches!(self.get(t), Ty::Class(_) | Ty::Iface(_))
    }

    /// Whether an object of type `m` is always also an `n`: a subclass, or
    /// a class that implements the interface `n`.
    pub fn object_fits(&self, m: TyId, n: TyId) -> bool {
        match (self.get(m), self.get(n)) {
            (Ty::Class(a), Ty::Class(b)) => self.is_subclass(*a, *b),
            (Ty::Class(a), Ty::Iface(i)) => self.implements(*a, *i),
            (Ty::Iface(a), Ty::Iface(b)) => a == b,
            _ => false,
        }
    }

    pub fn array(&mut self, elem: TyId) -> TyId {
        self.intern(Ty::Array(elem))
    }

    pub fn map(&mut self, k: TyId, v: TyId) -> TyId {
        self.intern(Ty::Map(k, v))
    }

    pub fn set(&mut self, elem: TyId) -> TyId {
        self.intern(Ty::Set(elem))
    }

    pub fn func(&mut self, params: Vec<TyId>, ret: TyId) -> TyId {
        self.intern(Ty::Func(params, ret, false))
    }

    /// A function type whose last parameter may be variadic.
    pub fn vfunc(&mut self, params: Vec<TyId>, ret: TyId, variadic: bool) -> TyId {
        let v = variadic && !params.is_empty();
        self.intern(Ty::Func(params, ret, v))
    }

    pub fn param(&mut self, name: &str) -> TyId {
        self.intern(Ty::Param(name.to_string()))
    }

    pub fn inst(&mut self, name: &str, iface: bool, generic: usize, args: Vec<TyId>) -> TyId {
        self.intern(Ty::Inst {
            name: name.to_string(),
            iface,
            generic,
            args,
        })
    }

    /// `t` with each type parameter replaced by its binding; an unbound
    /// one becomes `unknown`.
    pub fn subst(&mut self, t: TyId, bind: &HashMap<String, TyId>) -> TyId {
        match self.get(t).clone() {
            Ty::Param(n) => bind.get(&n).copied().unwrap_or(Types::UNKNOWN),
            Ty::Array(e) => {
                let e = self.subst(e, bind);
                self.array(e)
            }
            Ty::Set(e) => {
                let e = self.subst(e, bind);
                self.set(e)
            }
            Ty::Fixed(e, n) => {
                let e = self.subst(e, bind);
                self.fixed(e, n)
            }
            Ty::Map(k, v) => {
                let k = self.subst(k, bind);
                let v = self.subst(v, bind);
                self.map(k, v)
            }
            Ty::Func(ps, r, v) => {
                let ps = ps.iter().map(|&p| self.subst(p, bind)).collect();
                let r = self.subst(r, bind);
                self.vfunc(ps, r, v)
            }
            Ty::TypeOf(x) => {
                let x = self.subst(x, bind);
                self.intern(Ty::TypeOf(x))
            }
            Ty::Handle(h, x) => {
                let x = self.subst(x, bind);
                self.handle(h, x)
            }
            Ty::Union(ms) => {
                let ms: Vec<TyId> = ms.iter().map(|&m| self.subst(m, bind)).collect();
                self.union(&ms)
            }
            Ty::Inst {
                name,
                iface,
                generic,
                args,
            } => {
                let args = args.iter().map(|&a| self.subst(a, bind)).collect();
                self.inst(&name, iface, generic, args)
            }
            _ => t,
        }
    }

    /// Whether `t` mentions a pattern use of a generic class or interface.
    pub fn has_inst(&self, t: TyId) -> bool {
        match self.get(t) {
            Ty::Inst { .. } => true,
            Ty::Array(e) | Ty::Set(e) | Ty::Fixed(e, _) => self.has_inst(*e),
            Ty::Map(k, v) => self.has_inst(*k) || self.has_inst(*v),
            Ty::Func(ps, r, _) => ps.iter().any(|&p| self.has_inst(p)) || self.has_inst(*r),
            Ty::TypeOf(x) | Ty::Handle(_, x) => self.has_inst(*x),
            Ty::Union(ms) => ms.iter().any(|&m| self.has_inst(m)),
            _ => false,
        }
    }

    /// Whether `t` mentions a type parameter.
    pub fn has_param(&self, t: TyId) -> bool {
        match self.get(t) {
            Ty::Param(_) => true,
            Ty::Array(e) | Ty::Set(e) | Ty::Fixed(e, _) => self.has_param(*e),
            Ty::Map(k, v) => self.has_param(*k) || self.has_param(*v),
            Ty::Func(ps, r, _) => ps.iter().any(|&p| self.has_param(p)) || self.has_param(*r),
            Ty::TypeOf(x) | Ty::Handle(_, x) => self.has_param(*x),
            Ty::Union(ms) => ms.iter().any(|&m| self.has_param(m)),
            Ty::Inst { .. } => true,
            _ => false,
        }
    }

    pub fn type_of(&mut self, t: TyId) -> TyId {
        self.intern(Ty::TypeOf(t))
    }

    pub fn handle(&mut self, h: Handle, t: TyId) -> TyId {
        self.intern(Ty::Handle(h, t))
    }

    /// The kind and inner type of a thread, shared, atomic or channel type.
    pub fn handle_of(&self, t: TyId) -> Option<(Handle, TyId)> {
        match self.get(t) {
            Ty::Handle(h, x) => Some((*h, *x)),
            _ => None,
        }
    }

    /// `thread<T>` or an array of them: a value that must be waited for
    /// (section 11.3).
    pub fn joins(&self, t: TyId) -> bool {
        match self.get(t) {
            Ty::Handle(Handle::Thread, _) => true,
            Ty::Array(e) => matches!(self.get(*e), Ty::Handle(Handle::Thread, _)),
            _ => false,
        }
    }

    pub fn fixed(&mut self, elem: TyId, n: u64) -> TyId {
        self.intern(Ty::Fixed(elem, n))
    }

    /// `array<T>`, `map<K, V>` or `set<T>`: the types copied on write.
    pub fn is_collection(&self, t: TyId) -> bool {
        matches!(self.get(t), Ty::Array(_) | Ty::Map(..) | Ty::Set(_))
    }

    /// Whether a value of `t` holds a collection somewhere, so copying it
    /// must share the collection's buffer.
    pub fn holds_collection(&self, t: TyId) -> bool {
        match self.get(t) {
            Ty::Array(_) | Ty::Map(..) | Ty::Set(_) => true,
            Ty::Union(ms) => ms.iter().any(|&m| self.holds_collection(m)),
            _ => false,
        }
    }

    pub fn record_ty(&mut self, r: RecordId) -> TyId {
        self.intern(Ty::Record(r))
    }

    pub fn enum_ty(&mut self, e: EnumId) -> TyId {
        self.intern(Ty::Enum(e))
    }

    /// Builds a union, flattening, sorting and dropping repeats. A specific
    /// error record next to `error` is absorbed by it. One member left is
    /// that member itself.
    pub fn union(&mut self, members: &[TyId]) -> TyId {
        let mut flat = vec![];
        for &m in members {
            match self.get(m) {
                Ty::Union(ms) => flat.extend(ms.iter().copied()),
                Ty::Unknown => return Types::UNKNOWN,
                Ty::Never => {}
                _ => flat.push(m),
            }
        }
        if flat.contains(&Types::ERROR) {
            flat.retain(|&m| !self.is_error_record(m));
        }
        flat.sort();
        flat.dedup();
        match flat.len() {
            0 => Types::NEVER,
            1 => flat[0],
            _ => self.intern(Ty::Union(flat)),
        }
    }

    pub fn members(&self, t: TyId) -> Vec<TyId> {
        match self.get(t) {
            Ty::Union(ms) => ms.clone(),
            Ty::Never => vec![],
            _ => vec![t],
        }
    }

    pub fn is_union(&self, t: TyId) -> bool {
        matches!(self.get(t), Ty::Union(_))
    }

    pub fn is_error_record(&self, t: TyId) -> bool {
        matches!(self.get(t), Ty::Record(r) if self.record_is_error[r.0 as usize])
    }

    /// `error` or an error record.
    pub fn is_error_member(&self, t: TyId) -> bool {
        t == Types::ERROR || self.is_error_record(t)
    }

    pub fn has_error(&self, t: TyId) -> bool {
        self.members(t).iter().any(|&m| self.is_error_member(m))
    }

    pub fn contains(&self, t: TyId, member: TyId) -> bool {
        self.members(t).contains(&member)
    }

    pub fn int_ty(&self, t: TyId) -> Option<IntTy> {
        match self.get(t) {
            Ty::Int(i) => Some(*i),
            _ => None,
        }
    }

    pub fn is_numeric(&self, t: TyId) -> bool {
        matches!(self.get(t), Ty::Int(_) | Ty::Float(_))
    }

    /// Primitives that `echo` and interpolation can print (sections 3.2, 6.5).
    pub fn is_printable(&self, t: TyId) -> bool {
        matches!(
            self.get(t),
            Ty::Bool | Ty::Int(_) | Ty::Float(_) | Ty::String | Ty::Bytes | Ty::Duration
        )
    }

    /// Lossless widening between two non-union types (section 3.11).
    pub fn widens(&self, from: TyId, to: TyId) -> bool {
        if from == to {
            return true;
        }
        match (self.get(from), self.get(to)) {
            (Ty::Int(a), Ty::Int(b)) => {
                if a.signed() == b.signed() {
                    a.bits() < b.bits()
                } else {
                    !a.signed() && b.signed() && a.bits() < b.bits()
                }
            }
            (Ty::Float(FloatTy::F32), Ty::Float(FloatTy::F64)) => true,
            _ => false,
        }
    }

    /// Whether a member `m` fits in a member `n` of the target.
    pub fn member_fits(&self, m: TyId, n: TyId) -> bool {
        m == n
            || (n == Types::ERROR && self.is_error_record(m))
            || self.widens(m, n)
            || self.object_fits(m, n)
    }

    /// Whether a value of type `from` may go where `to` is expected
    /// (sections 3.11 and 7.6).
    pub fn assignable(&self, from: TyId, to: TyId) -> bool {
        if from == to || from == Types::UNKNOWN || to == Types::UNKNOWN || from == Types::NEVER {
            return true;
        }
        let targets = self.members(to);
        self.members(from)
            .iter()
            .all(|&m| targets.iter().any(|&n| self.member_fits(m, n)))
    }

    /// The members of `t` that `test` covers: the type `x` has where
    /// `x is test` is true. An `error` member yields the error records
    /// that `test` names.
    pub fn intersect(&mut self, t: TyId, test: TyId) -> TyId {
        let tests = self.members(test);
        let mut out = vec![];
        for m in self.members(t) {
            if tests.iter().any(|&n| {
                self.member_fits(m, n)
                    && (m == n || self.is_error_record(m) || self.object_fits(m, n))
            }) {
                out.push(m);
            } else if m == Types::ERROR {
                out.extend(tests.iter().copied().filter(|&n| self.is_error_member(n)));
            } else if self.is_object(m) {
                // An object may hold a subclass, or a class that implements
                // an interface it does not name itself.
                let mi = matches!(self.get(m), Ty::Iface(_));
                out.extend(tests.iter().copied().filter(|&n| {
                    self.object_fits(n, m)
                        || (self.is_object(n) && (mi || matches!(self.get(n), Ty::Iface(_))))
                }));
            }
        }
        self.union(&out)
    }

    /// The members of `t` that `test` does not cover: the type `x` has where
    /// `x is test` is false. `error` stays when only some error records are
    /// tested, since others may remain.
    pub fn minus(&mut self, t: TyId, test: TyId) -> TyId {
        let tests = self.members(test);
        let out: Vec<TyId> = self
            .members(t)
            .into_iter()
            .filter(|&m| {
                !tests.iter().any(|&n| {
                    m == n
                        || (n == Types::ERROR && self.is_error_record(m))
                        || self.object_fits(m, n)
                })
            })
            .collect();
        self.union(&out)
    }

    /// `t` without its error members, the type of `try t` (section 8.3).
    pub fn without_errors(&mut self, t: TyId) -> TyId {
        let out: Vec<TyId> = self
            .members(t)
            .into_iter()
            .filter(|&m| !self.is_error_member(m))
            .collect();
        self.union(&out)
    }

    pub fn error_members(&mut self, t: TyId) -> TyId {
        let out: Vec<TyId> = self
            .members(t)
            .into_iter()
            .filter(|&m| self.is_error_member(m))
            .collect();
        self.union(&out)
    }

    /// For `??`: `T` when `t` is exactly `T|null` with `T` not a union.
    pub fn nullable_inner(&mut self, t: TyId) -> Option<TyId> {
        let ms = self.members(t);
        if ms.len() == 2 && ms.contains(&Types::NULL) {
            ms.into_iter().find(|&m| m != Types::NULL)
        } else {
            None
        }
    }

    /// The wider of two types when one widens to the other.
    pub fn common(&self, a: TyId, b: TyId) -> Option<TyId> {
        if a == Types::NEVER || a == Types::UNKNOWN {
            return Some(b);
        }
        if b == Types::NEVER || b == Types::UNKNOWN {
            return Some(a);
        }
        if self.assignable(a, b) {
            Some(b)
        } else if self.assignable(b, a) {
            Some(a)
        } else {
            None
        }
    }

    pub fn record_name(&self, r: RecordId) -> &str {
        &self.record_names[r.0 as usize]
    }

    pub fn enum_name(&self, e: EnumId) -> &str {
        &self.enum_names[e.0 as usize]
    }

    /// The type as PPL writes it, for messages.
    pub fn show(&self, t: TyId) -> String {
        match self.get(t) {
            Ty::Unknown => "<unknown>".into(),
            Ty::Never => "never".into(),
            Ty::Void => "void".into(),
            Ty::Bool => "bool".into(),
            Ty::Int(i) => i.name().into(),
            Ty::Float(FloatTy::F64) => "float".into(),
            Ty::Float(FloatTy::F32) => "float32".into(),
            Ty::String => "string".into(),
            Ty::Bytes => "bytes".into(),
            Ty::Duration => "duration".into(),
            Ty::Null => "null".into(),
            Ty::Undefined => "undefined".into(),
            Ty::Error => "error".into(),
            Ty::CStr => "cstring".into(),
            Ty::CPtr => "cpointer".into(),
            Ty::Record(r) => self.record_name(*r).into(),
            Ty::Enum(e) => self.enum_name(*e).into(),
            Ty::Class(c) => self.class_name(*c).into(),
            Ty::Iface(i) => self.iface_name(*i).into(),
            Ty::Array(e) => format!("array<{}>", self.show(*e)),
            Ty::Map(k, v) => format!("map<{}, {}>", self.show(*k), self.show(*v)),
            Ty::Set(e) => format!("set<{}>", self.show(*e)),
            Ty::Func(ps, r, v) => {
                let n = ps.len();
                let shown: Vec<String> = ps
                    .iter()
                    .enumerate()
                    .map(|(i, &p)| match self.get(p) {
                        Ty::Array(e) if *v && i + 1 == n => format!("{} ...", self.show(*e)),
                        _ => self.show(p),
                    })
                    .collect();
                format!("fn({}): {}", shown.join(", "), self.show(*r))
            }
            Ty::Param(n) => n.clone(),
            Ty::TypeOf(x) => format!("type<{}>", self.show(*x)),
            Ty::Handle(Handle::Thread, x) => format!("thread<{}>", self.show(*x)),
            Ty::Handle(Handle::Shared, x) => format!("shared {}", self.show(*x)),
            Ty::Handle(Handle::Atomic, x) => format!("atomic<{}>", self.show(*x)),
            Ty::Handle(Handle::Channel, x) => format!("channel<{}>", self.show(*x)),
            Ty::Inst { name, args, .. } => {
                let a: Vec<String> = args.iter().map(|&x| self.show(x)).collect();
                format!("{}<{}>", name, a.join(", "))
            }
            Ty::Fixed(e, n) => {
                let inner = self.show(*e);
                if self.is_union(*e) {
                    format!("({})[{}]", inner, n)
                } else {
                    format!("{}[{}]", inner, n)
                }
            }
            Ty::Union(ms) => {
                // Use the prefix shorthands where they say it exactly.
                let has = |x: TyId| ms.contains(&x);
                let rest: Vec<TyId> = ms
                    .iter()
                    .copied()
                    .filter(|&m| m != Types::NULL && m != Types::UNDEFINED && m != Types::ERROR)
                    .collect();
                let prefix = match (has(Types::NULL), has(Types::UNDEFINED), has(Types::ERROR)) {
                    (true, false, false) => "?",
                    (true, true, false) => "??",
                    (false, false, true) => "!",
                    (true, true, true) => "~",
                    (true, false, true) => "!?",
                    _ => "",
                };
                if !prefix.is_empty() && rest.len() == 1 {
                    return format!("{}{}", prefix, self.show(rest[0]));
                }
                ms.iter()
                    .map(|&m| self.show(m))
                    .collect::<Vec<_>>()
                    .join("|")
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unions_are_flat_and_sorted() {
        let mut t = Types::new();
        let a = t.union(&[Types::INT, Types::STRING]);
        let b = t.union(&[Types::NULL, a]);
        let c = t.union(&[Types::STRING, Types::NULL, Types::INT, Types::INT]);
        assert_eq!(b, c);
        assert_eq!(t.union(&[Types::INT]), Types::INT);
        let opt = t.union(&[Types::INT, Types::NULL]);
        assert_eq!(t.show(opt), "?int");
        let patch = t.union(&[Types::STRING, Types::NULL, Types::UNDEFINED]);
        assert_eq!(t.show(patch), "??string");
    }

    #[test]
    fn errors_absorb_error_records() {
        let mut t = Types::new();
        let (_, nf) = t.add_record("not_found", true);
        let u = t.union(&[Types::INT, nf, Types::ERROR]);
        assert_eq!(t.members(u), vec![Types::INT, Types::ERROR]);
        let precise = t.union(&[Types::INT, nf]);
        assert!(t.assignable(precise, u));
        assert!(!t.assignable(u, precise));
        assert_eq!(t.without_errors(precise), Types::INT);
    }

    #[test]
    fn narrowing() {
        let mut t = Types::new();
        let (_, nf) = t.add_record("not_found", true);
        let u = t.union(&[Types::INT, Types::NULL, Types::ERROR]);
        assert_eq!(t.intersect(u, Types::NULL), Types::NULL);
        let rest = t.minus(u, Types::NULL);
        assert_eq!(t.show(rest), "!int");
        // Testing for one error record keeps `error` in the false branch.
        assert_eq!(t.intersect(u, nf), nf);
        assert_eq!(t.minus(u, nf), u);
        assert_eq!(
            t.minus(u, Types::ERROR),
            t.union(&[Types::INT, Types::NULL])
        );
    }

    #[test]
    fn widening() {
        let mut t = Types::new();
        let i8 = t.int(IntTy::I8);
        let u8 = t.int(IntTy::U8);
        let u64 = t.int(IntTy::U64);
        assert!(t.widens(i8, Types::INT));
        assert!(t.widens(u8, Types::INT));
        assert!(!t.widens(u64, Types::INT));
        assert!(!t.widens(Types::INT, i8));
        assert!(!t.widens(Types::INT, Types::FLOAT));
        let opt = t.union(&[Types::INT, Types::NULL]);
        assert!(t.assignable(i8, opt));
    }
}
