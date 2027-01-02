//! The checker: resolves names, types every expression and narrows unions.
//!
//! It works in three passes over the file: collect every top-level name
//! (declarations may come in any order, section 4.7), resolve the types in
//! declarations, then check constants, defaults and bodies.

mod body;
mod calls;
mod cinterop;
mod classes;
mod closures;
mod collections;
mod consts;
mod embed;
pub use embed::{bad_utf8, read_in_project, EMBED_LIMIT};
mod dump;
mod expr;
mod extensions;
mod facts;
mod generic_classes;
mod generics;
mod holds;
mod index;
mod json;
mod prims;
mod reflect;
mod sql;
mod threads;
mod vector;

use crate::hir::{self, ConstId, FnId, LocalId};
use crate::types::{ClassId, EnumId, FloatTy, Handle, IfaceId, IntTy, RecordId, Ty, TyId, Types};
use ppl_syntax::ast::{self, ItemKind, MemberKind, Modifier, TypeKind, TypePrefix};
use ppl_syntax::diag::Diagnostic;
use ppl_syntax::span::{FileId, SourceMap, Span};
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};

pub use dump::{bodies, decls, names};

/// What a top-level name stands for.
#[derive(Clone, Copy, Debug)]
pub(crate) enum Global {
    Fn(FnId),
    Record(RecordId),
    Enum(EnumId),
    Const(ConstId),
    Alias(usize),
    Class(ClassId),
    Iface(IfaceId),
    /// A generic function, by its index in `generics` (section 10.6).
    Generic(usize),
    /// A generic class, by its index in `generic_classes`.
    GenericClass(usize),
    /// A generic interface, by its index in `generic_ifaces`.
    GenericIface(usize),
    /// A module variable, by its index in `modvars` (section 15.3).
    ModVar(usize),
}

/// Where a function's body comes from.
#[derive(Clone, Copy)]
pub(crate) enum FnSrc<'a> {
    Plain(&'a ast::FnDecl),
    /// A method of a class or record; `is_static` methods take no `this`.
    Method {
        decl: &'a ast::FnDecl,
        owner: Owner,
        is_static: bool,
    },
    /// The steps that set up a new object (section 9.3).
    Ctor(ClassId),
    /// Static property initializers and `static { }` blocks (section 13.2).
    StaticInit(ClassId),
    /// A resource's `destruct` block (section 9.6).
    Destruct(ClassId),
    /// A `test` block, built only by `pplc test` (section 19.8).
    Test(&'a ast::TestDecl),
    /// A method of extension `ext` that is not generic; it takes the
    /// value as `this` (section 10.8).
    Ext {
        decl: &'a ast::FnDecl,
        ext: usize,
    },
    /// A closure or a use of a generic function, checked where it was
    /// made; its body is already in `bodies`.
    Done,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Owner {
    Class(ClassId),
    Record(RecordId),
}

pub(crate) struct FnSig {
    pub name: String,
    pub params: Vec<ParamSig>,
    pub ret: TyId,
}

pub(crate) struct ParamSig {
    pub name: String,
    pub ty: TyId,
    pub default: Option<hir::Expr>,
    /// `move`: the function takes ownership of the resource (section 9.6).
    pub moved: bool,
}

#[derive(Clone, Copy)]
enum AliasSrc<'a> {
    Alias(&'a ast::TypeAlias),
    /// `interface name(params): ret;` names a function type (section 10.5).
    FnIface(&'a ast::FnInterfaceDecl),
}

impl AliasSrc<'_> {
    fn name(&self) -> &ast::Ident {
        match self {
            AliasSrc::Alias(a) => &a.name,
            AliasSrc::FnIface(f) => &f.name,
        }
    }
    fn span(&self) -> Span {
        match self {
            AliasSrc::Alias(a) => a.span,
            AliasSrc::FnIface(f) => f.span,
        }
    }
}

struct AliasInfo<'a> {
    ast: AliasSrc<'a>,
    ty: Option<TyId>,
    resolving: bool,
}

pub(crate) struct Checker<'a> {
    pub types: Types,
    pub diags: Vec<Diagnostic>,
    map: &'a SourceMap,
    /// The names each module declares and imports (section 15.1).
    modules: Vec<ModScope>,
    /// The module of each source file.
    file_mod: HashMap<FileId, usize>,
    /// The module whose names are in scope: the one of the expression,
    /// statement or type being checked.
    cur_mod: usize,
    /// `index_error` and `key_error`, visible in every module.
    builtins: HashMap<String, Global>,
    /// Building tests: `test` blocks are checked and kept.
    test_mode: bool,
    pub(crate) tests: Vec<hir::TestCase>,
    aliases: Vec<AliasInfo<'a>>,
    /// The DSL blocks whose code a plugin returned, and those whose plugin
    /// failed.
    made: HashMap<Span, &'a ast::MadeBlock>,
    failed_blocks: HashSet<Span>,
    pub records: Vec<hir::Record>,
    record_ast: Vec<&'a ast::RecordDecl>,
    /// How many built-in records come before the file's own in `records`.
    record_base: usize,
    /// The built-in error records of section 7.8.
    pub index_error: RecordId,
    pub key_error: RecordId,
    /// The built-in enum `lockresult` (section 11.5).
    pub lockresult: EnumId,
    pub enums: Vec<hir::Enum>,
    enum_ast: Vec<&'a ast::EnumDecl>,
    pub consts: Vec<hir::Const>,
    const_ast: Vec<&'a ast::ConstDecl>,
    /// The `@embed` annotation of a `const`, by the span of its name
    /// (section 13.1).
    embed_ann: HashMap<Span, &'a ast::Annotation>,
    /// The files `@embed` read and their sizes.
    embedded: Vec<(String, u64)>,
    pub sigs: Vec<FnSig>,
    fn_ast: Vec<FnSrc<'a>>,
    pub classes: Vec<hir::Class>,
    pub(crate) class_info: Vec<classes::ClassInfo<'a>>,
    pub ifaces: Vec<hir::Iface>,
    iface_ast: Vec<&'a ast::InterfaceDecl>,
    /// Methods of each record, by name.
    pub(crate) record_methods: Vec<HashMap<String, classes::MethodInfo>>,
    pub static_inits: Vec<FnId>,
    /// Each interface's methods, as signatures.
    iface_sigs: Vec<Vec<FnSig>>,
    /// `(record, member, function)` for each record method.
    record_method_src: Vec<(RecordId, &'a ast::Member, FnId)>,
    /// The checked body of each function, by `FnId`; `None` until checked.
    bodies: Vec<Option<hir::Function>>,
    /// Messages from checking uses of generic classes and functions, kept
    /// even when they come up while an expression is only looked at.
    pub(crate) kept_diags: Vec<Diagnostic>,
    pub(crate) generic_classes: Vec<generic_classes::GenericClass<'a>>,
    pub(crate) generic_ifaces: Vec<generic_classes::GenericIface<'a>>,
    /// Each use of a generic class or interface, by type arguments.
    pub(crate) class_insts: HashMap<(usize, Vec<TyId>), ClassId>,
    pub(crate) iface_insts: HashMap<(usize, Vec<TyId>), IfaceId>,
    /// For each interface: what its type parameters stand for, and which
    /// generic interface and type arguments it comes from.
    pub(crate) iface_scope: Vec<HashMap<String, TyId>>,
    pub(crate) iface_inst: Vec<Option<(usize, Vec<TyId>)>>,
    /// Set once interfaces, then classes, then parameter defaults are
    /// resolved: a class or interface used for the first time after that
    /// is resolved there and then.
    pub(crate) ifaces_ready: bool,
    pub(crate) classes_ready: bool,
    pub(crate) defaults_ready: bool,
    pub(crate) generics: Vec<generics::GenericFn<'a>>,
    /// Placeholder function of a generic method -> its entry in `generics`.
    pub(crate) generic_method: HashMap<usize, usize>,
    /// Every `extend` block (section 10.8).
    pub(crate) exts: Vec<extensions::ExtInfo<'a>>,
    /// The type of `this` for the extension method checked next.
    pub(crate) ext_this: Option<TyId>,
    /// Extension methods already reported as hidden by a type's own
    /// method, by extension and name.
    pub(crate) ext_hidden: HashSet<(usize, String)>,
    /// The type arguments of the generic function being checked.
    pub(crate) type_scope: HashMap<String, TyId>,
    /// Each generic function's uses, by type arguments.
    pub(crate) insts: HashMap<(usize, Vec<TyId>), FnId>,
    pub(crate) inst_depth: usize,
    /// For editors: see [`hir::Index`].
    pub(crate) index: hir::Index,
    /// The declared type of each local, by the span of its name.
    pub(crate) local_tys: HashMap<Span, TyId>,
    /// The C name of each function of the runtime, by its number.
    extern_c: HashMap<usize, String>,
    /// The functions of `extern c` blocks, by number (section 15.6).
    pub(crate) c_imports: HashMap<usize, cinterop::CImportInfo<'a>>,
    c_import_out: HashMap<u32, hir::CImport>,
    pub(crate) c_headers: Vec<(String, ppl_syntax::span::FileId)>,
    pub(crate) c_libraries: Vec<(String, ppl_syntax::span::FileId)>,
    /// The `export c fn` functions and the spans of their `export c`.
    pub(crate) c_exports: Vec<(FnId, Span)>,
    /// Set while an `export c fn` signature is resolved: its parameter
    /// modifiers are reported by `check_c_exports`.
    pub(crate) export_sig: bool,
    /// Set while an `extern c` signature is resolved: C types may be named.
    pub(crate) c_types_ok: bool,
    /// Resolving the type of a record field.
    record_field: bool,
    /// The functions whose last parameter is variadic, by number.
    pub(crate) variadic: HashSet<usize>,
    /// `std.json`: the generated function for each type and direction
    /// (`true` writes), see [`json`].
    pub(crate) json_cache: HashMap<(TyId, bool), FnId>,
    /// The `__tN` names the generated JSON code gives the program's types.
    pub(crate) json_globals: HashMap<String, Global>,
    /// `std.sql`: the generated function that reads rows as each record
    /// type, see [`sql`].
    pub(crate) sql_cache: HashMap<TyId, FnId>,
    /// The annotations of each record and class, by the span of its name.
    pub(crate) json_ann: HashMap<Span, &'a [ast::Annotation]>,
    /// User-defined attributes still to check (section 4.8).
    pub(crate) attr_todo: Vec<&'a ast::Annotation>,
    /// `@holds` annotations, by the span of the function's name
    /// (section 9.6).
    pub(crate) holds_ann: HashMap<Span, Vec<&'a ast::Annotation>>,
    /// The attribute records.
    pub(crate) attr_records: HashSet<RecordId>,
    /// Enums marked `@exhaustive`, by index (sections 3.5 and 6.6).
    pub(crate) exhaustive_enums: HashSet<u32>,
    /// The error that `try … as R(…)` puts in the cause of the record it
    /// makes, with the span of the `try` operand (section 8.3).
    pub(crate) as_err: Option<(hir::Expr, Span)>,
    /// The value that `ChainHole` stands for in each `?.` chain being
    /// checked, innermost last (section 5.8).
    pub(crate) chain_hole: Vec<hir::Expr>,
    /// Each checked attribute, by the span of its annotation: its record
    /// and its value as a constant record expression.
    pub(crate) attr_vals: HashMap<Span, (RecordId, hir::Expr)>,
    /// `std.reflect`: what the generated code needs (see [`reflect`]).
    pub(crate) reflect: Option<reflect::Data>,
    pub(crate) reflect_cache: HashMap<(String, TyId), FnId>,
    /// Checking code the compiler wrote for `std.reflect`, which reaches
    /// private members.
    pub(crate) privileged: bool,
    /// Where each generic function being checked was used, outermost first.
    pub(crate) inst_sites: Vec<Span>,
    /// Checking the block of a `spawn`, which may capture `shared` data,
    /// atomics, channels and resources (section 11.1).
    pub(crate) spawning: bool,
    /// Module variables: the hidden class that holds a module's variables
    /// as statics, and the variable's name (section 15.3).
    pub(crate) modvars: Vec<(ClassId, ast::Ident)>,
}

pub(crate) use facts::{Fact, Facts, Key, Path, Slot};

/// What the checker knows at one point of a body.
#[derive(Clone, Default)]
pub(crate) struct Flow {
    /// Places whose type is narrower here than declared: locals, and
    /// elements of arrays and maps (sections 7.3 and 7.8).
    pub narrow: BTreeMap<Slot, TyId>,
    /// Integer locals known to be at least 0 here.
    pub nonneg: BTreeSet<LocalId>,
    /// `(i, a)`: the index `i` is known to be below `a.length` here.
    pub below: BTreeSet<(Key, Path)>,
    /// Locals assigned on every path to here (section 4.1).
    pub assigned: BTreeSet<LocalId>,
    /// False after `return`, `break`, `continue` or a panic.
    pub reachable: bool,
}

/// The facts in a `Flow`, saved while a branch of a condition is checked.
#[derive(Clone, PartialEq)]
pub(crate) struct Known(
    BTreeMap<Slot, TyId>,
    BTreeSet<LocalId>,
    BTreeSet<(Key, Path)>,
);

impl Flow {
    pub fn known(&self) -> Known {
        Known(self.narrow.clone(), self.nonneg.clone(), self.below.clone())
    }

    pub fn restore(&mut self, k: Known) {
        self.narrow = k.0;
        self.nonneg = k.1;
        self.below = k.2;
    }
}

/// For each way out of a loop's body, the locals assigned wherever it is
/// taken; `None` when it never is.
#[derive(Default)]
pub(crate) struct LoopInfo {
    pub breaks: Option<BTreeSet<LocalId>>,
    pub continues: Option<BTreeSet<LocalId>>,
}

impl LoopInfo {
    /// Notes a `break` or `continue` where `now` is assigned.
    pub fn leave(way: &mut Option<BTreeSet<LocalId>>, now: &BTreeSet<LocalId>) {
        match way {
            Some(all) => all.retain(|l| now.contains(l)),
            None => *way = Some(now.clone()),
        }
    }
}

/// The state of checking one body: a function or the start file's
/// top-level statements.
pub(crate) struct BodyCx {
    pub locals: Vec<hir::Local>,
    /// Names visible here, innermost scope last.
    pub scopes: Vec<HashMap<String, LocalId>>,
    pub params: BTreeSet<LocalId>,
    pub readonly: BTreeSet<LocalId>,
    pub flow: Flow,
    pub loops: Vec<LoopInfo>,
    /// The declared return type; for the start file, `int`.
    pub ret: TyId,
    pub is_main: bool,
    pub fn_name: String,
    /// Checking a constant expression (section 13.1).
    pub in_const: bool,
    /// Inside a method: the local that holds `this`.
    pub this_local: Option<LocalId>,
    /// The class or record whose method or constructor this is; it decides
    /// which private and protected members can be reached.
    pub owner: Option<Owner>,
    /// In the constructor of this class, which may set `readonly` fields.
    pub ctor_of: Option<ClassId>,
    /// In the static setup of this class, which may set `static readonly`
    /// properties.
    pub static_of: Option<ClassId>,
    /// Locals that were read, so a closure knows what it captured.
    pub used: BTreeSet<LocalId>,
    /// In a closure: locals that hold captured values.
    pub captured: BTreeSet<LocalId>,
    /// In a block closure: outer variables not listed in `using (…)`.
    pub forbidden: BTreeSet<LocalId>,
    /// The `shared` locals held by the `lock` being checked, each with
    /// whether it is `lock read` (section 11.4).
    pub locks: Vec<(LocalId, bool)>,
    /// In a `test` block, where `std.test` checks can be used.
    pub in_test: bool,
    /// In a `test` block: its file, whose classes' private members it may
    /// reach (section 19.8).
    pub test_file: Option<ppl_syntax::span::FileId>,
    /// In an extension method (section 10.8).
    pub in_ext: bool,
    /// What `peek_ty` found for an expression, and what was known then. A
    /// call peeks at its object or arguments before it checks them, so
    /// without this a chain of `n` calls would take 2^n steps.
    pub peeked: HashMap<(*const ast::Expr, Span), (Known, TyId)>,
    /// The next expression is an operand of a unary operator: the branches
    /// of a `?:` or an `if` there keep their own common type, as
    /// the operator works on that type, not on the one its result goes to.
    pub own_type: bool,
}

impl BodyCx {
    pub fn new(ret: TyId, is_main: bool, fn_name: &str) -> BodyCx {
        BodyCx {
            locals: vec![],
            scopes: vec![HashMap::new()],
            params: BTreeSet::new(),
            readonly: BTreeSet::new(),
            flow: Flow {
                reachable: true,
                ..Flow::default()
            },
            loops: vec![],
            ret,
            is_main,
            fn_name: fn_name.to_string(),
            in_const: false,
            this_local: None,
            in_ext: false,
            own_type: false,
            owner: None,
            ctor_of: None,
            static_of: None,
            used: BTreeSet::new(),
            captured: BTreeSet::new(),
            forbidden: BTreeSet::new(),
            locks: vec![],
            in_test: false,
            test_file: None,
            peeked: HashMap::new(),
        }
    }

    pub fn lookup(&self, name: &str) -> Option<LocalId> {
        self.scopes.iter().rev().find_map(|s| s.get(name).copied())
    }

    pub fn declared_ty(&self, l: LocalId) -> TyId {
        self.locals[l.0 as usize].ty
    }

    /// The type a local has here, after narrowing.
    pub fn current_ty(&self, l: LocalId) -> TyId {
        self.flow
            .narrow
            .get(&Slot::Local(l))
            .copied()
            .unwrap_or_else(|| self.declared_ty(l))
    }
}

/// One file of the program and the name of the module it is.
pub struct Module<'a> {
    /// The module's full name, such as `app.models.user`.
    pub name: String,
    pub file: &'a ast::File,
    pub id: FileId,
}

