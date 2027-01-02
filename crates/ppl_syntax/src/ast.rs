//! The syntax tree. It mirrors the grammar of section 16; the checker gives it meaning.

use crate::span::Span;
use crate::token::{DslToken, DurationUnit, FloatSuffix, IntSuffix, StrPart};

#[derive(Clone, PartialEq, Debug)]
pub struct Ident {
    pub name: String,
    pub span: Span,
}

/// A dotted name such as `std.json` or `app.db.connection`.
#[derive(Clone, PartialEq, Debug)]
pub struct QualName {
    pub parts: Vec<Ident>,
    pub span: Span,
}

impl QualName {
    pub fn to_string(&self) -> String {
        self.parts
            .iter()
            .map(|p| p.name.as_str())
            .collect::<Vec<_>>()
            .join(".")
    }
}

// ---------------------------------------------------------------- files

#[derive(Clone, PartialEq, Debug, Default)]
pub struct File {
    pub namespace: Option<QualName>,
    /// `unsafe;` after the namespace: the module may use C-only types
    /// (section 15.6). The span of the marker.
    pub unsafe_mod: Option<Span>,
    pub imports: Vec<Import>,
    pub items: Vec<Item>,
    /// The DSL blocks whose code a plugin returned.
    pub made: Vec<MadeBlock>,
    /// The DSL blocks whose plugin reported an error or failed.
    pub failed: Vec<Span>,
}

/// A DSL block in value position with the code its plugin returned (section
/// 14.8), which stands in the tree as an [`ExprKind::Paren`].
#[derive(Clone, PartialEq, Debug)]
pub struct MadeBlock {
    pub span: Span,
    pub plugin: String,
    /// The type of the block's mode.
    pub mode_type: Type,
    /// The block's own type, when the plugin gave one.
    pub own_type: Option<Type>,
}

#[derive(Clone, PartialEq, Debug)]
pub struct Import {
    pub path: QualName,
    /// `import a.b.{x, y as z};`
    pub names: Option<Vec<ImportName>>,
    pub alias: Option<Ident>,
    pub span: Span,
}

/// One name in `import a.b.{x, y as z};`.
#[derive(Clone, PartialEq, Debug)]
pub struct ImportName {
    pub name: Ident,
    pub alias: Option<Ident>,
}

impl ImportName {
    /// The name the importing file uses.
    pub fn local(&self) -> &Ident {
        self.alias.as_ref().unwrap_or(&self.name)
    }
}

#[derive(Clone, PartialEq, Debug)]
pub struct Annotation {
    pub name: QualName,
    /// A value before the named arguments, as the path in
    /// `@embed("/assets/app.ico", max: 1024)` (section 13.1).
    pub value: Option<Expr>,
    /// `None` when written without parentheses.
    pub args: Option<Vec<FieldInit>>,
    /// `@holds(this, exec)`: the plain names in the parentheses, which
    /// `holds` takes in place of fields (section 9.6).
    pub names: Vec<Ident>,
    pub span: Span,
}

#[derive(Clone, PartialEq, Debug)]
pub struct Item {
    pub doc: Option<String>,
    pub annotations: Vec<Annotation>,
    pub public: bool,
    /// `export c fn`: the function can be called from C under its own name
    /// (section 15.6); the span covers `export c`.
    pub export_c: Option<Span>,
    pub kind: ItemKind,
    pub span: Span,
}

#[derive(Clone, PartialEq, Debug)]
pub enum ItemKind {
    Const(ConstDecl),
    Fn(FnDecl),
    Record(RecordDecl),
    Class(ClassDecl),
    Interface(InterfaceDecl),
    FnInterface(FnInterfaceDecl),
    Enum(EnumDecl),
    TypeAlias(TypeAlias),
    Extern(ExternBlock),
    Extend(ExtendDecl),
    Test(TestDecl),
    /// `static T name = init;` at top level: one variable for the whole
    /// program, set once at start (section 15.3). Always a `Field` member
    /// whose modifiers hold `static`, and `readonly` when written.
    Static(Member),
    /// A top-level statement, including variable declarations (start file only).
    Stmt(Stmt),
}

// ---------------------------------------------------------------- declarations

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Modifier {
    Public,
    Protected,
    Private,
    Static,
    Readonly,
    Abstract,
    Final,
    Shared,
    Move,
    /// `private(set)` and `protected(set)`: who may set a class property
    /// (section 9.2).
    PrivateSet,
    ProtectedSet,
    // Only on parameters of `extern c` functions (section 15.6).
    Mutates,
    Out,
    Keeps,
}

