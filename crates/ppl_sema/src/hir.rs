//! The checked program: every name resolved, every expression typed.
//!
//! This is what later stages read. Implicit conversions are explicit here as
//! `Coerce` nodes, string interpolation is a list of parts, and a call lists
//! its arguments in parameter order with the defaults filled in.

use crate::types::{ClassId, EnumId, IfaceId, RecordId, TyId, Types};
use ppl_syntax::ast::{BinaryOp, UnaryOp};
use ppl_syntax::span::Span;

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug, PartialOrd, Ord)]
pub struct FnId(pub u32);

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub struct ConstId(pub u32);

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug, PartialOrd, Ord)]
pub struct LocalId(pub u32);

pub struct Program {
    pub types: Types,
    /// The files `@embed` read, with their sizes in bytes, for
    /// `embed_max` (sections 13.1 and 15.5).
    pub embedded: Vec<(String, u64)>,
    /// The built-in error records `index_error` and `key_error` (section 7.8).
    pub index_error: RecordId,
    pub key_error: RecordId,
    /// The built-in enum `lockresult` (section 11.5).
    pub lockresult: EnumId,
    pub records: Vec<Record>,
    pub enums: Vec<Enum>,
    pub consts: Vec<Const>,
    pub fns: Vec<Function>,
    pub classes: Vec<Class>,
    pub ifaces: Vec<Iface>,
    /// The functions that set up static properties, run in this order
    /// before the start file's statements (section 13.2).
    pub static_inits: Vec<FnId>,
    /// The start file's top-level statements.
    pub main: Body,
    /// The start file.
    pub main_file: ppl_syntax::span::FileId,
    /// Built by `pplc test`: `main` runs the tests instead of the start
    /// file's statements (section 19.8).
    pub test_mode: bool,
    pub tests: Vec<TestCase>,
    /// What each name in the source means, for editors (section 15.8).
    pub index: Index,
    /// The functions of `extern c` blocks, by function number
    /// (section 15.6). They have no body and are called by their C name.
    pub c_imports: std::collections::HashMap<u32, CImport>,
    /// The `header` files of `extern c` blocks, in order, without repeats,
    /// each with the file that names it: it is looked for next to that file.
    pub c_headers: Vec<(String, ppl_syntax::span::FileId)>,
    /// The `library` names of `extern c` blocks, in order, without repeats,
    /// each with the file that names it: a path is from that file's folder.
    pub c_libraries: Vec<(String, ppl_syntax::span::FileId)>,
    /// The `export c fn` functions, in source order (section 15.6): C
    /// calls each by its own name.
    pub c_exports: Vec<FnId>,
    /// Built as a C library (`pplc -c --lib`): no `main`; the start file's
    /// statements run once, before the first exported function. Set by
    /// the driver after checking.
    pub lib_mode: bool,
    /// The `@holds` annotations of each function, by function number
    /// (section 9.6).
    pub holds: std::collections::HashMap<u32, Vec<HoldDecl>>,
    /// The class of each instance method, by function number; its first
    /// parameter is `this`.
    pub methods_of: std::collections::HashMap<u32, ClassId>,
}

/// `@holds(target, names…)` on a function: the value it returns holds the
/// argument for parameter `param` (`this` is parameter 0 of a method)
/// until that value is closed (section 9.6).
#[derive(Clone, Debug)]
pub struct HoldDecl {
    pub param: usize,
    /// The methods held; empty when the whole value is held.
    pub names: Vec<FnId>,
    pub span: Span,
}

/// A C function declared in an `extern c` block (section 15.6).
#[derive(Clone, Debug)]
pub struct CImport {
    /// Its C name.
    pub name: String,
    /// Whether its block names a header, which then declares it; without
    /// one the compiler writes the declaration from the PPL types.
    pub has_header: bool,
    /// For each parameter, whether the call passes a pointer to the
    /// argument: an `out` parameter, and a record or fixed-size array.
    pub by_pointer: Vec<bool>,
}