/// The names one module can use without qualification.
#[derive(Default)]
struct ModScope {
    /// The module's full name.
    name: String,
    /// The names it marks `public`, which a standard library module
    /// shows to programs (section 15.2).
    public: HashSet<String>,
    /// The module's own top-level declarations.
    own: HashMap<String, Global>,
    /// Names brought in with `import a.b.{x, y};`.
    imported: HashMap<String, Global>,
    /// Modules made reachable with `import a.b;` or `import a.b as c;`.
    aliases: HashMap<String, usize>,
    /// Every module it imports, either way; their extensions apply here
    /// (section 10.8).
    imports: HashSet<usize>,
    /// The name `std.test` is imported as, if it is.
    std_test: Option<String>,
    /// Marked `unsafe;`: it may use the C-only types (section 15.6).
    unsafe_mod: bool,
}

/// Checks a program of one file.
pub fn check_file(file: &ast::File, map: &SourceMap) -> (hir::Program, Vec<Diagnostic>) {
    check_program(
        &[Module {
            name: "main".into(),
            file,
            id: file
                .items
                .first()
                .map(|i| i.span.file)
                .or(file.imports.first().map(|i| i.span.file))
                .unwrap_or_default(),
        }],
        0,
        map,
    )
}

/// Checks a program made of modules; `start` is the one whose top-level
/// statements run (section 15.3).
pub fn check_program<'a>(
    mods: &[Module<'a>],
    start: usize,
    map: &'a SourceMap,
) -> (hir::Program, Vec<Diagnostic>) {
    check_modules(mods, Some(start), map, false)
}

/// Checks a program for `pplc test`: its `test` blocks become functions
/// that `main` runs (section 19.8). The start file, if there is one, is
/// checked but its statements do not run.
pub fn check_tests<'a>(
    mods: &[Module<'a>],
    start: Option<usize>,
    map: &'a SourceMap,
) -> (hir::Program, Vec<Diagnostic>) {
    check_modules(mods, start, map, true)
}

/// The name of the hidden class that holds module `m`'s variables. It has a
/// space, so no program can name it.
pub(crate) fn modvar_class(m: &str) -> String {
    format!("module {}", m)
}

/// Whether a class is the hidden holder of a module's variables.
pub(crate) fn is_modvar_class(name: &str) -> bool {
    name.starts_with("module ")
}

/// A copy of `file` with a hidden class first that holds its module
/// variables as static properties, or `None` when it has none. The
/// `static` items stay, to name the variables.
fn lift_module_vars(name: &str, file: &ast::File) -> Option<ast::File> {
    let vars: Vec<&ast::Member> = file
        .items
        .iter()
        .filter_map(|i| match &i.kind {
            ItemKind::Static(m) => Some(m),
            _ => None,
        })
        .collect();
    let first = vars.first()?;
    let span = first.span;
    let class = ast::ClassDecl {
        kind: ast::ClassKind::Class,
        is_abstract: false,
        is_final: true,
        name: ast::Ident {
            name: modvar_class(name),
            span: Span {
                file: span.file,
                lo: span.lo,
                hi: span.lo,
            },
        },
        type_params: vec![],
        extends: None,
        implements: vec![],
        members: vars.into_iter().cloned().collect(),
        span,
    };
    let mut out = file.clone();
    out.items.insert(
        0,
        ast::Item {
            doc: None,
            annotations: vec![],
            public: false,
            export_c: None,
            kind: ItemKind::Class(class),
            span,
        },
    );
    Some(out)
}

fn check_modules<'a>(
    mods: &[Module<'a>],
    start: Option<usize>,
    map: &'a SourceMap,
    test_mode: bool,
) -> (hir::Program, Vec<Diagnostic>) {
    let lifted: Vec<Option<ast::File>> = mods
        .iter()
        .map(|m| lift_module_vars(&m.name, m.file))
        .collect();
    let mods: Vec<Module<'_>> = mods
        .iter()
        .zip(&lifted)
        .map(|(m, l)| Module {
            name: m.name.clone(),
            file: l.as_ref().unwrap_or(m.file),
            id: m.id,
        })
        .collect();
    check_lifted(&mods, start, map, test_mode)
}