impl Modifier {
    pub fn as_str(self) -> &'static str {
        match self {
            Modifier::Public => "public",
            Modifier::Protected => "protected",
            Modifier::Private => "private",
            Modifier::Static => "static",
            Modifier::Readonly => "readonly",
            Modifier::Abstract => "abstract",
            Modifier::Final => "final",
            Modifier::Shared => "shared",
            Modifier::Move => "move",
            Modifier::PrivateSet => "private(set)",
            Modifier::ProtectedSet => "protected(set)",
            Modifier::Mutates => "mutates",
            Modifier::Out => "out",
            Modifier::Keeps => "keeps",
        }
    }
}

#[derive(Clone, PartialEq, Debug, Default)]
pub struct Modifiers(pub Vec<(Modifier, Span)>);

impl Modifiers {
    pub fn has(&self, m: Modifier) -> bool {
        self.0.iter().any(|(x, _)| *x == m)
    }
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }
}

#[derive(Clone, PartialEq, Debug)]
pub struct VarDecl {
    pub shared: bool,
    /// `None` for `auto`.
    pub ty: Option<Type>,
    pub name: Ident,
    pub init: Option<Expr>,
    pub span: Span,
}

#[derive(Clone, PartialEq, Debug)]
pub struct ConstDecl {
    pub ty: Type,
    pub name: Ident,
    /// `None` for `@embed(path) const T name;`, whose file gives the value
    /// (section 13.1).
    pub value: Option<Expr>,
    pub span: Span,
}

#[derive(Clone, PartialEq, Debug)]
pub struct TypeParam {
    pub name: Ident,
    pub bound: Option<Type>,
}

#[derive(Clone, PartialEq, Debug)]
pub struct Param {
    pub modifiers: Modifiers,
    pub ty: Type,
    pub variadic: bool,
    pub name: Ident,
    pub default: Option<Expr>,
    pub span: Span,
}