/// Facts about the source for the language server: the type of each
/// expression, every declaration and what each name refers to.
#[derive(Default)]
pub struct Index {
    /// The type of each checked expression, by its span. Where narrowing
    /// applies, it is the narrowed type.
    pub types: std::collections::HashMap<Span, TyId>,
    pub defs: Vec<Def>,
    /// Each use of a name (the span of the name alone) and the span of the
    /// name in its declaration.
    pub refs: Vec<(Span, Span)>,
    /// Pairs of methods that must have the same name, by the spans of
    /// their names: one overrides the other or is its interface's method.
    pub same_name: Vec<(Span, Span)>,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum DefKind {
    Fn,
    Method,
    Constructor,
    Field,
    Param,
    Local,
    Record,
    Class,
    Interface,
    Enum,
    Case,
    Const,
    Alias,
    TypeParam,
}

#[derive(Clone, Debug)]
pub struct Def {
    pub name: String,
    pub kind: DefKind,
    /// The name where it is declared.
    pub span: Span,
    /// The declaration up to its body, as `fn twice(int x): int`; empty
    /// for locals, which are shown with their type.
    pub head: Span,
    /// The whole declaration.
    pub full: Span,
    /// The declared type of a local, parameter, field or constant.
    pub ty: Option<TyId>,
    /// The class, record, interface or enum it belongs to.
    pub container: Option<String>,
    pub doc: Option<String>,
}

/// A `test "name" { … }` block, checked as a function that returns `!void`.
pub struct TestCase {
    pub name: String,
    pub func: FnId,
    pub span: Span,
}

pub struct Field {
    pub name: String,
    pub ty: TyId,
    pub default: Option<Expr>,
    pub readonly: bool,
    /// A class's `public readonly` parameter of `construct` that takes a
    /// resource: the object refers to it and does not own it (section 9.2).
    pub lent: bool,
    pub span: Span,
}

pub struct Record {
    pub name: String,
    pub is_error: bool,
    /// For an error record, the compiler's fields come first:
    /// `message`, `cause`, `file`, `line`, `function` (section 8.1).
    pub fields: Vec<Field>,
    pub span: Span,
    /// `fn compare(R other): int`, which makes the record comparable:
    /// `<`, `<=>` and `sort()` use it (section 5.5).
    pub compare: Option<FnId>,
}

pub const ERROR_FIELDS: [&str; 5] = ["message", "cause", "file", "line", "function"];

/// A class (section 9.2). Its instances are `ppl_obj` structs in C: the
/// parent's struct first, then this class's own fields.
pub struct Class {
    pub name: String,
    pub parent: Option<ClassId>,
    pub is_abstract: bool,
    /// The fields this class declares; inherited ones live in the parent.
    pub fields: Vec<Field>,
    /// Static properties, stored once for the program.
    pub statics: Vec<Field>,
    /// The method that runs for each virtual slot, or `None` while the slot
    /// is abstract. A child starts with its parent's table.
    pub vtable: Vec<Option<FnId>>,
    /// For each slot, the method that first declared it; its signature is
    /// the slot's signature.
    pub slot_decl: Vec<FnId>,
    /// For each interface the class implements, directly or through a
    /// parent: the method for each of the interface's methods.
    pub itabs: Vec<(IfaceId, Vec<FnId>)>,
    /// Takes the new object, then the constructor's parameters, and runs
    /// the steps of section 9.3.
    pub ctor: FnId,
    /// A resource: its `destruct` block, run when it is closed (section 9.6).
    pub resource: bool,
    pub destruct: Option<FnId>,
    pub span: Span,
}

/// A class interface (section 9.5).
pub struct Iface {
    pub name: String,
    pub methods: Vec<IfaceMethod>,
}

pub struct IfaceMethod {
    pub name: String,
    pub params: Vec<TyId>,
    /// Which parameters take ownership with `move` (section 9.6).
    pub moved: Vec<bool>,
    pub ret: TyId,
}

pub struct Enum {
    pub name: String,
    pub backing: Option<TyId>,
    pub cases: Vec<EnumCase>,
    pub span: Span,
}

pub struct EnumCase {
    pub name: String,
    /// The backing value, folded.
    pub value: Option<ConstValue>,
}

#[derive(Clone, Debug, PartialEq)]
pub enum ConstValue {
    Int(i128),
    Float(f64),
    Bool(bool),
    Str(String),
}

pub struct Const {
    pub name: String,
    pub ty: TyId,
    pub value: Expr,
    pub span: Span,
}

pub struct Param {
    pub name: String,
    pub ty: TyId,
    pub default: Option<Expr>,
    pub local: LocalId,
    /// `move file f`: the function owns the resource (section 9.6).
    pub moved: bool,
}

pub struct Function {
    pub name: String,
    pub params: Vec<Param>,
    pub ret: TyId,
    pub body: Body,
    pub span: Span,
    /// An abstract method, which has no code and is never called directly,
    /// or a function of the runtime (`extern_c`).
    pub no_body: bool,
    /// A standard library function written in the C runtime: the name of
    /// its C function. It borrows its arguments and gives back a value
    /// the caller holds.
    pub extern_c: Option<String>,
}

pub struct Local {
    pub name: String,
    pub ty: TyId,
    pub span: Span,
}

#[derive(Default)]
pub struct Body {
    pub locals: Vec<Local>,
    pub block: Block,
}

#[derive(Clone, Default)]
pub struct Block {
    pub stmts: Vec<Stmt>,
}

#[derive(Clone)]
pub struct Stmt {
    pub kind: StmtKind,
    pub span: Span,
}

#[derive(Clone)]
pub enum StmtKind {
    /// Declares a local; `init` is `None` when it starts unassigned, or as
    /// `undefined` when its type holds `undefined`.
    Let {
        local: LocalId,
        init: Option<Expr>,
    },
    Assign {
        place: Place,
        value: Expr,
    },
    /// `x += v` and the other compound forms; `op` is the arithmetic and
    /// `ty` the type it works on: the place's type, or the member a union
    /// local is narrowed to.
    AssignOp {
        place: Place,
        op: BinaryOp,
        ty: TyId,
        value: Expr,
    },
    Expr(Expr),
    Block(Block),
    If {
        cond: Expr,
        then: Block,
        otherwise: Option<Block>,
    },
    /// `while`, `do … while` and `for`: `cond` is tested before the body,
    /// or after it when `test_first` is false; `step` runs after the body
    /// and on `continue`.
    Loop {
        cond: Option<Expr>,
        test_first: bool,
        body: Block,
        step: Option<Block>,
    },
    /// `foreach (range(a, b) as i)`, inclusive.
    ForRange {
        var: LocalId,
        index: Option<LocalId>,
        start: Expr,
        end: Expr,
        body: Block,
    },
    /// `foreach (s as c)` and `foreach (s as i => c)` over a string's characters.
    ForString {
        var: LocalId,
        index: Option<LocalId>,
        string: Expr,
        body: Block,
    },
    /// `foreach` over an array, fixed-size array, map or set. `key` is the
    /// index of an array or the key of a map. It walks the collection as it
    /// was when the loop began (section 19.2).
    ForColl {
        var: LocalId,
        key: Option<LocalId>,
        coll: Expr,
        body: Block,
    },
    Break(u32),
    Continue(u32),
    Return(Option<Expr>),
    /// `close f;`: runs the resource's destructor now (section 9.6).
    Close(LocalId),
    Echo(Vec<Expr>),
    Match(Match),
    Check(Check),
    /// `lock (a, b) { … }`: the `shared` locals, taken in the order of
    /// their addresses (section 11.4).
    Lock {
        targets: Vec<LocalId>,
        read: bool,
        body: Block,
    },
    /// `select { … }` (section 11.8).
    Select(Vec<SelectArm>),
}

#[derive(Clone)]
pub struct SelectArm {
    pub kind: SelectKind,
    pub body: Block,
}

#[derive(Clone)]
pub enum SelectKind {
    /// `[if (guard)] ?T name = ch.receive():`; `bind` is the local that
    /// holds the value, or `None` when the value is dropped.
    Receive {
        guard: Option<Expr>,
        chan: Expr,
        bind: Option<LocalId>,
    },
    /// `[if (guard)] ch.send(value):`
    Send {
        guard: Option<Expr>,
        chan: Expr,
        value: Expr,
    },
    /// `timeout d:`
    Timeout(Expr),
    Default,
}

/// The built-in methods of `atomic<T>` and `channel<T>` (sections 11.6
/// and 11.7); the atomic or channel comes first in the arguments.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum SyncOp {
    AtomicAdd,
    AtomicLoad,
    AtomicStore,
    /// `compare_exchange(old, new)`: whether it swapped.
    AtomicCas,
    Send,
    Receive,
    Close,
    /// `channel<T>(capacity: n)`: the only argument is the capacity.
    NewChannel,
}