/// Lifts module variables, makes a checker and runs pass 1's `collect`
/// on every module, then hands both to `f`: for `pplc decls`.
pub(crate) fn check_modules_with<'a, R>(
    mods: &[Module<'a>],
    start: Option<usize>,
    map: &'a SourceMap,
    f: impl for<'b> FnOnce(&mut Checker<'b>, &[Module<'b>]) -> R,
) -> R {
    let lifted: Vec<Option<ast::File>> = mods
        .iter()
        .map(|m| lift_module_vars(&m.name, m.file))
        .collect();
    let mods: Vec<Module<'_>> = mods
        .iter()
        .zip(&lifted)
        .map(|(m, l)| Module {
            name: m.name.clone(),
            file: l.as_ref().unwrap_or(m.file),
            id: m.id,
        })
        .collect();
    let mut c = Checker::start(&mods, start, map, false);
    f(&mut c, &mods)
}

fn check_lifted<'a>(
    mods: &[Module<'a>],
    start: Option<usize>,
    map: &'a SourceMap,
    test_mode: bool,
) -> (hir::Program, Vec<Diagnostic>) {
    let mut c = Checker::start(mods, start, map, test_mode);
    c.lockresult = c.builtin_lockresult();
    let index_error = c.index_error;
    let key_error = c.key_error;
    c.resolve_imports(mods);
    c.resolve_declarations();
    check_lifted_rest(c, mods, start, map, test_mode, index_error, key_error)
}

impl<'a> Checker<'a> {
    /// A checker for these modules, with the built-in errors declared and
    /// pass 1's `collect` run on every module.
    fn start(
        mods: &[Module<'a>],
        start: Option<usize>,
        map: &'a SourceMap,
        test_mode: bool,
    ) -> Checker<'a> {
        let mut c = Checker {
            test_mode,
            tests: vec![],
            types: Types::new(),
            diags: vec![],
            map,
            modules: mods
                .iter()
                .map(|m| ModScope {
                    name: m.name.clone(),
                    unsafe_mod: m.file.unsafe_mod.is_some(),
                    ..ModScope::default()
                })
                .collect(),
            file_mod: HashMap::new(),
            cur_mod: start.unwrap_or(0),
            builtins: HashMap::new(),
            aliases: vec![],
            records: vec![],
            record_ast: vec![],
            record_base: 2,
            index_error: RecordId(0),
            lockresult: EnumId(0),
            key_error: RecordId(1),
            enums: vec![],
            enum_ast: vec![],
            consts: vec![],
            const_ast: vec![],
            embed_ann: HashMap::new(),
            embedded: vec![],
            sigs: vec![],
            fn_ast: vec![],
            classes: vec![],
            class_info: vec![],
            ifaces: vec![],
            iface_ast: vec![],
            record_methods: vec![],
            static_inits: vec![],
            iface_sigs: vec![],
            record_method_src: vec![],
            bodies: vec![],
            kept_diags: vec![],
            generic_classes: vec![],
            generic_ifaces: vec![],
            class_insts: HashMap::new(),
            iface_insts: HashMap::new(),
            iface_scope: vec![],
            iface_inst: vec![],
            ifaces_ready: false,
            classes_ready: false,
            defaults_ready: false,
            generics: vec![],
            generic_method: HashMap::new(),
            exts: vec![],
            ext_this: None,
            ext_hidden: HashSet::new(),
            type_scope: HashMap::new(),
            insts: HashMap::new(),
            inst_depth: 0,
            index: hir::Index::default(),
            local_tys: HashMap::new(),
            extern_c: HashMap::new(),
            c_imports: HashMap::new(),
            c_import_out: HashMap::new(),
            c_headers: vec![],
            c_libraries: vec![],
            c_exports: vec![],
            export_sig: false,
            c_types_ok: false,
            record_field: false,
            variadic: HashSet::new(),
            json_cache: HashMap::new(),
            json_globals: HashMap::new(),
            sql_cache: HashMap::new(),
            json_ann: HashMap::new(),
            attr_todo: vec![],
            holds_ann: HashMap::new(),
            attr_records: HashSet::new(),
            exhaustive_enums: HashSet::new(),
            as_err: None,
            chain_hole: vec![],
            attr_vals: HashMap::new(),
            reflect: None,
            reflect_cache: HashMap::new(),
            privileged: false,
            inst_sites: vec![],
            spawning: false,
            modvars: vec![],
            made: HashMap::new(),
            failed_blocks: HashSet::new(),
        };
        for m in mods {
            c.made.extend(m.file.made.iter().map(|b| (b.span, b)));
            c.failed_blocks.extend(&m.file.failed);
        }
        let (index_error, key_error) = c.builtin_errors();
        c.index_error = index_error;
        c.key_error = key_error;
        for (i, m) in mods.iter().enumerate() {
            c.file_mod.insert(m.id, i);
        }
        for m in mods {
            c.collect(m.file);
        }
        c
    }
}

#[allow(clippy::too_many_arguments)]
fn check_lifted_rest<'a>(
    mut c: Checker<'a>,
    mods: &[Module<'a>],
    start: Option<usize>,
    map: &'a SourceMap,
    test_mode: bool,
    index_error: RecordId,
    key_error: RecordId,
) -> (hir::Program, Vec<Diagnostic>) {
    for (i, m) in mods.iter().enumerate() {
        if Some(i) == start {
            continue;
        }
        for it in &m.file.items {
            if let ItemKind::Stmt(_) = it.kind {
                c.error(
                    it.span,
                    "only the start file may contain top-level statements; this file holds declarations only (section 15.3)",
                );
                break;
            }
        }
    }
    let (fns, mut main) = c.check_bodies(start.map(|s| mods[s].file));
    let (holds, methods_of) = c.resolve_holds(&fns);
    if test_mode {
        main = hir::Body {
            locals: vec![],
            block: hir::Block::default(),
        };
    }
    c.build_index(mods);
    let mut diags = std::mem::take(&mut c.diags);
    diags.append(&mut c.kept_diags);
    let mut program = hir::Program {
        embedded: std::mem::take(&mut c.embedded),
        types: c.types,
        index_error,
        key_error,
        lockresult: c.lockresult,
        records: c.records,
        enums: c.enums,
        consts: c.consts,
        fns,
        classes: c.classes,
        ifaces: c.ifaces,
        static_inits: c.static_inits,
        main,
        main_file: start.map(|s| mods[s].id).unwrap_or_default(),
        test_mode,
        tests: std::mem::take(&mut c.tests),
        index: std::mem::take(&mut c.index),
        c_imports: std::mem::take(&mut c.c_import_out),
        c_headers: std::mem::take(&mut c.c_headers),
        c_libraries: std::mem::take(&mut c.c_libraries),
        c_exports: c.c_exports.iter().map(|x| x.0).collect(),
        lib_mode: false,
        holds,
        methods_of,
    };
    let effects = crate::effects::Effects::of(&program);
    diags.extend(crate::statics::order(&mut program, &effects));
    let setup = crate::setup::check(&program, &effects, &diags);
    diags.extend(setup);
    diags.extend(crate::ownership::check(&program, &effects, map));
    diags.extend(crate::keeps::check(&program, &effects));
    let sharing = crate::sharing::Sharing::of(&program, &effects);
    diags.extend(crate::joins::check(&program, &effects, &sharing, map));
    diags.extend(sharing.diags);
    in_order(&mut diags, map);
    (program, diags)
}

/// Puts the messages at their places in the files, in order.
fn in_order(diags: &mut Vec<Diagnostic>, map: &SourceMap) {
    for d in diags.iter_mut() {
        d.to_real(map);
    }
    diags.sort_by_key(|d| (d.span.file.0, d.span.lo, d.span.hi));
    // A mistake in a generic class that does not depend on its type
    // arguments shows up in every use: report it once.
    diags.dedup_by(|a, b| a.span == b.span && a.message == b.message);
}

impl<'a> Checker<'a> {
    pub fn error(&mut self, span: Span, msg: impl Into<String>) {
        self.diags.push(Diagnostic::error(span, msg));
    }

    pub fn unsupported(&mut self, span: Span, what: &str) {
        self.error(
            span,
            format!(
                "{} {} not supported by this compiler yet",
                what,
                if what.ends_with('s') { "are" } else { "is" }
            ),
        );
    }

    // ------------------------------------------------------------ pass 1

    fn declare(&mut self, name: &ast::Ident, g: Global) {
        let m = self.mod_of(name.span);
        if let Some(_old) = self.modules[m].own.get(&name.name) {
            self.error(
                name.span,
                format!("`{}` is already declared in this module", name.name),
            );
            return;
        }
        if BUILTIN_NAMES.contains(&name.name.as_str()) || primitive(&name.name).is_some() {
            self.error(
                name.span,
                format!(
                    "`{}` is a built-in name and cannot be declared again",
                    name.name
                ),
            );
            return;
        }
        self.modules[m].own.insert(name.name.clone(), g);
    }

    /// `index_error` and `key_error` (section 7.8), declared before the
    /// file's own names.
    fn builtin_errors(&mut self) -> (RecordId, RecordId) {
        let span = Span {
            file: Default::default(),
            lo: 0,
            hi: 0,
        };
        let mut ids = vec![];
        for (name, extra) in [
            ("index_error", &["index", "length"][..]),
            ("key_error", &[][..]),
        ] {
            let (id, _) = self.types.add_record(name, true);
            let mut fields = vec![];
            for (n, t) in [
                ("message", Types::STRING),
                ("cause", Types::STRING),
                ("file", Types::STRING),
                ("line", Types::INT),
                ("function", Types::STRING),
            ] {
                fields.push(hir::Field {
                    name: n.into(),
                    ty: t,
                    default: None,
                    readonly: false,
                    lent: false,
                    span,
                });
            }
            for n in extra {
                fields.push(hir::Field {
                    name: (*n).into(),
                    ty: Types::INT,
                    default: None,
                    readonly: false,
                    lent: false,
                    span,
                });
            }
            self.records.push(hir::Record {
                name: name.into(),
                is_error: true,
                fields,
                span,
                compare: None,
            });
            self.record_methods.push(HashMap::new());
            self.builtins.insert(name.into(), Global::Record(id));
            ids.push(id);
        }
        (ids[0], ids[1])
    }

    /// `enum lockresult { acquired, busy, timed_out }` (section 11.5),
    /// after the files' own enums.
    fn builtin_lockresult(&mut self) -> EnumId {
        let (id, _) = self.types.add_enum("lockresult");
        self.enums.push(hir::Enum {
            name: "lockresult".into(),
            backing: None,
            cases: ["acquired", "busy", "timed_out"]
                .iter()
                .map(|n| hir::EnumCase {
                    name: (*n).into(),
                    value: None,
                })
                .collect(),
            span: Span::default(),
        });
        self.builtins.insert("lockresult".into(), Global::Enum(id));
        id
    }

    fn collect(&mut self, file: &'a ast::File) {
        for item in &file.items {
            if item.public {
                if let Some(n) = item_name(&item.kind) {
                    let m = self.mod_of(n.span);
                    self.modules[m].public.insert(n.name.clone());
                }
            }
            let typed = matches!(item.kind, ItemKind::Record(_) | ItemKind::Class(_));
            for a in &item.annotations {
                let n = a.name.to_string();
                self.positional_arg(a, &n);
                if n.starts_with("json.") {
                    if typed {
                        self.check_json_ann(a, false);
                    } else {
                        self.error(
                            a.span,
                            "`std.json` annotations go on fields, records and classes",
                        );
                    }
                } else if n == "holds" {
                    match &item.kind {
                        ItemKind::Fn(f) if f.type_params.is_empty() => {
                            self.holds_ann.entry(f.name.span).or_default().push(a)
                        }
                        ItemKind::Fn(_) => {
                            self.unsupported(a.span, "`@holds` on generic functions")
                        }
                        _ => self.error(
                            a.span,
                            "`@holds` goes on functions and methods (section 9.6)",
                        ),
                    }
                } else if n == "embed" {
                    match &item.kind {
                        ItemKind::Const(k) => {
                            self.embed_ann.insert(k.name.span, a);
                        }
                        _ => self.error(a.span, "`@embed` goes on a `const` with no value (section 13.1)"),
                    }
                } else if n == "exhaustive" {
                    if !matches!(item.kind, ItemKind::Enum(_)) {
                        self.error(a.span, "`@exhaustive` goes on enums (section 3.5)");
                    } else if a.args.is_some() {
                        self.error(a.span, "`@exhaustive` takes no arguments (section 3.5)");
                    }
                } else if n != "checked" {
                    // A user-defined attribute (section 4.8).
                    self.attr_todo.push(a);
                }
            }
            if let Some(n) = item_name(&item.kind) {
                self.json_ann.insert(n.span, &item.annotations);
            }
            let members = match &item.kind {
                ItemKind::Record(r) => {
                    self.json_ann.insert(r.name.span, &item.annotations);
                    Some(&r.members)
                }
                ItemKind::Class(c) => {
                    self.json_ann.insert(c.name.span, &item.annotations);
                    Some(&c.members)
                }
                ItemKind::Interface(i) => Some(&i.methods),
                _ => None,
            };
            for m in members.into_iter().flatten() {
                for a in &m.annotations {
                    let n = a.name.to_string();
                    self.positional_arg(a, &n);
                    if n == "holds" {
                        match &m.kind {
                            MemberKind::Method(d)
                                if d.type_params.is_empty()
                                    && !matches!(item.kind, ItemKind::Interface(_)) =>
                            {
                                self.holds_ann.entry(d.name.span).or_default().push(a)
                            }
                            MemberKind::Method(d) if !d.type_params.is_empty() => {
                                self.unsupported(a.span, "`@holds` on generic methods")
                            }
                            MemberKind::Method(_) => {
                                self.unsupported(a.span, "`@holds` on interface methods")
                            }
                            _ => self.error(
                                a.span,
                                "`@holds` goes on functions and methods (section 9.6)",
                            ),
                        }
                        continue;
                    }
                    if n == "exhaustive" {
                        self.error(a.span, "`@exhaustive` goes on enums (section 3.5)");
                        continue;
                    }
                    if n == "embed" {
                        match &m.kind {
                            MemberKind::Const(k) => {
                                self.embed_ann.insert(k.name.span, a);
                            }
                            _ => self.error(a.span, "`@embed` goes on a `const` with no value (section 13.1)"),
                        }
                        continue;
                    }
                    if !n.starts_with("json.") && n != "checked" {
                        self.attr_todo.push(a);
                    }
                    if a.name.to_string().starts_with("json.") {
                        if matches!(m.kind, MemberKind::Field { .. }) {
                            self.check_json_ann(a, true);
                        } else {
                            self.error(
                                a.span,
                                "`std.json` annotations go on fields, records and classes",
                            );
                        }
                    }
                }
            }
            match &item.kind {
                ItemKind::Fn(f) => {
                    if let (Some(sp), false) = (item.export_c, f.type_params.is_empty()) {
                        self.error(
                            sp,
                            "a function exported to C has no type parameters: C has one copy of each function",
                        );
                    }
                    if !f.type_params.is_empty() {
                        let g = self.generics.len();
                        self.generics.push(generics::GenericFn::new(f));
                        self.declare(&f.name, Global::Generic(g));
                        continue;
                    }
                    let id = self.add_fn(FnSrc::Plain(f), f.name.name.clone());
                    self.declare(&f.name, Global::Fn(id));
                    if let Some(sp) = item.export_c {
                        self.c_exports.push((id, sp));
                    }
                }
                ItemKind::Record(r) => {
                    if !r.type_params.is_empty() {
                        self.unsupported(r.name.span, "generic records");
                        continue;
                    }
                    let is_error = r.kind == ast::RecordKind::Error;
                    let (id, _) = self.types.add_record(&r.name.name, is_error);
                    if r.kind == ast::RecordKind::Attribute {
                        if r.name.name == "checked" || r.name.name == "holds" || r.name.name == "exhaustive" || r.name.name == "embed" {
                            self.error(r.name.span, format!("`{}` is a compiler annotation, so no attribute may use the name (section 4.8)", r.name.name));
                        }
                        self.attr_records.insert(id);
                    }
                    self.record_ast.push(r);
                    self.records.push(hir::Record {
                        name: r.name.name.clone(),
                        is_error,
                        fields: vec![],
                        span: r.span,
                        compare: None,
                    });
                    self.record_methods.push(HashMap::new());
                    self.declare(&r.name, Global::Record(id));
                    self.collect_record_methods(r, id);
                }
                ItemKind::Enum(e) => {
                    let (id, _) = self.types.add_enum(&e.name.name);
                    if item.annotations.iter().any(|a| a.name.to_string() == "exhaustive") {
                        self.exhaustive_enums.insert(self.enums.len() as u32);
                    }
                    self.enum_ast.push(e);
                    self.enums.push(hir::Enum {
                        name: e.name.name.clone(),
                        backing: None,
                        cases: vec![],
                        span: e.span,
                    });
                    self.declare(&e.name, Global::Enum(id));
                }
                ItemKind::Const(k) => {
                    let id = ConstId(self.const_ast.len() as u32);
                    self.const_ast.push(k);
                    self.consts.push(hir::Const {
                        name: k.name.name.clone(),
                        ty: Types::UNKNOWN,
                        value: hir::Expr {
                            kind: hir::ExprKind::Bool(false),
                            ty: Types::UNKNOWN,
                            span: k.span,
                        },
                        span: k.span,
                    });
                    self.declare(&k.name, Global::Const(id));
                }
                ItemKind::TypeAlias(t) => {
                    let id = self.aliases.len();
                    self.aliases.push(AliasInfo {
                        ast: AliasSrc::Alias(t),
                        ty: None,
                        resolving: false,
                    });
                    self.declare(&t.name, Global::Alias(id));
                }
                ItemKind::Class(c) => self.collect_class(c),
                ItemKind::Interface(i) => self.collect_iface(i),
                ItemKind::FnInterface(i) => {
                    let id = self.aliases.len();
                    self.aliases.push(AliasInfo {
                        ast: AliasSrc::FnIface(i),
                        ty: None,
                        resolving: false,
                    });
                    self.declare(&i.name, Global::Alias(id));
                }
                ItemKind::Extern(x) => {
                    // The standard library's own C functions (section 19).
                    let m = self.mod_of(item.span);
                    let module = self.modules[m].name.clone();
                    if !module.starts_with("std.") || x.library.is_some() || x.header.is_some() {
                        // A program's C functions (section 15.6).
                        self.collect_extern_c(item, x);
                        continue;
                    }
                    for f in &x.fns {
                        let id = self.add_fn(FnSrc::Plain(&f.decl), f.decl.name.name.clone());
                        self.declare(&f.decl.name, Global::Fn(id));
                        let c = format!("pplx_{}_{}", module.replace('.', "_"), f.decl.name.name);
                        self.extern_c.insert(id.0 as usize, c);
                        if item.public {
                            self.modules[m].public.insert(f.decl.name.name.clone());
                        }
                    }
                }
                ItemKind::Extend(x) => self.collect_extend(x),
                ItemKind::Test(t) => {
                    // Compiled only by `pplc test` (section 19.8).
                    if self.test_mode {
                        let id = self.add_fn(FnSrc::Test(t), format!("test \"{}\"", t.name));
                        self.sigs[id.0 as usize].ret =
                            self.types.union(&[Types::VOID, Types::ERROR]);
                        self.tests.push(hir::TestCase {
                            name: t.name.clone(),
                            func: id,
                            span: item.span,
                        });
                    }
                }
                ItemKind::Static(mem) => {
                    let MemberKind::Field { name, .. } = &mem.kind else {
                        continue;
                    };
                    let m = self.mod_of(item.span);
                    let holder = modvar_class(&self.modules[m].name);
                    if let Some(Global::Class(c)) = self.modules[m].own.get(&holder).copied() {
                        let i = self.modvars.len();
                        self.modvars.push((c, name.clone()));
                        self.declare(name, Global::ModVar(i));
                    }
                }
                ItemKind::Stmt(_) => {}
            }
        }
    }

    // ------------------------------------------------------------ types

    /// The type an `ast::Type` names.
    pub fn resolve_ty(&mut self, t: &ast::Type) -> TyId {
        let ty = self.resolve_ty_inner(t);
        // `T|void` only as `!void` (section 3.4).
        if self.types.is_union(ty) && self.types.contains(ty, Types::VOID) {
            let ok = self
                .types
                .members(ty)
                .iter()
                .all(|&m| m == Types::VOID || self.types.is_error_member(m));
            if !ok {
                self.error(
                    t.span,
                    "`void` may only be combined with errors, as in `!void`",
                );
                return Types::UNKNOWN;
            }
        }
        if self.c_nested(ty) {
            self.error(
                t.span,
                "`cstring` and `cpointer` stand on their own: they cannot go inside a collection, union or other type (section 15.6)",
            );
            return Types::UNKNOWN;
        }
        ty
    }

    fn resolve_ty_inner(&mut self, t: &ast::Type) -> TyId {
        let old = self.enter_mod(t.span);
        let ty = self.resolve_ty_here(t);
        self.cur_mod = old;
        ty
    }

    fn resolve_ty_here(&mut self, t: &ast::Type) -> TyId {
        match &t.kind {
            TypeKind::Named { name, args } => {
                let qualified;
                let n = if name.parts.len() == 2 && self.is_module_alias(&name.parts[0].name) {
                    // `b.user`: type `user` of the module imported as `b`.
                    qualified = name.to_string();
                    if self.global(&qualified).is_none() {
                        self.error(
                            name.span,
                            format!(
                                "module `{}` has no type `{}`",
                                name.parts[0].name, name.parts[1].name
                            ),
                        );
                        return Types::UNKNOWN;
                    }
                    &qualified
                } else if name.parts.len() > 1 {
                    self.error(
                        name.span,
                        format!(
                            "unknown type `{}`; to use a type from another module, import the module and write `module.type`",
                            name.to_string()
                        ),
                    );
                    return Types::UNKNOWN;
                } else {
                    &name.parts[0].name
                };
                if let Some(&t) = self.type_scope.get(n) {
                    if !args.is_empty() {
                        self.error(
                            name.span,
                            format!("type parameter `{}` takes no type arguments", n),
                        );
                    }
                    return t;
                }
                if matches!(n.as_str(), "array" | "map" | "set") && self.global(n).is_none() {
                    return self.collection_ty(n, args, t.span);
                }
                if matches!(n.as_str(), "thread" | "atomic" | "channel") && self.global(n).is_none()
                {
                    return self.handle_ty(n, args, t.span);
                }
                if n == "type" && self.global(n).is_none() {
                    // `type<T>`: a class, record or enum named as a value.
                    if args.len() != 1 {
                        self.error(t.span, "`type<…>` takes one type argument");
                        return Types::UNKNOWN;
                    }
                    let inner = self.resolve_ty(&args[0]);
                    if inner == Types::UNKNOWN {
                        return inner;
                    }
                    return self.types.type_of(inner);
                }
                match self.global(n) {
                    Some(Global::GenericClass(g)) if !args.is_empty() => {
                        return self.generic_type(g, false, args, t.span);
                    }
                    Some(Global::GenericIface(g)) if !args.is_empty() => {
                        return self.generic_type(g, true, args, t.span);
                    }
                    Some(Global::GenericClass(_) | Global::GenericIface(_)) => {
                        self.error(
                            name.span,
                            format!(
                                "`{}` is generic; write `{}<…>` with its type arguments",
                                n, n
                            ),
                        );
                        return Types::UNKNOWN;
                    }
                    Some(
                        Global::Class(_)
                        | Global::Iface(_)
                        | Global::Record(_)
                        | Global::Enum(_)
                        | Global::Alias(_),
                    ) if !args.is_empty() => {
                        self.error(
                            name.span,
                            format!("`{}` is not generic, so it takes no type arguments", n),
                        );
                        return Types::UNKNOWN;
                    }
                    _ => {}
                }
                if !args.is_empty() {
                    self.unsupported(t.span, "generic types");
                    return Types::UNKNOWN;
                }
                if let Some(p) = primitive(n) {
                    return match p {
                        Prim::Int(i) => self.types.int(i),
                        Prim::Float(f) => self.types.float(f),
                        Prim::Other(id) => id,
                    };
                }
                if self.global(n).is_none() {
                    if let Some(ct) = self.c_type_id(n) {
                        self.c_type_named(n, name.span);
                        return ct;
                    }
                }
                match self.global(n) {
                    Some(Global::Record(r)) => self.types.record_ty(r),
                    Some(Global::Enum(e)) => self.types.enum_ty(e),
                    Some(Global::Alias(a)) => self.resolve_alias(a, t.span),
                    Some(Global::Class(c)) => self.types.class_ty(c),
                    Some(Global::Iface(i)) => self.types.iface_ty(i),
                    Some(_) => {
                        self.error(name.span, format!("`{}` is not a type", n));
                        Types::UNKNOWN
                    }
                    None => {
                        if matches!(n.as_str(), "array" | "map" | "set") {
                            self.unsupported(t.span, "collections");
                        } else if n == "type" {
                            self.unsupported(t.span, "class values");
                        } else {
                            self.error(name.span, format!("unknown type `{}`", n));
                        }
                        Types::UNKNOWN
                    }
                }
            }
            TypeKind::Union(members) => {
                let ms: Vec<TyId> = members.iter().map(|m| self.resolve_ty_inner(m)).collect();
                self.types.union(&ms)
            }
            TypeKind::Prefixed(p, inner) => {
                let i = self.resolve_ty_inner(inner);
                let extra: &[TyId] = match p {
                    TypePrefix::Nullable => &[Types::NULL],
                    TypePrefix::Optional => &[Types::NULL, Types::UNDEFINED],
                    TypePrefix::Fallible => &[Types::ERROR],
                    TypePrefix::Any => &[Types::NULL, Types::UNDEFINED, Types::ERROR],
                };
                let mut ms = vec![i];
                ms.extend_from_slice(extra);
                self.types.union(&ms)
            }
            TypeKind::Paren(inner) => self.resolve_ty_inner(inner),
            TypeKind::Null => Types::NULL,
            TypeKind::Undefined => Types::UNDEFINED,
            TypeKind::Error => Types::ERROR,
            TypeKind::Void => Types::VOID,
            TypeKind::Fn { params, ret } => {
                let ps: Vec<TyId> = params.iter().map(|p| self.resolve_ty(p)).collect();
                let r = self.resolve_ty(ret);
                if ps.contains(&Types::VOID) {
                    self.error(t.span, "a parameter cannot have type `void`");
                }
                self.types.func(ps, r)
            }
            TypeKind::Fixed { elem, len } => {
                let e = self.resolve_ty_inner(elem);
                let n = match len {
                    ast::ArrayLen::Int(n) => Some(*n as i128),
                    ast::ArrayLen::Const(q) => {
                        let name = q.to_string();
                        match self.global(&name) {
                            Some(Global::Const(c)) => match self.fold_const(c) {
                                Some(hir::ConstValue::Int(v)) => Some(v),
                                _ => {
                                    self.error(t.span, format!("the length of a fixed-size array must be an integer constant; `{}` is not", name));
                                    return Types::UNKNOWN;
                                }
                            },
                            _ => {
                                self.error(t.span, format!("unknown constant `{}`", name));
                                return Types::UNKNOWN;
                            }
                        }
                    }
                };
                match n {
                    Some(n) if n >= 1 && n <= u32::MAX as i128 => {
                        if e == Types::UNKNOWN {
                            return e;
                        }
                        self.fixed_elem_ok(e, t.span);
                        self.types.fixed(e, n as u64)
                    }
                    _ => {
                        self.error(
                            t.span,
                            "a fixed-size array holds at least 1 element (section 9.1)",
                        );
                        Types::UNKNOWN
                    }
                }
            }
            TypeKind::Elided => Types::UNKNOWN,
        }
    }

    /// `thread<T>`, `atomic<T>` and `channel<T>` (section 11).
    fn handle_ty(&mut self, n: &str, args: &[ast::Type], span: Span) -> TyId {
        if args.len() != 1 {
            self.error(span, format!("`{}` takes one type argument: `{}<T>`", n, n));
            return Types::UNKNOWN;
        }
        let inner = self.resolve_ty(&args[0]);
        if inner == Types::UNKNOWN {
            return inner;
        }
        let h = match n {
            "thread" => Handle::Thread,
            "atomic" => Handle::Atomic,
            _ => Handle::Channel,
        };
        match h {
            Handle::Atomic => {
                if !matches!(self.types.get(inner), Ty::Int(_) | Ty::Bool) {
                    let s = self.types.show(inner);
                    self.error(
                        args[0].span,
                        format!(
                            "`atomic<T>` holds an integer type or `bool`, not `{}` (section 11.6)",
                            s
                        ),
                    );
                    return Types::UNKNOWN;
                }
            }
            Handle::Channel => {
                if inner == Types::VOID || inner == Types::NEVER {
                    self.error(args[0].span, "a channel cannot carry `void`");
                    return Types::UNKNOWN;
                }
                if self.types.holds_resource(inner)
                    || self.types.resource_inside(inner)
                    || self.types.handle_of(inner).is_some()
                    || self.types.joins(inner)
                {
                    let s = self.types.show(inner);
                    self.error(
                        args[0].span,
                        format!("a channel carries copied values, so it cannot carry `{}` (section 11.7)", s),
                    );
                    return Types::UNKNOWN;
                }
            }
            _ => {
                if inner == Types::NEVER {
                    self.error(
                        args[0].span,
                        "write `thread<void>` for a thread with no result",
                    );
                    return Types::UNKNOWN;
                }
            }
        }
        self.types.handle(h, inner)
    }

    /// `shared T` for a variable, parameter or field (section 11.4).
    pub(crate) fn shared_ty(&mut self, t: TyId, span: Span) -> TyId {
        if t == Types::UNKNOWN {
            return t;
        }
        if t == Types::VOID || t == Types::NEVER {
            self.error(span, "`shared` data needs a type with values");
            return Types::UNKNOWN;
        }
        if self.types.handle_of(t).is_some() || self.types.joins(t) {
            let s = self.types.show(t);
            self.error(
                span,
                format!("`{}` is already safe to use from several threads, so it is not marked `shared` (section 11.4)", s),
            );
            return Types::UNKNOWN;
        }
        self.types.handle(Handle::Shared, t)
    }

    /// `array<T>`, `map<K, V>` and `set<T>` (section 3.7).
    fn collection_ty(&mut self, n: &str, args: &[ast::Type], span: Span) -> TyId {
        let want = if n == "map" { 2 } else { 1 };
        if args.len() != want {
            let form = match n {
                "map" => "map<K, V>",
                "set" => "set<T>",
                _ => "array<T>",
            };
            self.error(
                span,
                format!(
                    "`{}` takes {} type argument{}: `{}`",
                    n,
                    want,
                    if want == 1 { "" } else { "s" },
                    form
                ),
            );
            return Types::UNKNOWN;
        }
        let tys: Vec<TyId> = args.iter().map(|a| self.resolve_ty(a)).collect();
        if tys.contains(&Types::UNKNOWN) {
            return Types::UNKNOWN;
        }
        for (i, &t) in tys.iter().enumerate() {
            if t == Types::VOID || t == Types::NEVER {
                self.error(args[i].span, "a collection cannot hold `void`");
                return Types::UNKNOWN;
            }
            if matches!(self.types.get(t), Ty::Fixed(..)) {
                self.error(
                    args[i].span,
                    "a fixed-size array may only be a record field; use `array<T>` here",
                );
                return Types::UNKNOWN;
            }
        }
        match n {
            "array" => self.types.array(tys[0]),
            "set" => {
                if !self.key_ty_ok(tys[0]) {
                    let s = self.types.show(tys[0]);
                    self.error(args[0].span, format!("set elements must be primitives, enums or records, not `{}` (section 3.7)", s));
                    return Types::UNKNOWN;
                }
                self.types.set(tys[0])
            }
            _ => {
                if !self.key_ty_ok(tys[0]) {
                    let s = self.types.show(tys[0]);
                    self.error(
                        args[0].span,
                        format!(
                            "map keys must be primitives, enums or records, not `{}` (section 3.7)",
                            s
                        ),
                    );
                    return Types::UNKNOWN;
                }
                self.types.map(tys[0], tys[1])
            }
        }
    }

    /// Map keys and set elements: primitives, enums and records (section 3.7).
    pub(crate) fn key_ty_ok(&self, t: TyId) -> bool {
        match self.types.get(t) {
            Ty::Bool | Ty::Int(_) | Ty::String | Ty::Bytes | Ty::Duration | Ty::Enum(_) => true,
            Ty::Record(r) => !self.records[r.0 as usize].is_error,
            // Floats are allowed as keys only as the user's choice of a
            // primitive; NaN never finds itself.
            Ty::Float(_) => true,
            // In a generic signature: checked for each use, in
            // `instantiate`.
            Ty::Param(_) => true,
            _ => false,
        }
    }

    /// A map key or set element type in `t` that may not be one.
    pub(crate) fn bad_key(&self, t: TyId) -> Option<TyId> {
        match self.types.get(t) {
            Ty::Map(k, v) => {
                if !self.key_ty_ok(*k) {
                    return Some(*k);
                }
                self.bad_key(*v)
            }
            Ty::Set(e) => {
                if !self.key_ty_ok(*e) {
                    return Some(*e);
                }
                None
            }
            Ty::Array(e) | Ty::Fixed(e, _) | Ty::TypeOf(e) | Ty::Handle(_, e) => self.bad_key(*e),
            Ty::Func(ps, r, _) => ps
                .iter()
                .find_map(|&p| self.bad_key(p))
                .or_else(|| self.bad_key(*r)),
            Ty::Union(ms) => ms.iter().find_map(|&m| self.bad_key(m)),
            _ => None,
        }
    }

    fn resolve_alias(&mut self, a: usize, use_span: Span) -> TyId {
        if let Some(t) = self.aliases[a].ty {
            return t;
        }
        if self.aliases[a].resolving {
            let name = self.aliases[a].ast.name().name.clone();
            self.error(use_span, format!("type alias `{}` refers to itself", name));
            self.aliases[a].ty = Some(Types::UNKNOWN);
            return Types::UNKNOWN;
        }
        self.aliases[a].resolving = true;
        let t = match self.aliases[a].ast {
            AliasSrc::Alias(ast) => self.resolve_ty(&ast.ty),
            AliasSrc::FnIface(f) => {
                if !f.type_params.is_empty() {
                    self.unsupported(f.name.span, "generic function interfaces");
                }
                let mut ps = vec![];
                for p in &f.params {
                    ps.push(self.param_ty(p));
                    if p.default.is_some() {
                        self.error(p.span, "a function interface's parameters have no defaults");
                    }
                }
                let ret = match &f.ret {
                    Some(t) => self.resolve_ty(t),
                    None => Types::VOID,
                };
                // `interface logger(string ...parts);` (section 10.5).
                let v = f.params.last().is_some_and(|p| p.variadic);
                for p in f.params.iter().rev().skip(1).filter(|p| p.variadic) {
                    self.error(p.span, "a variadic parameter comes last (section 10.1)");
                }
                self.types.vfunc(ps, ret, v)
            }
        };
        self.aliases[a].resolving = false;
        self.aliases[a].ty = Some(t);
        t
    }

    // ------------------------------------------------------------ pass 2

    fn resolve_declarations(&mut self) {
        for a in 0..self.aliases.len() {
            let span = self.aliases[a].ast.span();
            self.resolve_alias(a, span);
        }
        for i in 0..self.record_ast.len() {
            self.resolve_record_fields(i);
        }
        self.check_record_cycles();
        for i in 0..self.enum_ast.len() {
            self.resolve_enum(i);
        }
        for i in 0..self.const_ast.len() {
            let k = self.const_ast[i];
            let ty = self.resolve_ty(&k.ty);
            self.consts[i].ty = ty;
        }
        // Before any signature: a parameter of a resource interface takes
        // `move`.
        self.mark_resource_ifaces();
        self.resolve_exts();
        // A class's methods are resolved with the class (`resolve_class`).
        for i in 0..self.fn_ast.len() {
            match self.fn_ast[i] {
                FnSrc::Plain(_)
                | FnSrc::Ext { .. }
                | FnSrc::Method {
                    owner: Owner::Record(_),
                    ..
                } => self.resolve_fn_sig(i),
                _ => {}
            }
        }
        self.check_c_imports();
        self.check_c_exports();
        self.resolve_generic_sigs();
        self.resolve_generic_type_params();
        self.resolve_ifaces();
        self.ifaces_ready = true;
        let mut i = 0;
        while i < self.class_info.len() {
            self.resolve_class(ClassId(i as u32));
            i += 1;
        }
        self.classes_ready = true;
        self.record_method_tables();
        self.record_compares();
        self.ext_hidden_warnings();
    }

    /// The parameter and return types of `fn_ast[i]`.
    pub(crate) fn resolve_fn_sig(&mut self, i: usize) {
        let f = match self.fn_ast[i] {
            FnSrc::Plain(f) | FnSrc::Method { decl: f, .. } | FnSrc::Ext { decl: f, .. } => f,
            _ => return,
        };
        if let Some(&g) = self.generic_method.get(&i) {
            self.resolve_generic_sig(g);
            return;
        }
        self.c_types_ok = self.c_imports.contains_key(&i);
        self.export_sig = self.c_exports.iter().any(|x| x.0 .0 as usize == i);
        let ret = match &f.ret {
            Some(t) => self.resolve_ty(t),
            None => Types::VOID,
        };
        let mut params = vec![];
        for p in &f.params {
            let ty = self.param_ty(p);
            if params.iter().any(|q: &ParamSig| q.name == p.name.name) {
                self.error(
                    p.name.span,
                    format!("parameter `{}` is declared twice", p.name.name),
                );
            }
            if p.variadic {
                if p.default.is_some() {
                    self.error(
                        p.span,
                        "a variadic parameter has no default; it is empty when no values are given",
                    );
                } else if !std::ptr::eq(p, f.params.last().unwrap()) {
                    self.error(p.span, "a variadic parameter comes last (section 10.1)");
                } else {
                    self.variadic.insert(i);
                }
            }
            params.push(ParamSig {
                name: p.name.name.clone(),
                ty,
                default: None,
                moved: p.modifiers.has(Modifier::Move),
            });
        }
        self.c_types_ok = false;
        self.export_sig = false;
        self.sigs[i].ret = ret;
        self.sigs[i].params = params;
    }

    /// A new function, numbered after the others; its signature is filled
    /// in when its declaration is resolved.
    pub(crate) fn add_fn(&mut self, src: FnSrc<'a>, name: String) -> FnId {
        let id = FnId(self.sigs.len() as u32);
        self.fn_ast.push(src);
        self.bodies.push(None);
        self.sigs.push(FnSig {
            name,
            params: vec![],
            ret: Types::VOID,
        });
        if let FnSrc::Method { decl, .. } = src {
            if !decl.type_params.is_empty() {
                self.add_generic_method(id.0 as usize, decl);
            }
        }
        id
    }

    /// The type parameters of the class or interface that owns `fn_ast[i]`
    /// stand for: empty unless it belongs to a use of a generic class.
    pub(crate) fn scope_of_fn(&self, i: usize) -> HashMap<String, TyId> {
        let c = match self.fn_ast[i] {
            FnSrc::Method {
                owner: Owner::Class(c),
                ..
            }
            | FnSrc::Ctor(c)
            | FnSrc::StaticInit(c)
            | FnSrc::Destruct(c) => c,
            _ => return HashMap::new(),
        };
        self.class_info[c.0 as usize].scope.clone()
    }

    /// Constant defaults of a function's parameters (section 13.1).
    pub(crate) fn fn_defaults(&mut self, i: usize) {
        if self.generic_method.contains_key(&i) {
            return;
        }
        let scope = self.scope_of_fn(i);
        let saved = std::mem::replace(&mut self.type_scope, scope);
        match self.fn_ast[i] {
            FnSrc::Plain(f) | FnSrc::Method { decl: f, .. } | FnSrc::Ext { decl: f, .. } => {
                for (j, p) in f.params.iter().enumerate() {
                    if let Some(d) = &p.default {
                        let ty = self.sigs[i].params[j].ty;
                        let e = self.const_expr(d, ty);
                        self.sigs[i].params[j].default = Some(e);
                    }
                }
            }
            FnSrc::Ctor(c) => self.ctor_defaults(c, i),
            FnSrc::StaticInit(_) | FnSrc::Destruct(_) | FnSrc::Test(_) | FnSrc::Done => {}
        }
        self.type_scope = saved;
    }

    /// Checks the body of `fn_ast[i]`, in the scope of its class.
    fn check_pending(&mut self, i: usize) -> hir::Function {
        let scope = self.scope_of_fn(i);
        let saved = std::mem::replace(&mut self.type_scope, scope);
        let inst = self.inst_of_fn(i);
        let saved_depth = self.inst_depth;
        let nd = self.diags.len();
        if let Some((_, depth)) = &inst {
            self.inst_depth = *depth;
        }
        let f = match self.fn_ast[i] {
            FnSrc::Plain(_) | FnSrc::Method { .. } | FnSrc::Ext { .. } => self.check_fn(i),
            FnSrc::Ctor(c) => self.check_ctor(c, FnId(i as u32)),
            FnSrc::StaticInit(c) => self.check_static_init(c, FnId(i as u32)),
            FnSrc::Destruct(c) => self.check_destruct(c, FnId(i as u32)),
            FnSrc::Test(t) => self.check_test(t, FnId(i as u32)),
            FnSrc::Done => unreachable!("made with its body"),
        };
        if let Some((c, _)) = inst {
            self.class_inst_notes(c, nd);
        }
        self.inst_depth = saved_depth;
        self.type_scope = saved;
        f
    }

    fn param_ty(&mut self, p: &ast::Param) -> TyId {
        // A C function's modifiers are checked with its block.
        let mods: &[(Modifier, Span)] = if self.c_types_ok || self.export_sig {
            &[]
        } else {
            &p.modifiers.0
        };
        for (m, sp) in mods {
            match m {
                Modifier::Move => {}
                Modifier::Shared => {}
                _ => self.error(
                    *sp,
                    format!("`{}` cannot be used on a parameter here", m.as_str()),
                ),
            }
        }
        let mut ty = self.resolve_ty(&p.ty);
        if p.variadic && self.types.holds_resource(ty) {
            self.error(p.ty.span, "a variadic parameter cannot hold resources, since an array cannot (section 10.1)");
            ty = Types::UNKNOWN;
        }
        if p.variadic && ty != Types::UNKNOWN {
            // `T ...name` is an `array<T>` inside the function (section 10.1).
            ty = self.types.array(ty);
        }
        if ty == Types::VOID {
            self.error(p.ty.span, "a parameter cannot have type `void`");
        }
        if p.modifiers.has(Modifier::Shared) {
            ty = self.shared_ty(ty, p.ty.span);
        } else if self.types.joins(ty) {
            self.error(
                p.ty.span,
                "a thread cannot be passed to a function; wait for it where it was started, or return it (section 11.3)",
            );
        }
        if let Some((_, sp)) = p.modifiers.0.iter().find(|(m, _)| *m == Modifier::Move) {
            if ty != Types::UNKNOWN && !self.types.holds_resource(ty) {
                self.error(
                    *sp,
                    "`move` is only for parameters that take a resource (section 9.6)",
                );
            }
        }
        ty
    }

    fn resolve_record_fields(&mut self, i: usize) {
        let r = self.record_ast[i];
        let mut fields: Vec<hir::Field> = vec![];
        if self.records[i + self.record_base].is_error {
            let builtin = [
                ("message", Types::STRING),
                ("cause", Types::STRING),
                ("file", Types::STRING),
                ("line", Types::INT),
                ("function", Types::STRING),
            ];
            for (n, t) in builtin {
                fields.push(hir::Field {
                    name: n.into(),
                    ty: t,
                    default: None,
                    readonly: false,
                    lent: false,
                    span: r.name.span,
                });
            }
        }
        for m in &r.members {
            match &m.kind {
                MemberKind::Field { ty, name, .. } => {
                    for (md, sp) in &m.modifiers.0 {
                        if *md != Modifier::Readonly {
                            self.error(
                                *sp,
                                format!("`{}` cannot be used on a record field", md.as_str()),
                            );
                        }
                    }
                    self.record_field = true;
                    let t = self.resolve_ty(ty);
                    self.record_field = false;
                    self.check_record_field_ty(t, ty.span);
                    let is_error = self.records[i + self.record_base].is_error;
                    if is_error && name.name == "cause" {
                        // An error record may declare its own `cause` (section 8.1).
                        fields[1].ty = t;
                        fields[1].span = name.span;
                        continue;
                    }
                    if is_error && hir::ERROR_FIELDS.contains(&name.name.as_str()) {
                        self.error(
                            name.span,
                            format!("`{}` is a field every error record already has", name.name),
                        );
                        continue;
                    }
                    if fields.iter().any(|f| f.name == name.name) {
                        self.error(
                            name.span,
                            format!("field `{}` is declared twice", name.name),
                        );
                        continue;
                    }
                    fields.push(hir::Field {
                        name: name.name.clone(),
                        ty: t,
                        default: None,
                        readonly: m.modifiers.has(Modifier::Readonly),
                        lent: false,
                        span: name.span,
                    });
                }
                MemberKind::Method(_) => {}
                MemberKind::Construct { .. } => self.unsupported(m.span, "record constructors"),
                MemberKind::Use(_) => self.error(
                    m.span,
                    "a DSL block after `use` needs a plugin that makes members, which this compiler does not support yet; a block is only a value (section 14.5)",
                ),
                _ => self.error(
                    m.span,
                    "a record may only hold fields, methods, a constructor and `use` blocks",
                ),
            }
        }
        self.records[i + self.record_base].fields = fields;
    }

    /// `T[N]` outside a record holds primitives or records; only a resource
    /// or an `unsafe` module may hold any other type inline (section 3.7).
    /// A record field has its own check.
    fn fixed_elem_ok(&mut self, e: TyId, span: Span) {
        if self.fixed_plain(e) || self.record_field || self.in_unsafe() {
            return;
        }
        let in_resource = self.class_info.iter().any(|c| {
            let d = c.ast.span;
            c.ast.kind == ast::ClassKind::Resource
                && d.file == span.file
                && d.lo <= span.lo
                && span.hi <= d.hi
        });
        if !in_resource {
            let s = self.types.show(e);
            self.error(
                span,
                format!("a fixed-size array holds primitives or records, not `{}`; use `array<{}>` here, or a resource or a module marked `unsafe;` (section 3.7)", s, s),
            );
        }
    }

    /// Whether `t` is a primitive, a record or a C pointer type, which a
    /// fixed-size array may hold anywhere.
    fn fixed_plain(&self, t: TyId) -> bool {
        matches!(
            self.types.get(t),
            Ty::Bool
                | Ty::Int(_)
                | Ty::Float(_)
                | Ty::String
                | Ty::Bytes
                | Ty::Duration
                | Ty::Enum(_)
                | Ty::Record(_)
                | Ty::CStr
                | Ty::CPtr
        )
    }

    /// Record fields hold primitives, enums, other records and unions of
    /// these (section 9.1).
    fn check_record_field_ty(&mut self, t: TyId, span: Span) {
        if let Ty::Fixed(e, _) = *self.types.get(t) {
            if self.types.is_error_record(e) {
                let s = self.types.show(e);
                self.error(
                    span,
                    format!(
                        "a fixed-size array in a record cannot hold the error record `{}`",
                        s
                    ),
                );
                return;
            }
            if !matches!(
                self.types.get(e),
                Ty::Bool
                    | Ty::Int(_)
                    | Ty::Float(_)
                    | Ty::String
                    | Ty::Bytes
                    | Ty::Duration
                    | Ty::Enum(_)
                    | Ty::Record(_)
            ) {
                let s = self.types.show(e);
                self.error(
                    span,
                    format!(
                        "a fixed-size array in a record holds primitives or records, not `{}` (section 9.1)",
                        s
                    ),
                );
            }
            return;
        }
        for m in self.types.members(t) {
            // Collections are values that copy lazily, so a record that
            // holds one is still a value.
            // Its items follow the same rules as a field, so a record never
            // reaches an object or a resource.
            match self.types.get(m).clone() {
                Ty::Array(e) | Ty::Set(e) => {
                    self.check_record_field_ty(e, span);
                    continue;
                }
                Ty::Map(k, v) => {
                    self.check_record_field_ty(k, span);
                    self.check_record_field_ty(v, span);
                    continue;
                }
                _ => {}
            }
            if matches!(self.types.get(m), Ty::Fixed(..)) {
                self.error(span, "a fixed-size array cannot be part of a union");
                return;
            }
            if m == Types::VOID || m == Types::ERROR {
                let s = self.types.show(m);
                self.error(span, format!("a record field cannot hold `{}`", s));
            }
            if matches!(self.types.get(m), Ty::Func(..)) {
                self.error(
                    span,
                    "a record field cannot hold a function; records hold plain data (section 9.1)",
                );
                return;
            }
            if self.types.is_object(m) {
                let s = self.types.show(m);
                self.error(span, format!("a record field cannot hold `{}`; records cannot contain class instances (section 9.1)", s));
                return;
            }
        }
    }

    fn check_record_cycles(&mut self) {
        // A record may not contain itself (section 9.1).
        let n = self.records.len();
        let mut state = vec![0u8; n]; // 0 new, 1 on the path, 2 done
        fn visit(c: &mut Checker, r: usize, state: &mut Vec<u8>, path: &mut Vec<usize>) {
            if state[r] == 2 {
                return;
            }
            if state[r] == 1 {
                let start = path.iter().position(|&x| x == r).unwrap();
                let names: Vec<String> = path[start..]
                    .iter()
                    .chain(std::iter::once(&r))
                    .map(|&x| c.records[x].name.clone())
                    .collect();
                let span = c.records[r].span;
                let msg = format!(
                    "record `{}` contains itself: {}",
                    c.records[r].name,
                    names.join(" -> ")
                );
                c.error(span, msg);
                return;
            }
            state[r] = 1;
            path.push(r);
            let inner: Vec<usize> = c.records[r]
                .fields
                .iter()
                .flat_map(|f| c.types.members(f.ty))
                .filter_map(|m| match c.types.get(m) {
                    Ty::Record(x) => Some(x.0 as usize),
                    // A fixed-size array holds its records inline.
                    Ty::Fixed(e, _) => match c.types.get(*e) {
                        Ty::Record(x) => Some(x.0 as usize),
                        _ => None,
                    },
                    _ => None,
                })
                .collect();
            for x in inner {
                visit(c, x, state, path);
            }
            path.pop();
            state[r] = 2;
        }
        for r in 0..n {
            let mut path = vec![];
            visit(self, r, &mut state, &mut path);
        }
    }

    fn resolve_enum(&mut self, i: usize) {
        let e = self.enum_ast[i];
        let backing = e.backing.as_ref().map(|t| self.resolve_ty(t));
        if let Some(b) = backing {
            if !(self.types.int_ty(b).is_some() || b == Types::STRING || b == Types::UNKNOWN) {
                let s = self.types.show(b);
                self.error(
                    e.backing.as_ref().unwrap().span,
                    format!(
                        "an enum can be backed by an integer type or `string`, not `{}`",
                        s
                    ),
                );
            }
        }
        self.enums[i].backing = backing;
        let mut cases: Vec<hir::EnumCase> = vec![];
        for c in &e.cases {
            if cases.iter().any(|x| x.name == c.name.name) {
                self.error(
                    c.name.span,
                    format!("case `{}` is declared twice", c.name.name),
                );
            }
            if c.name.name == "value" || c.name.name == "from" {
                self.error(
                    c.name.span,
                    format!("`{}` is reserved on enums (section 3.5)", c.name.name),
                );
            }
            // The values themselves come after the constants, which they
            // may name: see `check_enum_values`.
            match (&c.value, backing) {
                (Some(v), None) => {
                    self.error(v.span, "only a backed enum, such as `enum code: int { … }`, gives its cases values");
                }
                (None, Some(_)) => {
                    self.error(
                        c.name.span,
                        format!(
                            "case `{}` needs a value, since the enum is backed",
                            c.name.name
                        ),
                    );
                }
                _ => {}
            }
            cases.push(hir::EnumCase {
                name: c.name.name.clone(),
                value: None,
            });
        }
        self.enums[i].cases = cases;
    }

    // ------------------------------------------------------------ pass 3

    fn check_bodies(&mut self, file: Option<&'a ast::File>) -> (Vec<hir::Function>, hir::Body) {
        // Record field defaults, then constants, then enum case values and
        // parameter defaults: all are constant expressions (section 13.1).
        for i in 0..self.record_ast.len() {
            let r = self.record_ast[i];
            for m in &r.members {
                if let MemberKind::Field {
                    name,
                    init: Some(init),
                    ..
                } = &m.kind
                {
                    let Some(idx) = self.records[i + self.record_base]
                        .fields
                        .iter()
                        .position(|f| f.name == name.name)
                    else {
                        continue;
                    };
                    let ty = self.records[i + self.record_base].fields[idx].ty;
                    let e = self.const_expr(init, ty);
                    self.records[i + self.record_base].fields[idx].default = Some(e);
                }
            }
        }
        for i in 0..self.const_ast.len() {
            let k = self.const_ast[i];
            let ty = self.consts[i].ty;
            let e = match (self.embed_ann.get(&k.name.span).copied(), &k.value) {
                // Read after the enums' values are known, which a JSON
                // file may name.
                (Some(_), None) => continue,
                (Some(a), Some(_)) => {
                    self.error(a.span, "`@embed` goes on a `const` with no value, since the file gives the value (section 13.1)");
                    self.const_decl_value(k, ty)
                }
                (None, _) => self.const_decl_value(k, ty),
            };
            self.consts[i].value = e;
        }
        self.check_const_cycles();
        self.check_enum_values();
        for i in 0..self.const_ast.len() {
            let k = self.const_ast[i];
            if let (Some(a), None) = (self.embed_ann.get(&k.name.span).copied(), &k.value) {
                let ty = self.consts[i].ty;
                self.consts[i].value = self.embed_const(a, ty);
            }
        }
        self.check_attributes();
        for i in 0..self.fn_ast.len() {
            self.fn_defaults(i);
        }
        self.defaults_ready = true;
        self.check_pending_bodies();

        let main_stmts: Vec<&ast::Stmt> = file
            .iter()
            .flat_map(|f| f.items.iter())
            .filter_map(|it| match &it.kind {
                ItemKind::Stmt(s) => Some(s),
                _ => None,
            })
            .collect();
        let main = self.check_main(&main_stmts);
        // Uses of generic classes first seen in the start file.
        self.check_pending_bodies();
        debug_assert_eq!(self.sigs.len(), self.fn_ast.len());
        let fns = std::mem::take(&mut self.bodies)
            .into_iter()
            .map(|b| b.expect("every function is checked"))
            .collect();
        (fns, main)
    }

    /// Checks every function whose body is not checked yet, including the
    /// ones that uses of generic classes add while this runs.
    fn check_pending_bodies(&mut self) {
        let mut i = 0;
        while i < self.fn_ast.len() {
            if self.bodies[i].is_none() && !matches!(self.fn_ast[i], FnSrc::Done) {
                let f = self.check_pending(i);
                self.bodies[i] = Some(f);
            }
            i += 1;
        }
    }

    fn check_fn(&mut self, i: usize) -> hir::Function {
        let (f, method) = match self.fn_ast[i] {
            FnSrc::Plain(f) => (f, None),
            FnSrc::Ext { decl, ext } => {
                self.ext_this = Some(self.exts[ext].target);
                (decl, None)
            }
            FnSrc::Method {
                decl,
                owner,
                is_static,
            } => (decl, Some((owner, is_static))),
            _ => unreachable!("constructors are checked by check_ctor"),
        };
        self.check_fn_decl(f, method, i)
    }

    /// Checks the body of `f`, whose signature is `sigs[i]`.
    pub(crate) fn check_fn_decl(
        &mut self,
        f: &ast::FnDecl,
        method: Option<(Owner, bool)>,
        i: usize,
    ) -> hir::Function {
        let ret = self.sigs[i].ret;
        let fname = self.sigs[i].name.clone();
        let mut cx = BodyCx::new(ret, false, &fname);
        let mut params = vec![];
        if let Some(ty) = self.ext_this.take() {
            // An extension method: the value comes first, as `this`,
            // read-only like a record method's (section 10.8).
            let this = self.this_param(&mut cx, ty, f.name.span);
            cx.in_ext = true;
            params.push(hir::Param {
                name: "this".into(),
                ty,
                default: None,
                local: this,
                moved: false,
            });
        }
        if self.extern_c.contains_key(&i) || self.c_imports.contains_key(&i) {
            let c = self.extern_c.get(&i).cloned();
            for (j, p) in f.params.iter().enumerate() {
                let ty = self.sigs[i].params[j].ty;
                let local = self.declare_local(&mut cx, &p.name, ty);
                params.push(hir::Param {
                    name: p.name.name.clone(),
                    ty,
                    default: self.sigs[i].params[j].default.clone(),
                    local,
                    moved: false,
                });
            }
            return hir::Function {
                name: fname,
                params,
                ret,
                body: hir::Body {
                    locals: cx.locals,
                    block: hir::Block::default(),
                },
                span: f.span,
                no_body: true,
                extern_c: c,
            };
        }
        if let Some((owner, is_static)) = method {
            cx.owner = Some(owner);
            if !is_static {
                let ty = match owner {
                    Owner::Class(c) => self.types.class_ty(c),
                    Owner::Record(r) => self.types.record_ty(r),
                };
                let this = self.this_param(&mut cx, ty, f.name.span);
                params.push(hir::Param {
                    name: "this".into(),
                    ty,
                    default: None,
                    local: this,
                    moved: false,
                });
            }
            if f.body.is_none() {
                // An abstract method: the class's own checks report a missing body.
                for (j, p) in f.params.iter().enumerate() {
                    let ty = self.sigs[i].params[j].ty;
                    let local = self.declare_local(&mut cx, &p.name, ty);
                    params.push(hir::Param {
                        name: p.name.name.clone(),
                        ty,
                        default: None,
                        local,
                        moved: self.sigs[i].params[j].moved,
                    });
                }
                return hir::Function {
                    name: fname,
                    params,
                    ret,
                    body: hir::Body {
                        locals: cx.locals,
                        block: hir::Block::default(),
                    },
                    span: f.span,
                    no_body: true,
                    extern_c: None,
                };
            }
        }
        for (j, p) in f.params.iter().enumerate() {
            let ty = self.sigs[i].params[j].ty;
            let local = self.declare_local(&mut cx, &p.name, ty);
            cx.params.insert(local);
            cx.flow.assigned.insert(local);
            params.push(hir::Param {
                name: p.name.name.clone(),
                ty,
                default: self.sigs[i].params[j].default.clone(),
                local,
                moved: self.sigs[i].params[j].moved,
            });
        }
        let block = match &f.body {
            Some(b) => self.block_in_scope(&mut cx, b),
            None => {
                self.error(f.span, "a function needs a body");
                hir::Block::default()
            }
        };
        // A body written as `{ … }` in a specification example is left out.
        let elided = f.body.as_ref().is_some_and(|b| {
            b.stmts
                .iter()
                .any(|s| matches!(s.kind, ast::StmtKind::Elided))
        });
        if cx.flow.reachable
            && !elided
            && !self.types.contains(ret, Types::VOID)
            && ret != Types::UNKNOWN
        {
            let span = f
                .body
                .as_ref()
                .map(|b| Span {
                    lo: b.span.hi.saturating_sub(1),
                    ..b.span
                })
                .unwrap_or(f.span);
            let s = self.types.show(ret);
            self.error(
                span,
                format!(
                    "function `{}` can reach its end without returning a `{}`",
                    fname, s
                ),
            );
        }
        hir::Function {
            name: fname,
            params,
            ret,
            body: hir::Body {
                locals: cx.locals,
                block,
            },
            span: f.span,
            no_body: false,
            extern_c: None,
        }
    }

    /// A `test` block: a function with no parameters that returns `!void`,
    /// so `try` can pass an error up to fail the test.
    fn check_test(&mut self, t: &'a ast::TestDecl, fid: FnId) -> hir::Function {
        let sig = &self.sigs[fid.0 as usize];
        let (name, ret) = (sig.name.clone(), sig.ret);
        let span = self
            .tests
            .iter()
            .find(|c| c.func == fid)
            .map(|c| c.span)
            .unwrap_or_default();
        let mut cx = BodyCx::new(ret, false, &name);
        cx.in_test = true;
        cx.test_file = Some(span.file);
        let old = self.enter_mod(span);
        let block = self.block_in_scope(&mut cx, &t.body);
        self.cur_mod = old;
        hir::Function {
            name,
            params: vec![],
            ret,
            body: hir::Body {
                locals: cx.locals,
                block,
            },
            span,
            no_body: false,
            extern_c: None,
        }
    }

    fn check_main(&mut self, stmts: &[&ast::Stmt]) -> hir::Body {
        let mut cx = BodyCx::new(Types::INT, true, "main");
        let mut block = hir::Block::default();
        for s in stmts {
            self.stmt(&mut cx, s, &mut block);
        }
        hir::Body {
            locals: cx.locals,
            block,
        }
    }

    pub fn declare_local(&mut self, cx: &mut BodyCx, name: &ast::Ident, ty: TyId) -> LocalId {
        if cx.lookup(&name.name).is_some() {
            // No shadowing within a function (section 4.1).
            self.error(
                name.span,
                format!(
                    "`{}` is already declared in an enclosing scope; PPL does not allow shadowing",
                    name.name
                ),
            );
        }
        // The name's own file decides: parameters are declared before any
        // statement of the body makes its module current.
        let m = &self.modules[self.mod_of(name.span)];
        if m.aliases.contains_key(&name.name) || m.std_test.as_deref() == Some(&name.name) {
            self.error(
                name.span,
                format!(
                    "`{}` names an imported module in this file, so it cannot name a variable too",
                    name.name
                ),
            );
        }
        let id = LocalId(cx.locals.len() as u32);
        self.local_tys.entry(name.span).or_insert(ty);
        cx.locals.push(hir::Local {
            name: name.name.clone(),
            ty,
            span: name.span,
        });
        cx.scopes.last_mut().unwrap().insert(name.name.clone(), id);
        id
    }

    /// A local with no name in the source, such as the hidden subject of a
    /// `if (x is)` on a call.
    pub fn hidden_local(&mut self, cx: &mut BodyCx, ty: TyId, span: Span) -> LocalId {
        let id = LocalId(cx.locals.len() as u32);
        cx.locals.push(hir::Local {
            name: format!("_tmp{}", id.0),
            ty,
            span,
        });
        id
    }

    /// A record that a standard library module declares, if the program
    /// loaded that module.
    pub(crate) fn std_record(&self, module: &str, name: &str) -> Option<crate::types::RecordId> {
        let m = self.modules.iter().find(|m| m.name == module)?;
        match m.own.get(name) {
            Some(Global::Record(r)) => Some(*r),
            _ => None,
        }
    }

    /// What a top-level name means in the current module: its own
    /// declarations, the names it imports, then the built-in ones. `b.x`
    /// is name `x` of the module imported as `b`.
    pub fn global(&self, name: &str) -> Option<Global> {
        let m = &self.modules[self.cur_mod];
        if let Some((alias, rest)) = name.split_once('.') {
            let target = *m.aliases.get(alias)?;
            if !self.mod_visible(self.cur_mod, target, rest) {
                return None;
            }
            return self.modules[target].own.get(rest).copied();
        }
        if name.starts_with("__t") {
            if let Some(g) = self.json_globals.get(name) {
                return Some(*g);
            }
        }
        m.own
            .get(name)
            .or_else(|| m.imported.get(name))
            .or_else(|| self.builtins.get(name))
            .copied()
    }

    /// Whether module `from` may use name `name` of module `to`: a
    /// standard library module shows only its `public` names to modules
    /// outside the library (section 15.2).
    pub(crate) fn mod_visible(&self, from: usize, to: usize, name: &str) -> bool {
        let lib = |m: usize| self.modules[m].name.starts_with("std.");
        !lib(to) || lib(from) || self.modules[to].public.contains(name)
    }

    /// The module a span is in.
    pub fn mod_of(&self, span: Span) -> usize {
        self.file_mod
            .get(&span.file)
            .copied()
            .unwrap_or(self.cur_mod)
    }

    /// Makes the module of `span` current, returning the one before.
    pub fn enter_mod(&mut self, span: Span) -> usize {
        let old = self.cur_mod;
        self.cur_mod = self.mod_of(span);
        old
    }

    /// Whether `name` is a module the current module imports with
    /// `import a.b;` or `import a.b as c;`.
    pub fn is_module_alias(&self, name: &str) -> bool {
        let m = &self.modules[self.cur_mod];
        m.aliases.contains_key(name) || m.std_test.as_deref() == Some(name)
    }

    /// For `test.equal` and the like: the function's name, when the part
    /// before the dot is what the current module imports `std.test` as.
    pub fn std_test_fn<'n>(&self, name: &'n str) -> Option<&'n str> {
        let (m, f) = name.split_once('.')?;
        (self.modules[self.cur_mod].std_test.as_deref() == Some(m)).then_some(f)
    }

    /// The name of the file a span is in.
    pub fn file_name(&self, span: Span) -> &str {
        &self.map.get(span.file).name
    }

    /// The 1-based line a span starts on.
    pub fn line_of(&self, span: Span) -> i128 {
        self.map.get(span.file).line_col(span.lo).0 as i128
    }

    /// Links each module's imports to the modules and names they name
    /// (section 15.1).
    fn resolve_imports(&mut self, mods: &[Module<'a>]) {
        let by_name: HashMap<String, usize> = mods
            .iter()
            .enumerate()
            .map(|(i, m)| (m.name.clone(), i))
            .collect();
        for (i, m) in mods.iter().enumerate() {
            for im in &m.file.imports {
                let path = im.path.to_string();
                if path == "std.test" {
                    if im.names.is_some() {
                        self.error(
                            im.path.span,
                            "import `std.test` whole, as `import std.test;`, and write `test.equal(…)`",
                        );
                        continue;
                    }
                    let alias = im.alias.as_ref().unwrap_or(im.path.parts.last().unwrap());
                    self.modules[i].std_test = Some(alias.name.clone());
                    continue;
                }
                let Some(&target) = by_name.get(&path) else {
                    let msg = if path == "std" || path.starts_with("std.") {
                        format!(
                            "module `{}` is not in this compiler's standard library yet; it has {}",
                            path, STD_MODULES
                        )
                    } else {
                        format!("there is no module `{}` in this project", path)
                    };
                    self.error(im.path.span, msg);
                    continue;
                };
                self.modules[i].imports.insert(target);
                match &im.names {
                    None => {
                        let alias = match &im.alias {
                            Some(a) => a.clone(),
                            None => im.path.parts.last().unwrap().clone(),
                        };
                        if self.modules[i].aliases.contains_key(&alias.name) {
                            self.error(
                                alias.span,
                                format!("`{}` already names an imported module", alias.name),
                            );
                        } else if self.modules[i].own.contains_key(&alias.name) {
                            self.error(
                                alias.span,
                                format!(
                                    "`{}` is declared in this module, so it cannot also name an imported module; write `import {} as …;`",
                                    alias.name, path
                                ),
                            );
                        } else {
                            self.modules[i].aliases.insert(alias.name.clone(), target);
                        }
                    }
                    Some(names) => {
                        for im_name in names {
                            let n = &im_name.name;
                            let local = im_name.local();
                            let g = self.modules[target].own.get(&n.name).copied();
                            let g = g.filter(|_| self.mod_visible(i, target, &n.name));
                            let Some(g) = g else {
                                self.error(
                                    n.span,
                                    format!("module `{}` has no `{}`", path, n.name),
                                );
                                continue;
                            };
                            if self.modules[i].own.contains_key(&local.name) {
                                self.error(
                                    local.span,
                                    format!(
                                        "`{}` is declared in this module too; import it under another name, as in `import {}.{{{} as other}};`, or import the module and write `{}.{}`",
                                        local.name,
                                        path,
                                        n.name,
                                        im.path.parts.last().unwrap().name,
                                        n.name
                                    ),
                                );
                            } else if self.modules[i].imported.contains_key(&local.name) {
                                self.error(
                                    local.span,
                                    format!("`{}` is imported twice", local.name),
                                );
                            } else {
                                self.modules[i].imported.insert(local.name.clone(), g);
                            }
                        }
                    }
                }
            }
        }
    }
}