#[derive(Clone, PartialEq, Debug)]
pub struct FnDecl {
    pub name: Ident,
    pub type_params: Vec<TypeParam>,
    pub params: Vec<Param>,
    pub ret: Option<Type>,
    /// `None` for a signature without a body (abstract and interface methods).
    pub body: Option<Block>,
    pub span: Span,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum RecordKind {
    Plain,
    Error,
    Attribute,
}

#[derive(Clone, PartialEq, Debug)]
pub struct RecordDecl {
    pub kind: RecordKind,
    pub name: Ident,
    pub type_params: Vec<TypeParam>,
    pub members: Vec<Member>,
    pub span: Span,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum ClassKind {
    Class,
    Resource,
}

#[derive(Clone, PartialEq, Debug)]
pub struct ClassDecl {
    pub kind: ClassKind,
    pub is_abstract: bool,
    pub is_final: bool,
    pub name: Ident,
    pub type_params: Vec<TypeParam>,
    pub extends: Option<Type>,
    pub implements: Vec<Type>,
    pub members: Vec<Member>,
    pub span: Span,
}

#[derive(Clone, PartialEq, Debug)]
pub struct Member {
    pub doc: Option<String>,
    pub annotations: Vec<Annotation>,
    pub modifiers: Modifiers,
    pub kind: MemberKind,
    pub span: Span,
}

#[derive(Clone, PartialEq, Debug)]
pub enum MemberKind {
    Field {
        ty: Type,
        name: Ident,
        init: Option<Expr>,
    },
    Construct {
        params: Vec<Param>,
        body: Block,
    },
    Method(FnDecl),
    Init(Block),
    StaticBlock(Block),
    Destruct(Block),
    Const(ConstDecl),
    /// `use <:dsl … :>;`
    Use(Box<DslToken>),
}

#[derive(Clone, PartialEq, Debug)]
pub struct InterfaceDecl {
    pub name: Ident,
    pub type_params: Vec<TypeParam>,
    pub methods: Vec<Member>,
    pub span: Span,
}

#[derive(Clone, PartialEq, Debug)]
pub struct FnInterfaceDecl {
    pub name: Ident,
    pub type_params: Vec<TypeParam>,
    pub params: Vec<Param>,
    pub ret: Option<Type>,
    pub span: Span,
}

#[derive(Clone, PartialEq, Debug)]
pub struct EnumDecl {
    pub name: Ident,
    pub backing: Option<Type>,
    pub cases: Vec<EnumCase>,
    pub span: Span,
}

#[derive(Clone, PartialEq, Debug)]
pub struct EnumCase {
    pub name: Ident,
    pub value: Option<Expr>,
}

#[derive(Clone, PartialEq, Debug)]
pub struct TypeAlias {
    pub name: Ident,
    pub ty: Type,
    pub span: Span,
}

#[derive(Clone, PartialEq, Debug)]
pub struct ExternBlock {
    pub library: Option<String>,
    pub header: Option<String>,
    pub fns: Vec<ExternFn>,
    pub span: Span,
}

#[derive(Clone, PartialEq, Debug)]
pub struct ExternFn {
    pub noresource: bool,
    /// The signature, with no body and no type parameters.
    pub decl: FnDecl,
    pub span: Span,
}

#[derive(Clone, PartialEq, Debug)]
pub struct ExtendDecl {
    pub type_params: Vec<TypeParam>,
    pub target: Type,
    pub methods: Vec<Member>,
    pub span: Span,
}

#[derive(Clone, PartialEq, Debug)]
pub struct TestDecl {
    pub name: String,
    pub body: Block,
}

// ---------------------------------------------------------------- types

#[derive(Clone, PartialEq, Debug)]
pub struct Type {
    pub kind: TypeKind,
    pub span: Span,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum TypePrefix {
    /// `?T` = `T|null`
    Nullable,
    /// `??T` = `T|null|undefined`
    Optional,
    /// `!T` = `T|error`
    Fallible,
    /// `~T` = `T|null|undefined|error`
    Any,
}

impl TypePrefix {
    pub fn as_str(self) -> &'static str {
        match self {
            TypePrefix::Nullable => "?",
            TypePrefix::Optional => "??",
            TypePrefix::Fallible => "!",
            TypePrefix::Any => "~",
        }
    }
}

#[derive(Clone, PartialEq, Debug)]
pub enum ArrayLen {
    Int(u128),
    Const(QualName),
}

#[derive(Clone, PartialEq, Debug)]
pub enum TypeKind {
    /// `int`, `user`, `std.time.date`, `map<string, int>`, `type<model>`.
    Named {
        name: QualName,
        args: Vec<Type>,
    },
    /// `T[N]`
    Fixed {
        elem: Box<Type>,
        len: ArrayLen,
    },
    Union(Vec<Type>),
    Prefixed(TypePrefix, Box<Type>),
    /// `fn(int, int): int`
    Fn {
        params: Vec<Type>,
        ret: Box<Type>,
    },
    Null,
    Undefined,
    Error,
    Void,
    /// `(T)`, kept so the printer can show what was written.
    Paren(Box<Type>),
    /// `…` in a specification example.
    Elided,
}

// ---------------------------------------------------------------- statements

#[derive(Clone, PartialEq, Debug)]
pub struct Block {
    pub stmts: Vec<Stmt>,
    pub span: Span,
}

#[derive(Clone, PartialEq, Debug)]
pub struct Stmt {
    pub kind: StmtKind,
    pub span: Span,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum AssignOp {
    Assign,
    Add,
    Sub,
    Mul,
    Div,
    Rem,
    Pow,
    BitAnd,
    BitOr,
    BitXor,
    Shl,
    Shr,
}

impl AssignOp {
    pub fn as_str(self) -> &'static str {
        match self {
            AssignOp::Assign => "=",
            AssignOp::Add => "+=",
            AssignOp::Sub => "-=",
            AssignOp::Mul => "*=",
            AssignOp::Div => "/=",
            AssignOp::Rem => "%=",
            AssignOp::Pow => "**=",
            AssignOp::BitAnd => "&=",
            AssignOp::BitOr => "|=",
            AssignOp::BitXor => "^=",
            AssignOp::Shl => "<<=",
            AssignOp::Shr => ">>=",
        }
    }
}

#[derive(Clone, PartialEq, Debug)]
pub enum StmtKind {
    Var(VarDecl),
    Const(ConstDecl),
    Block(Block),
    If {
        branches: Vec<(Expr, Block)>,
        else_block: Option<Block>,
    },
    While {
        cond: Expr,
        body: Block,
    },
    DoWhile {
        body: Block,
        cond: Expr,
    },
    For {
        init: Option<Box<Stmt>>,
        cond: Option<Expr>,
        step: Option<Box<Stmt>>,
        body: Block,
    },
    Foreach {
        iter: Expr,
        key: Option<Ident>,
        value: Ident,
        body: Block,
    },
    Return(Option<Expr>),
    Break(Option<u32>),
    Continue(Option<u32>),
    Echo(Vec<Expr>),
    Discard(Expr),
    Wait(Vec<Expr>),
    Close(Ident),
    Assign {
        place: Expr,
        op: AssignOp,
        value: Expr,
    },
    /// `discard a[i] = v;`: a write that is skipped when the index is out
    /// of range (section 7.8).
    DiscardAssign {
        place: Expr,
        op: AssignOp,
        value: Expr,
    },
    /// A call, `++`/`--`, `try`, `wait`, or an `if` with arms in statement form.
    Expr(Expr),
    Lock(LockHead, Block),
    Select(Vec<SelectArm>),
    /// `…` in a specification example.
    Elided,
}

#[derive(Clone, PartialEq, Debug)]
pub struct LockHead {
    pub attempt: bool,
    pub timeout: Option<Box<Expr>>,
    pub read: bool,
    pub targets: Vec<Expr>,
    /// Written as `lock (a, b)` rather than `lock a`.
    pub parenthesized: bool,
    pub span: Span,
}

#[derive(Clone, PartialEq, Debug)]
pub struct SelectArm {
    pub kind: SelectArmKind,
    pub body: Box<Stmt>,
    pub span: Span,
}

#[derive(Clone, PartialEq, Debug)]
pub enum SelectArmKind {
    /// `[if (guard)] [T name =] channel_op`
    Op {
        guard: Option<Expr>,
        bind: Option<(Option<Type>, Ident)>,
        op: Expr,
    },
    Timeout(Expr),
    Default,
}

// ---------------------------------------------------------------- expressions

#[derive(Clone, PartialEq, Debug)]
pub struct Expr {
    pub kind: ExprKind,
    pub span: Span,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum UnaryOp {
    Not,
    BitNot,
    Neg,
    Plus,
    PreInc,
    PreDec,
    PostInc,
    PostDec,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum BinaryOp {
    Pow,
    Mul,
    Div,
    Rem,
    Add,
    Sub,
    Shl,
    Shr,
    BitAnd,
    BitXor,
    BitOr,
    Lt,
    Le,
    Gt,
    Ge,
    Eq,
    Ne,
    Cmp,
    And,
    Or,
    Coalesce,
}

impl BinaryOp {
    pub fn as_str(self) -> &'static str {
        match self {
            BinaryOp::Pow => "**",
            BinaryOp::Mul => "*",
            BinaryOp::Div => "/",
            BinaryOp::Rem => "%",
            BinaryOp::Add => "+",
            BinaryOp::Sub => "-",
            BinaryOp::Shl => "<<",
            BinaryOp::Shr => ">>",
            BinaryOp::BitAnd => "&",
            BinaryOp::BitXor => "^",
            BinaryOp::BitOr => "|",
            BinaryOp::Lt => "<",
            BinaryOp::Le => "<=",
            BinaryOp::Gt => ">",
            BinaryOp::Ge => ">=",
            BinaryOp::Eq => "==",
            BinaryOp::Ne => "!=",
            BinaryOp::Cmp => "<=>",
            BinaryOp::And => "&&",
            BinaryOp::Or => "||",
            BinaryOp::Coalesce => "??",
        }
    }
}

#[derive(Clone, PartialEq, Debug)]
pub struct Arg {
    pub name: Option<Ident>,
    pub moved: bool,
    /// `...xs`: every element of an array, for a variadic parameter
    /// (section 10.3).
    pub spread: bool,
    pub value: Expr,
    pub span: Span,
}

#[derive(Clone, PartialEq, Debug)]
pub struct FieldInit {
    pub name: Ident,
    pub value: Expr,
}

#[derive(Clone, PartialEq, Debug)]
pub struct Capture {
    pub moved: bool,
    pub name: Ident,
}

#[derive(Clone, PartialEq, Debug)]
pub enum ClosureBody {
    Expr(Box<Expr>),
    Block(Block),
}

#[derive(Clone, PartialEq, Debug)]
pub struct Closure {
    pub params: Vec<Param>,
    pub ret: Option<Type>,
    pub body: ClosureBody,
    pub captures: Vec<Capture>,
}

#[derive(Clone, PartialEq, Debug)]
pub enum ArmLabels {
    Default,
    /// Types, in an `if (x is)`.
    Types(Vec<Type>),
    /// Values, in an `if (x ==)`.
    Values(Vec<Expr>),
}

#[derive(Clone, PartialEq, Debug)]
pub enum ArmBody {
    Expr(Expr),
    Stmt(Box<Stmt>),
}

#[derive(Clone, PartialEq, Debug)]
pub struct Arm {
    pub labels: ArmLabels,
    pub body: ArmBody,
    pub span: Span,
}

/// A bound of a slice: `e`, or `^e` counted from the end (Numeric work, A1).
#[derive(Clone, PartialEq, Debug)]
pub struct Bound {
    pub from_end: bool,
    pub expr: Expr,
}

/// What follows a `try`'s operand (section 8.3).
#[derive(Clone, PartialEq, Debug)]
pub enum TryTail {
    /// `wrap text`: the error is passed up as `wrap(e, text)`.
    Wrap(Expr),
    /// `as R(fields)`: every error becomes a new `R`.
    As(Expr),
}

#[derive(Clone, PartialEq, Debug)]
pub enum ExprKind {
    Int {
        value: u128,
        suffix: Option<IntSuffix>,
    },
    Float {
        text: String,
        suffix: Option<FloatSuffix>,
    },
    Duration {
        value: u128,
        unit: DurationUnit,
    },
    Bool(bool),
    Null,
    Undefined,
    Str(Vec<StrPart>),
    RawStr(String),
    Bytes(Vec<u8>),
    Ident(String),
    This,
    Parent,
    /// `[a, b]`; `[]` is an empty array or map, decided by context.
    Array(Vec<Expr>),
    Map(Vec<(Expr, Expr)>),
    Unary {
        op: UnaryOp,
        expr: Box<Expr>,
    },
    Binary {
        op: BinaryOp,
        lhs: Box<Expr>,
        rhs: Box<Expr>,
    },
    Is {
        expr: Box<Expr>,
        ty: Type,
    },
    Ternary {
        cond: Box<Expr>,
        then: Box<Expr>,
        otherwise: Box<Expr>,
    },
    Member {
        object: Box<Expr>,
        name: Ident,
    },
    /// A generic type used as a value before `.`, as in `stmt<_>.prepare(…)`.
    Generic {
        base: Box<Expr>,
        type_args: Vec<Type>,
    },
    Call {
        callee: Box<Expr>,
        type_args: Vec<Type>,
        args: Vec<Arg>,
    },
    Index {
        object: Box<Expr>,
        index: Box<Expr>,
    },
    With {
        object: Box<Expr>,
        fields: Vec<FieldInit>,
    },
    /// `new T<args>(…)`; `class` is a name or dotted path.
    New {
        class: Box<Expr>,
        type_args: Vec<Type>,
        args: Vec<Arg>,
    },
    /// `a?.b…`: `rest` is the chain after the first `?.`, whose innermost
    /// object is `ChainHole`, which stands for `object` when it holds a
    /// value (section 5.8).
    OptChain {
        object: Box<Expr>,
        rest: Box<Expr>,
    },
    /// The value of the nearest `OptChain`'s object.
    ChainHole,
    /// `a[start..end]`, either bound left out or counted from the end with
    /// `^` (Numeric work, A1).
    Slice {
        object: Box<Expr>,
        start: Option<Box<Bound>>,
        end: Option<Box<Bound>>,
    },
    /// `try e`, `try e wrap text` or `try e as R(fields)` (section 8.3).
    Try(Box<Expr>, Option<Box<TryTail>>),
    /// `move x`: hands a resource over (section 9.6).
    Move(Box<Expr>),
    Wait(Box<Expr>),
    Spawn(Box<Expr>),
    SpawnBlock {
        body: Block,
        captures: Vec<Capture>,
    },
    Closure(Box<Closure>),
    Match {
        subject: Box<Expr>,
        arms: Vec<Arm>,
    },
    Check {
        binding: Option<Ident>,
        subject: Box<Expr>,
        arms: Vec<Arm>,
    },
    /// `lock nowait … { }` used as a value.
    Lock(Box<LockHead>, Block),
    Dsl(Box<DslToken>),
    /// `(e)`, kept so the printer can show what was written.
    Paren(Box<Expr>),
    /// `…` in a specification example.
    Elided,
    /// Produced after a syntax error so parsing can go on.
    Error,
}