/// Something that can be assigned to.
#[derive(Clone)]
pub enum Place {
    Local(LocalId),
    Field(Box<Place>, usize),
    /// An element of an array, fixed-size array or map (section 7.8).
    Index {
        base: Box<Place>,
        index: Box<Expr>,
        miss: Miss,
    },
    /// Field `field` of class `class` (the class that declares it), on the
    /// object `obj` evaluates to.
    ObjField {
        obj: Box<Expr>,
        class: ClassId,
        field: usize,
    },
    /// A static property.
    Static(ClassId, usize),
    /// The data of the `shared` variable in local `.0`, inside a `lock`
    /// that names it (section 11.4).
    Deref(LocalId),
}

/// What a write through an index does when the index is out of range, or
/// the key missing (section 7.8).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Miss {
    /// The checker proved it in range; a map write that inserts.
    Proven,
    /// `try a[i] = v;`: the `index_error` leaves through the return.
    Try,
    /// `discard a[i] = v;`: the write is skipped.
    Discard,
}

/// The built-in methods of collections (section 19.2).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum CollOp {
    Len,
    IsEmpty,
    First,
    Last,
    Get,
    Contains,
    IndexOf,
    Slice,
    Sorted,
    Reversed,
    Join,
    Has,
    GetOr,
    Keys,
    Values,
    ToArray,
    Union,
    Intersect,
    Difference,
    // These take a function value as their last argument.
    MapFn,
    Filter,
    Reduce,
    Find,
    Any,
    All,
    // These change the collection.
    Push,
    /// `push(...b)`: the items of one array, made as a variadic
    /// parameter's array is.
    PushAll,
    Pop,
    Insert,
    Remove,
    Clear,
    Truncate,
    Sort,
    Reverse,
    Add,
}