/// The standard library modules this compiler has, for messages.
pub(crate) const STD_MODULES: &str =
    "std.env, std.fs, std.io, std.iter, std.json, std.math, std.net, std.path, std.process, std.random, std.reflect, std.regex, std.shell, std.shm, std.sql, std.sql.sqlite, std.test and std.time";

/// The name an item declares, for `public`.
fn item_name(k: &ItemKind) -> Option<&ast::Ident> {
    Some(match k {
        ItemKind::Fn(f) => &f.name,
        ItemKind::Record(r) => &r.name,
        ItemKind::Enum(e) => &e.name,
        ItemKind::Const(c) => &c.name,
        ItemKind::TypeAlias(t) => &t.name,
        ItemKind::Class(c) => &c.name,
        ItemKind::Interface(i) => &i.name,
        ItemKind::FnInterface(i) => &i.name,
        ItemKind::Static(m) => match &m.kind {
            MemberKind::Field { name, .. } => name,
            _ => return None,
        },
        _ => return None,
    })
}

/// Names the language defines that are not keywords.
pub(crate) const BUILTIN_NAMES: &[&str] = &["assert", "panic", "error", "range", "wrap"];

pub(crate) enum Prim {
    Int(IntTy),
    Float(FloatTy),
    Other(TyId),
}

pub(crate) fn primitive(name: &str) -> Option<Prim> {
    Some(match name {
        "bool" => Prim::Other(Types::BOOL),
        "int" | "int64" => Prim::Int(IntTy::I64),
        "int8" => Prim::Int(IntTy::I8),
        "int16" => Prim::Int(IntTy::I16),
        "int32" => Prim::Int(IntTy::I32),
        "uint8" | "byte" => Prim::Int(IntTy::U8),
        "uint16" => Prim::Int(IntTy::U16),
        "uint32" => Prim::Int(IntTy::U32),
        "uint64" => Prim::Int(IntTy::U64),
        "float" | "float64" => Prim::Float(FloatTy::F64),
        "float32" => Prim::Float(FloatTy::F32),
        "string" => Prim::Other(Types::STRING),
        "bytes" => Prim::Other(Types::BYTES),
        "duration" => Prim::Other(Types::DURATION),
        _ => return None,
    })
}