impl CollOp {
    /// Whether the method changes the collection's length.
    pub fn changes_length(self) -> bool {
        matches!(
            self,
            CollOp::Push
                | CollOp::PushAll
                | CollOp::Pop
                | CollOp::Insert
                | CollOp::Remove
                | CollOp::Clear
                | CollOp::Truncate
                | CollOp::Add
        )
    }
}

#[derive(Clone)]
pub struct Expr {
    pub kind: ExprKind,
    pub ty: TyId,
    pub span: Span,
}

#[derive(Clone)]
pub enum Builtin {
    /// `assert(cond)` or `assert(cond, message)`.
    Assert,
    Panic,
    /// `error("text")`: a plain error.
    PlainError,
    /// `s.length`
    StrLen,
    /// `s[i]`, a one-character string.
    StrIndex,
    /// `int(x)`, `float(x)`, `string(x)` and the other conversions to the
    /// expression's type.
    Convert,
    /// `string` to an integer or float; the result type holds `error`.
    Parse,
    /// `e.value` on a backed enum.
    EnumValue,
    /// `e.from(v)`, giving `?e`.
    EnumFrom(EnumId),
    /// `wrap(e, text)`: arguments are the error, the text, then the file,
    /// line and function where it was called (section 8.4).
    Wrap,
    /// The text that `wrap` puts in a cause, of the error argument: its
    /// message, file and line, and its own cause (`try … as`, section 8.3).
    CauseText,
    /// `^n` as a slice's bound: `n` counted from the end. Only the `slice`
    /// of a string, `bytes` or an array takes it (Numeric work, A1).
    FromEnd,
    /// One array of the elements of each argument, all arrays of one type,
    /// in order: a variadic parameter given `...` spreads (section 10.3).
    Concat,
    /// `test.equal(a, b)`, or `test.not_equal` when true (section 19.8).
    TestEqual(bool),
    /// `test.near(actual, expected, within)`, all `float`.
    TestNear,
    /// `test.is_error(result, kind)`: whether `result` holds an error of
    /// this type (`error` for any).
    TestIsError(TyId),
    /// `test.fail(message)`
    TestFail,
    /// `test.skip(reason)`
    TestSkip,
    /// `test.temp_dir()`
    TestTempDir,
    /// `__identity(obj)`, only in the standard library: a number that is
    /// the same for one object while it lives, used to find loops.
    Identity,
    /// A `string` passed to a `readonly cstring` parameter: a copy that
    /// ends in a NUL byte, freed after the call (section 15.6).
    CStrTemp,
    /// A local variable passed to an `out` parameter: its address.
    CAddr,
    /// A pointer to the data of a `bytes`, for a C function's `readonly
    /// bytes` parameter; the value is held until the call returns.
    CBytesPtr,
    /// A pointer to a copy of a record or fixed-size array, for a C
    /// function's `readonly` parameter; a local is passed in place.
    CValAddr,
    /// `r.c_size()`, `r.c_align()` and `r.c_offset("a.b[2]")` on a record
    /// type laid out like a C struct: C's `sizeof`, `_Alignof` and
    /// `offsetof`, as an `int`. The first argument is `Zero` of the record
    /// type and is never run. For `COffsetOf` a path follows, one `Int` per
    /// step: a field number `i` as `i`, an array index `k` as `-1 - k`.
    CSizeOf,
    CAlignOf,
    COffsetOf,
    /// `string(cs)`: a copy of a C string's text.
    CStrToString,
    /// `p.is_null()` on a `cstring` or `cpointer`.
    CIsNull,
    /// `p.read_T(i)`: item `i` of type `T` at a `cpointer`, as C's
    /// `((T *)p)[i]`; the result's type is `T`. Panics on a null pointer.
    CRead,
    /// `p.write_T(i, v)`: stores `v` as item `i` of type `T` (the type of
    /// the third argument).
    CWrite,
    /// `p.offset(n)`: the pointer `n` bytes further on.
    COffset,
    /// `p.read_bytes(n)`: a copy of `n` bytes at the pointer.
    CReadBytes,
    /// `p.write_bytes(b)`: copies `b` to the pointer.
    CWriteBytes,
    /// A named function, or a closure that captures nothing, passed to a
    /// C function's function parameter: a plain C function pointer
    /// (section 15.6). Its type is `cpointer`.
    CFnPtr,
    /// Arithmetic on arrays of numbers (Numeric work, B3): one new array,
    /// each element worked out in one loop. The first argument is a `Str`
    /// that holds the work in postfix, tokens split by spaces: a number
    /// `k` is argument `k + 1` (an array, or a number for every element),
    /// and `+ - * / % **` and `neg` work on what comes before them. The
    /// elements are worked out in the result's element type.
    VecMap,
    /// `a.sum()`, `a.product()`, `a.min()`, `a.max()` and `a.dot(b)` on
    /// arrays of numbers: the first argument is a `Str` naming the method,
    /// then the array, then `b`.
    VecReduce,
    /// A method of `string`, `bytes` or a number type (sections 19.1 and
    /// 19.3); the value it is called on comes first, then every parameter
    /// in order, defaults filled in.
    Prim(PrimOp),
}

/// The built-in methods of `string`, `bytes` and the number types.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum PrimOp {
    /// `b.length` on `bytes`.
    ByteLen,
    /// `b[i]`, a `byte` that panics out of range.
    ByteAt,
    /// `b.get(i)`, a `?byte`.
    ByteGet,
    /// `s.get(i)`, a `?string` of one character.
    StrGet,
    /// `string.from_utf8(b)`, giving `!string`.
    FromUtf8,
    /// `string.from_code_point(n)`, giving `!string`.
    FromCodePoint,
    /// `bytes.of(a)`: the bytes of an `array<byte>`.
    BytesOf,
    IsEmpty,
    Contains,
    StartsWith,
    EndsWith,
    /// `find(x, from)`, giving `?int`.
    Find,
    FindLast,
    /// `slice(start, end)` with `end` a `?int`.
    Slice,
    Replace,
    Split,
    Repeat,
    Lower,
    Upper,
    /// `s.is_letter()`.
    IsLetter,
    Trim,
    TrimStart,
    TrimEnd,
    PadStart,
    PadEnd,
    Lines,
    Chars,
    /// `s.bytes()`
    ToBytes,
    Abs,
    Min,
    Max,
    Clamp,
    Pow,
    ToBase,
    /// `round(digits)`
    Round,
    Floor,
    Ceil,
    Trunc,
    IsNan,
    IsFinite,
    /// `d.to_nanos()`, `d.to_millis()` and `d.to_seconds()` on a duration.
    DurNanos,
    DurMillis,
    DurSeconds,
    /// `d.to_string()`, the literal form such as `1h30m`.
    DurText,
}

#[derive(Clone)]
pub enum InterpPart {
    Text(String),
    /// A value printed as text.
    Value(Expr),
}

#[derive(Clone)]
pub enum ExprKind {
    Int(i128),
    Float(f64),
    Bool(bool),
    Str(String),
    Bytes(Vec<u8>),
    /// Nanoseconds.
    Duration(i64),
    Null,
    Undefined,
    Interp(Vec<InterpPart>),
    Local(LocalId),
    Const(ConstId),
    EnumCase(EnumId, usize),
    Unary(UnaryOp, Box<Expr>),
    /// A pointer to a place, for a C function's `mutates` or `out`
    /// parameter of a record or fixed-size array (section 15.6). The value
    /// is a `cpointer` that lives for the call.
    PlaceAddr(Place),
    /// `++x`, `x++` and the decrements on a place.
    IncDec {
        op: UnaryOp,
        place: Place,
    },
    /// Both operands already have one type, which `operand` names
    /// (the result of a comparison is `bool`).
    Binary {
        op: BinaryOp,
        operand: TyId,
        lhs: Box<Expr>,
        rhs: Box<Expr>,
    },
    /// `a + b` where one side is a string and the other is turned to text.
    Concat(Box<Expr>, Box<Expr>),
    /// `x is T`
    Is(Box<Expr>, TyId),
    Ternary(Box<Expr>, Box<Expr>, Box<Expr>),
    /// `a ?? b`
    Coalesce(Box<Expr>, Box<Expr>),
    Field(Box<Expr>, usize),
    Call(FnId, Vec<Expr>),
    Builtin(Builtin, Vec<Expr>),
    /// A record value with every field given, in field order. For an error
    /// record the compiler's fields are filled in from the creation site.
    Record(RecordId, Vec<Expr>),
    With(Box<Expr>, Vec<(usize, Expr)>),
    /// `try e`: the error members leave through the function's return.
    Try(Box<Expr>),
    /// `move x`: the resource in local `x` is handed over, and `x` is
    /// empty afterwards (section 9.6).
    Move(Box<Expr>),
    Match(Box<Match>),
    Check(Box<Check>),
    /// The value converted to `ty`: widening, or entering a union.
    Coerce(Box<Expr>),
    /// `[a, b]`, of type `array<T>`.
    Array(Vec<Expr>),
    /// `[k => v]`, of type `map<K, V>`.
    Map(Vec<(Expr, Expr)>),
    /// `set(a, b)`, of type `set<T>`.
    Set(Vec<Expr>),
    /// `a[i]` on an array, a fixed-size array or a map. When `proven`, the
    /// index is in range (the key present) and `ty` is the element type;
    /// otherwise `ty` adds `index_error` or `key_error` (section 7.8).
    Index {
        object: Box<Expr>,
        index: Box<Expr>,
        proven: bool,
    },
    /// A method that reads a collection; the collection comes first.
    Coll(CollOp, Vec<Expr>),
    /// A method that changes the collection in `place`.
    CollMut {
        place: Place,
        op: CollOp,
        args: Vec<Expr>,
    },
    /// The zero value of a fixed-size array: every element `0`, `0.0`,
    /// `false` or `""` (section 9.1).
    Zero,
    /// A fixed-size array with every element set to this value, such as a
    /// record whose fields do not all start at zero.
    Fill(Box<Expr>),
    /// Field `.2` of class `.1`, the class that declares it.
    ObjField(Box<Expr>, ClassId, usize),
    /// A static property of a class.
    Static(ClassId, usize),
    /// `spawn f(args)`, or a block, which is lifted into a function whose
    /// arguments are what it captured (section 11.1).
    Spawn(FnId, Vec<Expr>),
    /// `wait t` on a `thread<T>` local, or an array of them, giving `T`
    /// or `array<T>` (section 11.2). The local is empty afterwards.
    Wait(LocalId),
    /// The data of a `shared` local, inside a `lock` that names it.
    Deref(LocalId),
    /// `lock nowait|wait d [read] … { }`, giving a `lockresult`.
    LockTry {
        targets: Vec<LocalId>,
        read: bool,
        timeout: Option<Box<Expr>>,
        body: Block,
    },
    /// A method of an atomic or a channel.
    Sync(SyncOp, Vec<Expr>),
    /// `new c(…)`: the constructor's arguments, in parameter order.
    New(ClassId, Vec<Expr>),
    /// A call through the virtual table of class `class`; the object is
    /// the first argument.
    Virtual {
        class: ClassId,
        slot: usize,
        args: Vec<Expr>,
    },
    /// A call of method `method` of an interface; the object is the first
    /// argument.
    IfaceCall {
        iface: IfaceId,
        method: usize,
        args: Vec<Expr>,
    },
    /// A named function used as a value (section 10.5).
    FnRef(FnId),
    /// A closure: the lifted function, whose first parameters take the
    /// captured values, and those values, read when the closure is made.
    Closure {
        f: FnId,
        captures: Vec<Expr>,
    },
    /// A call of a function value.
    CallValue(Box<Expr>, Vec<Expr>),
    /// A union value read as the narrower type `ty` that the checker proved
    /// it holds (section 7): the inner expression has the declared type.
    Narrow(Box<Expr>),
}

#[derive(Clone)]
pub enum ArmBody {
    Expr(Expr),
    Block(Block),
}

#[derive(Clone)]
pub struct MatchArm {
    /// Empty for `default`.
    pub values: Vec<Expr>,
    pub body: ArmBody,
}

#[derive(Clone)]
pub struct Match {
    pub subject: Expr,
    /// `match (true)`: each value is a condition.
    pub guards: bool,
    pub arms: Vec<MatchArm>,
}

#[derive(Clone)]
pub struct CheckArm {
    /// The members this arm takes; the subject has the union of them inside.
    pub ty: TyId,
    pub body: ArmBody,
}

#[derive(Clone)]
pub struct Check {
    /// The local the arms see, either the subject itself when it is a
    /// stable place, or a new one for a binding or a call.
    pub local: LocalId,
    /// `None` when the subject is that local already.
    pub init: Option<Expr>,
    pub arms: Vec<CheckArm>,
}
