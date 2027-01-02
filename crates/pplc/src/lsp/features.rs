//! The questions an editor asks: hover, go to definition, references,
//! rename, completion and the outline of a file.

use super::analysis::{analyze, Analysis, Doc};
use super::json::{obj, Json};
use super::pos::{path_uri, uri_path, Encoding, Lines};
use super::Shared;
use crate::project::file_key;
use ppl_sema::hir::{Def, DefKind, Index};
use ppl_sema::types::{Ty, TyId};
use ppl_syntax::format::{format_source, FormatError};
use ppl_syntax::span::{FileId, Span};
use std::collections::{HashMap, HashSet};
use std::path::PathBuf;

pub type Answer = Result<Json, (i64, String)>;

const REQUEST_FAILED: i64 = -32803;

/// The file and the byte offset a request is about.
pub struct At {
    pub a: std::sync::Arc<Analysis>,
    pub file: FileId,
    pub off: usize,
    pub key: PathBuf,
    pub enc: Encoding,
}

impl At {
    fn text(&self) -> &str {
        &self.a.loaded.as_ref().unwrap().map.get(self.file).text
    }

    fn index(&self) -> Option<&ppl_sema::hir::Index> {
        self.a.program.as_ref().map(|p| &p.index)
    }
}

pub fn at(shared: &Shared, params: &Json) -> Option<At> {
    let uri = params.at("textDocument.uri").str()?;
    let key = file_key(&uri_path(uri)?);
    let a = shared.analysis_for(&key);
    let file = a.file_of(&key)?;
    let enc = shared.enc();
    let text = &a.loaded.as_ref()?.map.get(file).text;
    let lines = Lines::new(text);
    let off = lines.offset(
        params.at("position.line").int()? as u32,
        params.at("position.character").int()? as u32,
        enc,
    );
    Some(At {
        a,
        file,
        off,
        key,
        enc,
    })
}

fn contains(s: Span, file: FileId, off: usize) -> bool {
    s.file == file && s.lo as usize <= off && off <= s.hi as usize
}

/// The name under the cursor: its span and the span of its declaration.
fn name_at(at: &At) -> Option<(Span, Span)> {
    let ix = at.index()?;
    let hit = ix
        .refs
        .iter()
        .filter(|(u, _)| contains(*u, at.file, at.off))
        .min_by_key(|(u, _)| u.hi - u.lo)
        .copied();
    if hit.is_some() {
        return hit;
    }
    ix.defs
        .iter()
        .filter(|d| contains(d.span, at.file, at.off))
        .min_by_key(|d| d.span.hi - d.span.lo)
        .map(|d| (d.span, d.span))
}

fn def_of(a: &Analysis, span: Span) -> Option<&Def> {
    a.program
        .as_ref()?
        .index
        .defs
        .iter()
        .find(|d| d.span == span)
}

fn path_of(a: &Analysis, file: FileId) -> Option<PathBuf> {
    a.loaded.as_ref()?.paths.get(file.0 as usize).cloned()
}

fn uri_for(shared: &Shared, a: &Analysis, file: FileId) -> Option<String> {
    let path = path_of(a, file)?;
    let docs = shared.docs.lock().unwrap();
    Some(super::uri_of(&path, &docs))
}

fn range(a: &Analysis, span: Span, enc: Encoding) -> Json {
    let text = &a.loaded.as_ref().unwrap().map.get(span.file).text;
    Lines::new(text).range(span.lo as usize, span.hi as usize, enc)
}

/// Where a name is, or `None` in the standard library, which is not on
/// disk for an editor to open.
fn location(shared: &Shared, a: &Analysis, span: Span, enc: Encoding) -> Option<Json> {
    if a.is_std(span.file) {
        return None;
    }
    Some(obj! { "uri" => uri_for(shared, a, span.file)?, "range" => range(a, span, enc) })
}

fn show(a: &Analysis, t: TyId) -> String {
    a.program.as_ref().unwrap().types.show(t)
}

fn source(a: &Analysis, s: Span) -> String {
    let text = &a.loaded.as_ref().unwrap().map.get(s.file).text;
    text.get(s.lo as usize..s.hi as usize)
        .unwrap_or("")
        .to_string()
}

/// A declaration as the hover shows it.
fn describe(a: &Analysis, d: &Def, used: Option<Span>) -> String {
    let ix = &a.program.as_ref().unwrap().index;
    let code = match d.kind {
        DefKind::Local | DefKind::Param => {
            // Where it is read, the type it has there after narrowing.
            let t = used.and_then(|u| ix.types.get(&u).copied()).or(d.ty);
            match t {
                Some(t) => format!("{}: {}", d.name, show(a, t)),
                None => source(a, d.head),
            }
        }
        _ => {
            let head = source(a, d.head);
            // One line per line of the head, without the body's indentation.
            head.lines()
                .map(str::trim)
                .filter(|l| !l.is_empty())
                .collect::<Vec<_>>()
                .join("\n")
                .trim_end_matches(['{', ' '])
                .to_string()
        }
    };
    let what = match d.kind {
        DefKind::Local => "local".to_string(),
        DefKind::Param => "parameter".to_string(),
        DefKind::TypeParam => "type parameter".to_string(),
        _ => match &d.container {
            Some(c) => format!("in `{}`", c),
            None => String::new(),
        },
    };
    let mut out = format!("```ppl\n{}\n```", code);
    if !what.is_empty() {
        out.push_str(&format!("\n{}", what));
    }
    if let Some(doc) = &d.doc {
        out.push_str("\n\n");
        out.push_str(doc.trim());
    }
    out
}

pub fn hover(shared: &Shared, params: &Json) -> Answer {
    let Some(at) = at(shared, params) else {
        return Ok(Json::Null);
    };
    let Some(ix) = at.index() else {
        return Ok(Json::Null);
    };
    if let Some((used, def)) = name_at(&at) {
        if let Some(d) = def_of(&at.a, def) {
            let used = if used == def { None } else { Some(used) };
            // A use's span is the name; a member's type is that of `a.b`.
            let used_ty = used.and_then(|u| {
                ix.types
                    .iter()
                    .filter(|(s, _)| s.file == u.file && s.hi == u.hi && s.lo <= u.lo)
                    .min_by_key(|(s, _)| s.hi - s.lo)
                    .map(|(s, _)| *s)
            });
            let mut text = describe(&at.a, d, used_ty.or(used));
            if !matches!(d.kind, DefKind::Local | DefKind::Param) {
                if let Some(t) = used_ty.and_then(|s| ix.types.get(&s)) {
                    let shown = show(&at.a, *t);
                    let head = source(&at.a, d.head);
                    let said = head
                        .split(|c: char| !(c.is_alphanumeric() || "_<>?!|,".contains(c)))
                        .any(|w| w == shown);
                    if matches!(d.kind, DefKind::Field | DefKind::Const) && !said {
                        text.push_str(&format!("\n\nhere: `{}`", shown));
                    }
                }
            }
            return Ok(obj! {
                "contents" => obj! { "kind" => "markdown", "value" => text },
                "range" => range(&at.a, used.unwrap_or(def), at.enc),
            });
        }
    }
    // Not a name: the type of the smallest expression here.
    let hit = ix
        .types
        .iter()
        .filter(|(s, _)| contains(**s, at.file, at.off) && s.hi > s.lo)
        .min_by_key(|(s, _)| s.hi - s.lo);
    match hit {
        Some((s, t)) => Ok(obj! {
            "contents" => obj! { "kind" => "markdown", "value" => format!("```ppl\n{}\n```", show(&at.a, *t)) },
            "range" => range(&at.a, *s, at.enc),
        }),
        None => Ok(Json::Null),
    }
}

pub fn definition(shared: &Shared, params: &Json) -> Answer {
    let Some(at) = at(shared, params) else {
        return Ok(Json::Null);
    };
    match name_at(&at) {
        Some((_, def)) => Ok(location(shared, &at.a, def, at.enc).unwrap_or(Json::Null)),
        None => Ok(Json::Null),
    }
}

/// Every place that names the declaration at `def`, the declaration first.
fn uses(a: &Analysis, def: Span) -> Vec<Span> {
    let mut out = vec![def];
    if let Some(p) = &a.program {
        out.extend(
            p.index
                .refs
                .iter()
                .filter(|(_, d)| *d == def)
                .map(|(u, _)| *u),
        );
    }
    out.sort_by_key(|s| (s.file.0, s.lo));
    out.dedup();
    out
}

pub fn references(shared: &Shared, params: &Json) -> Answer {
    let Some(at) = at(shared, params) else {
        return Ok(Json::Null);
    };
    let Some((_, def)) = name_at(&at) else {
        return Ok(Json::Null);
    };
    let with_decl = params
        .at("context.includeDeclaration")
        .bool()
        .unwrap_or(true);
    let locs: Vec<Json> = uses(&at.a, def)
        .into_iter()
        .filter(|s| with_decl || *s != def)
        .filter_map(|s| location(shared, &at.a, s, at.enc))
        .collect();
    Ok(Json::Arr(locs))
}

pub fn highlight(shared: &Shared, params: &Json) -> Answer {
    let Some(at) = at(shared, params) else {
        return Ok(Json::Null);
    };
    let Some((_, def)) = name_at(&at) else {
        return Ok(Json::Null);
    };
    let hl: Vec<Json> = uses(&at.a, def)
        .into_iter()
        .filter(|s| s.file == at.file)
        .map(
            |s| obj! { "range" => range(&at.a, s, at.enc), "kind" => if s == def { 3 } else { 2 } },
        )
        .collect();
    Ok(Json::Arr(hl))
}

fn is_name(s: &str) -> bool {
    let mut cs = s.chars();
    matches!(cs.next(), Some(c) if c.is_ascii_alphabetic() || c == '_')
        && cs.all(|c| c.is_ascii_alphanumeric() || c == '_')
}

pub fn prepare_rename(shared: &Shared, params: &Json) -> Answer {
    let Some(at) = at(shared, params) else {
        return Ok(Json::Null);
    };
    match name_at(&at) {
        Some((used, def)) if def_of(&at.a, def).is_some() => {
            Ok(obj! { "range" => range(&at.a, used, at.enc), "placeholder" => source(&at.a, used) })
        }
        _ => Err((
            REQUEST_FAILED,
            "there is no name here that can be renamed".into(),
        )),
    }
}

/// The declarations that must be renamed together with `def`: the methods
/// it overrides, those that override it, and their interfaces' methods.
fn family(ix: &Index, def: Span) -> HashSet<Span> {
    let mut all = HashSet::from([def]);
    loop {
        let before = all.len();
        for (a, b) in &ix.same_name {
            if all.contains(a) || all.contains(b) {
                all.insert(*a);
                all.insert(*b);
            }
        }
        if all.len() == before {
            return all;
        }
    }
}

/// A place in a program: the file and the bytes from and to.
type Place = (PathBuf, u32, u32);

/// What every name of a program means: each use with its declaration, and
/// the pairs of methods that override one another. `moved` gives the place
/// a span has in the text the result is to be compared with.
///
/// What a standard library module names is left out: no rename changes
/// it, and the code the compiler adds to `std.json`, `std.sql` and
/// `std.reflect` for the program's types moves with the length of a name.
fn meanings(a: &Analysis, moved: impl Fn(Span) -> Span) -> HashSet<(Place, Place)> {
    let (Some(p), Some(l)) = (&a.program, &a.loaded) else {
        return HashSet::new();
    };
    let place = |s: Span| {
        let s = moved(s);
        (l.paths[s.file.0 as usize].clone(), s.lo, s.hi)
    };
    let uses = p.index.refs.iter().filter(|(x, _)| !a.is_std(x.file));
    // A method of the program may override one of the library.
    let same = p.index.same_name.iter();
    let same = same.filter(|(x, y)| !a.is_std(x.file) || !a.is_std(y.file));
    uses.chain(same).map(|(x, y)| (place(*x), place(*y))).collect()
}

/// Renames a declaration and its uses, then checks the program with the
/// new names. A rename that would add errors, or after which some name
/// would mean something else than before, is refused.
pub fn rename(shared: &Shared, params: &Json) -> Answer {
    let refuse = |why: String| Err((REQUEST_FAILED, why));
    // Files that are not open may have changed, and new ones been added.
    if let Some(p) = params.at("textDocument.uri").str().and_then(uri_path) {
        shared.check(&shared.unit_for(&file_key(&p)).0);
    }
    let Some(at) = at(shared, params) else {
        return Ok(Json::Null);
    };
    let new = params.get("newName").str().unwrap_or("").to_string();
    if !is_name(&new) {
        return refuse(format!("`{}` is not a PPL name", new));
    }
    let Some((used, def)) = name_at(&at) else {
        return refuse("there is no name here that can be renamed".into());
    };
    if def_of(&at.a, def).is_none() {
        return refuse("this name is built in and cannot be renamed".into());
    }
    let old = source(&at.a, def);
    if source(&at.a, used) != old {
        return refuse(format!(
            "this is another name for `{}`, given by an import; rename `{}` where it is declared",
            old, old
        ));
    }
    if new == old {
        return Ok(obj! { "changes" => Json::Obj(Default::default()) });
    }
    let family = family(at.index().unwrap(), def);
    if family.iter().any(|d| at.a.is_std(d.file)) {
        return refuse(format!(
            "`{}` is declared in the standard library, so it cannot be renamed",
            old
        ));
    }
    // An `import … as` name stays as it is.
    let mut spans: Vec<Span> = family
        .iter()
        .flat_map(|d| uses(&at.a, *d))
        .filter(|s| source(&at.a, *s) == old)
        .collect();
    spans.sort_by_key(|s| (s.file.0, s.lo));
    spans.dedup();
    // The new texts of every file touched.
    let loaded = at.a.loaded.as_ref().unwrap();
    let mut by_file: HashMap<FileId, Vec<Span>> = HashMap::new();
    for s in &spans {
        by_file.entry(s.file).or_default().push(*s);
    }
    let mut docs: HashMap<PathBuf, Doc> = shared.docs.lock().unwrap().clone();
    let mut changes: Vec<(String, Vec<Json>)> = vec![];
    for (file, ss) in &by_file {
        let path = &loaded.paths[file.0 as usize];
        let key = file_key(path);
        let mut text = loaded.map.get(*file).text.clone();
        let lines = Lines::new(&loaded.map.get(*file).text);
        let edits: Vec<Json> = ss
            .iter()
            .map(|s| obj! { "range" => lines.range(s.lo as usize, s.hi as usize, at.enc), "newText" => new.as_str() })
            .collect();
        for s in ss.iter().rev() {
            text.replace_range(s.lo as usize..s.hi as usize, &new);
        }
        let uri = uri_for(shared, &at.a, *file).unwrap_or_else(|| path_uri(path));
        let version = docs.get(&key).map(|d| d.version).unwrap_or(0);
        docs.insert(
            key,
            Doc {
                uri: uri.clone(),
                text,
                version,
            },
        );
        changes.push((uri, edits));
    }
    let errors = |a: &Analysis| {
        a.diags
            .iter()
            .filter(|d| d.severity == ppl_syntax::diag::Severity::Error)
            .count()
            + a.errors.len()
    };
    let after = analyze(&at.a.unit, &docs, &shared.hosts);
    if errors(&after) > errors(&at.a) {
        let first = after
            .diags
            .iter()
            .find(|d| {
                d.severity == ppl_syntax::diag::Severity::Error
                    && !at.a.diags.iter().any(|o| o.message == d.message)
            })
            .map(|d| d.message.clone())
            .or_else(|| after.errors.first().cloned())
            .unwrap_or_default();
        return refuse(format!(
            "renaming to `{}` would make the program wrong: {}",
            new, first
        ));
    }
    // Where a span of the old text is in the new one.
    let grown = new.len() as i64 - old.len() as i64;
    let moved = |s: Span| {
        let before = |off: u32| {
            let n = by_file
                .get(&s.file)
                .map_or(0, |ss| ss.partition_point(|e| e.hi <= off));
            (off as i64 + n as i64 * grown) as u32
        };
        Span {
            file: s.file,
            lo: before(s.lo),
            hi: before(s.hi),
        }
    };
    let (was, is) = (meanings(&at.a, moved), meanings(&after, |s| s));
    if was != is {
        let odd = is.difference(&was).chain(was.difference(&is)).min();
        let place = odd.map_or(String::new(), |((path, lo, _), _)| {
            let l = after.loaded.as_ref().unwrap();
            let i = l.paths.iter().position(|p| p == path).unwrap_or(0);
            let text = &l.map.get(FileId(i as u32)).text;
            let line = Lines::new(text).pos(*lo as usize, at.enc).0 + 1;
            format!(" (at {}:{})", path.display(), line)
        });
        return refuse(format!(
            "renaming to `{}` would change what the program does: a name would mean something else{}",
            new, place
        ));
    }
    let mut map = std::collections::BTreeMap::new();
    for (uri, edits) in changes {
        map.insert(uri, Json::Arr(edits));
    }
    Ok(obj! { "changes" => Json::Obj(map) })
}

fn symbol_kind(k: DefKind) -> i64 {
    match k {
        DefKind::Fn => 12,
        DefKind::Method => 6,
        DefKind::Constructor => 9,
        DefKind::Field => 8,
        DefKind::Param | DefKind::Local => 13,
        DefKind::Record => 23,
        DefKind::Class => 5,
        DefKind::Interface => 11,
        DefKind::Enum => 10,
        DefKind::Case => 22,
        DefKind::Const => 14,
        DefKind::Alias => 5,
        DefKind::TypeParam => 26,
    }
}

pub fn document_symbols(shared: &Shared, params: &Json) -> Answer {
    let Some(uri) = params.at("textDocument.uri").str() else {
        return Ok(Json::Null);
    };
    let Some(key) = uri_path(uri).map(|p| file_key(&p)) else {
        return Ok(Json::Null);
    };
    let a = shared.analysis_for(&key);
    let Some(file) = a.file_of(&key) else {
        return Ok(Json::Arr(vec![]));
    };
    let Some(p) = &a.program else {
        return Ok(Json::Arr(vec![]));
    };
    let enc = shared.enc();
    let mine: Vec<&Def> = p
        .index
        .defs
        .iter()
        .filter(|d| {
            d.span.file == file
                && !matches!(d.kind, DefKind::Local | DefKind::Param | DefKind::TypeParam)
        })
        .collect();
    let sym = |d: &Def, children: Vec<Json>| {
        let detail = match d.ty {
            Some(t) => show(&a, t),
            None => String::new(),
        };
        let full = if d.full.lo <= d.span.lo && d.span.hi <= d.full.hi {
            d.full
        } else {
            d.span
        };
        obj! {
            "name" => d.name.as_str(),
            "detail" => detail,
            "kind" => symbol_kind(d.kind),
            "range" => range(&a, full, enc),
            "selectionRange" => range(&a, d.span, enc),
            "children" => children,
        }
    };
    let mut out = vec![];
    for top in mine.iter().filter(|d| d.container.is_none()) {
        let kids: Vec<Json> = mine
            .iter()
            .filter(|d| {
                d.container.as_deref() == Some(top.name.as_str())
                    && top.full.lo <= d.span.lo
                    && d.span.hi <= top.full.hi
            })
            .map(|d| sym(d, vec![]))
            .collect();
        out.push(sym(top, kids));
    }
    // Members of `extend` blocks.
    for d in mine.iter().filter(|d| {
        d.container.is_some()
            && !mine
                .iter()
                .any(|t| t.container.is_none() && t.full.lo <= d.span.lo && d.span.hi <= t.full.hi)
    }) {
        out.push(sym(d, vec![]));
    }
    Ok(Json::Arr(out))
}

// ------------------------------------------------------------ completion

const KEYWORDS: &[&str] = &[
    "fn",
    "return",
    "if",
    "else",
    "while",
    "do",
    "for",
    "foreach",
    "as",
    "break",
    "continue",
    "echo",
    "record",
    "class",
    "resource",
    "interface",
    "enum",
    "extends",
    "implements",
    "new",
    "this",
    "parent",
    "static",
    "public",
    "protected",
    "private",
    "readonly",
    "abstract",
    "final",
    "const",
    "import",
    "namespace",
    "try",
    "default",
    "is",
    "null",
    "true",
    "false",
    "discard",
    "with",
    "move",
    "construct",
    "destruct",
    "test",
    "type",
    "using",
    "panic",
];

const TYPES: &[&str] = &[
    "int", "int8", "int16", "int32", "int64", "uint8", "uint16", "uint32", "uint64", "float",
    "float32", "bool", "string", "bytes", "duration", "void", "error", "array", "map", "set",
];

fn item(label: &str, kind: i64, detail: String) -> Json {
    obj! { "label" => label, "kind" => kind, "detail" => detail }
}

fn completion_kind(k: DefKind) -> i64 {
    match k {
        DefKind::Fn => 3,
        DefKind::Method => 2,
        DefKind::Constructor => 4,
        DefKind::Field => 5,
        DefKind::Param | DefKind::Local => 6,
        DefKind::Record => 22,
        DefKind::Class | DefKind::Alias => 7,
        DefKind::Interface => 8,
        DefKind::Enum => 13,
        DefKind::Case => 20,
        DefKind::Const => 21,
        DefKind::TypeParam => 25,
    }
}

fn def_item(a: &Analysis, d: &Def) -> Json {
    let detail = match (d.kind, d.ty) {
        (DefKind::Local | DefKind::Param, Some(t)) => show(a, t),
        _ => describe_line(a, d),
    };
    item(&d.name, completion_kind(d.kind), detail)
}

fn describe_line(a: &Analysis, d: &Def) -> String {
    let s = source(a, d.head);
    s.split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .trim_end_matches(['{', ' ', ';'])
        .to_string()
}

/// Members of a type, by the name of its declaration.
fn members_named(a: &Analysis, owner: &str, statics: Option<bool>) -> Vec<Json> {
    let p = a.program.as_ref().unwrap();
    p.index
        .defs
        .iter()
        .filter(|d| d.container.as_deref() == Some(owner))
        .filter(|d| match statics {
            None => true,
            Some(want) => {
                let head = source(a, d.head);
                let is_static = head.split_whitespace().any(|w| w == "static")
                    || d.kind == DefKind::Const
                    || d.kind == DefKind::Case;
                is_static == want
            }
        })
        .map(|d| def_item(a, d))
        .collect()
}

fn builtin_members(names: &[&str], kind: i64) -> Vec<Json> {
    names.iter().map(|n| item(n, kind, String::new())).collect()
}

fn type_members(a: &Analysis, t: TyId) -> Vec<Json> {
    let p = a.program.as_ref().unwrap();
    let base = |n: &str| n.split('<').next().unwrap_or(n).to_string();
    match p.types.get(t) {
        Ty::Class(c) => {
            let mut out = vec![];
            let mut cur = Some(*c);
            while let Some(k) = cur {
                let cls = &p.classes[k.0 as usize];
                out.extend(members_named(a, &base(&cls.name), Some(false)));
                cur = cls.parent;
            }
            out
        }
        Ty::Record(r) => {
            let rec = &p.records[r.0 as usize];
            let mut out = members_named(a, &base(&rec.name), None);
            if rec.is_error {
                out.extend(builtin_members(&ppl_sema::hir::ERROR_FIELDS, 5));
            }
            out
        }
        Ty::Error => builtin_members(&ppl_sema::hir::ERROR_FIELDS, 5),
        Ty::Iface(i) => members_named(a, &base(&p.ifaces[i.0 as usize].name), None),
        Ty::Enum(e) => members_named(a, p.types.enum_name(*e), None),
        Ty::Array(_) | Ty::Fixed(..) => {
            let mut out = builtin_members(&["length"], 10);
            out.extend(builtin_members(
                &[
                    "is_empty", "first", "last", "get", "contains", "index_of", "slice", "sorted",
                    "reversed", "join", "map", "filter", "reduce", "find", "any", "all", "push",
                    "pop", "insert", "remove", "clear", "sort", "reverse",
                ],
                2,
            ));
            out
        }
        Ty::Map(..) => {
            let mut out = builtin_members(&["length"], 10);
            out.extend(builtin_members(
                &[
                    "is_empty", "get", "has", "keys", "values", "filter", "remove", "clear",
                ],
                2,
            ));
            out
        }
        Ty::Set(_) => {
            let mut out = builtin_members(&["length"], 10);
            out.extend(builtin_members(
                &[
                    "is_empty",
                    "has",
                    "add",
                    "remove",
                    "clear",
                    "to_array",
                    "union",
                    "intersect",
                    "difference",
                ],
                2,
            ));
            out
        }
        Ty::String => builtin_members(&["length"], 10),
        _ => vec![],
    }
}

/// Where the word being typed starts.
fn word_start(text: &str, off: usize) -> usize {
    let mut i = off;
    while i > 0 {
        let c = text.as_bytes()[i - 1];
        if c.is_ascii_alphanumeric() || c == b'_' {
            i -= 1;
        } else {
            break;
        }
    }
    i
}

const HOLE: &str = "__ppl_complete__";

pub fn completion(shared: &Shared, params: &Json) -> Answer {
    let Some(at) = at(shared, params) else {
        return Ok(Json::Null);
    };
    let text = at.text().to_string();
    let start = word_start(&text, at.off);
    let after_dot = start > 0 && text.as_bytes()[start - 1] == b'.';
    let mut items = vec![];
    if after_dot {
        let dot = start - 1;
        // The text may not parse with nothing after the dot: check it
        // with a stand-in name there, and read the type before the dot.
        let mut docs = shared.docs.lock().unwrap().clone();
        let mut patched = text.clone();
        patched.replace_range(start..at.off, HOLE);
        let uri = uri_for(shared, &at.a, at.file).unwrap_or_default();
        docs.insert(
            at.key.clone(),
            Doc {
                uri,
                text: patched,
                version: -1,
            },
        );
        let b = analyze(&at.a.unit, &docs, &shared.hosts);
        let Some(file) = b.file_of(&at.key) else {
            return Ok(Json::Arr(vec![]));
        };
        if let Some(p) = &b.program {
            let ty = p
                .index
                .types
                .iter()
                .filter(|(s, _)| s.file == file && s.hi as usize == dot)
                .min_by_key(|(s, _)| s.lo)
                .map(|(_, t)| *t);
            if let Some(t) = ty {
                items = type_members(&b, t);
            } else {
                // `name.` where the name is a type or a module.
                let wstart = word_start(&text, dot);
                let word = &text[wstart..dot];
                items = static_members(&b, file, word);
            }
        }
    } else {
        items = names_in_scope(&at);
    }
    let mut seen = std::collections::HashSet::new();
    items.retain(|i| seen.insert(i.get("label").str().unwrap_or("").to_string()));
    Ok(obj! { "isIncomplete" => false, "items" => items })
}

/// After `role.` or `util.`: the cases, statics and constants of a type,
/// or the declarations of an imported module.
fn static_members(a: &Analysis, file: FileId, word: &str) -> Vec<Json> {
    let p = a.program.as_ref().unwrap();
    let loaded = a.loaded.as_ref().unwrap();
    // An imported module.
    if let Some(lf) = loaded.files.iter().find(|f| f.id == file) {
        for im in &lf.ast.imports {
            if im.names.is_some() {
                continue;
            }
            let alias = im
                .alias
                .as_ref()
                .map(|a| a.name.clone())
                .or_else(|| im.path.parts.last().map(|p| p.name.clone()));
            if alias.as_deref() == Some(word) {
                let module = im.path.to_string();
                let Some(target) = loaded.files.iter().find(|f| f.module == module) else {
                    return vec![];
                };
                return p
                    .index
                    .defs
                    .iter()
                    .filter(|d| d.span.file == target.id && d.container.is_none())
                    .filter(|d| {
                        !matches!(d.kind, DefKind::Local | DefKind::Param | DefKind::TypeParam)
                    })
                    .map(|d| def_item(a, d))
                    .collect();
            }
        }
    }
    let is_type = p.index.defs.iter().any(|d| {
        d.name == word && matches!(d.kind, DefKind::Class | DefKind::Enum | DefKind::Record)
    });
    if is_type {
        return members_named(a, word, Some(true));
    }
    vec![]
}

fn names_in_scope(at: &At) -> Vec<Json> {
    let a = &at.a;
    let Some(p) = &a.program else {
        return vec![];
    };
    let mut out = vec![];
    // Locals and parameters declared before the cursor in the same
    // function, or at the top level of the start file.
    let enclosing = p
        .index
        .defs
        .iter()
        .filter(|d| {
            matches!(d.kind, DefKind::Fn | DefKind::Method | DefKind::Constructor)
                && contains(d.full, at.file, at.off)
        })
        .min_by_key(|d| d.full.hi - d.full.lo)
        .map(|d| d.full);
    for d in &p.index.defs {
        if !matches!(d.kind, DefKind::Local | DefKind::Param | DefKind::TypeParam)
            || d.span.file != at.file
        {
            continue;
        }
        if (d.span.hi as usize) > at.off {
            continue;
        }
        let inside = match enclosing {
            Some(f) => f.lo <= d.span.lo && d.span.hi <= f.hi,
            None => !p.index.defs.iter().any(|f| {
                matches!(f.kind, DefKind::Fn | DefKind::Method | DefKind::Constructor)
                    && f.full.file == at.file
                    && f.full.lo <= d.span.lo
                    && d.span.hi <= f.full.hi
            }),
        };
        if inside {
            out.push(def_item(a, d));
        }
    }
    // Top-level declarations of this file and the names it imports.
    for d in &p.index.defs {
        if d.container.is_none()
            && d.span.file == at.file
            && !matches!(d.kind, DefKind::Local | DefKind::Param | DefKind::TypeParam)
        {
            out.push(def_item(a, d));
        }
    }
    let loaded = a.loaded.as_ref().unwrap();
    if let Some(lf) = loaded.files.iter().find(|f| f.id == at.file) {
        for im in &lf.ast.imports {
            match &im.names {
                Some(names) => {
                    let module = im.path.to_string();
                    let target = loaded
                        .files
                        .iter()
                        .find(|f| f.module == module)
                        .map(|f| f.id);
                    for n in names {
                        let def = p.index.defs.iter().find(|d| {
                            Some(d.span.file) == target
                                && d.name == n.name.name
                                && d.container.is_none()
                        });
                        match (def, &n.alias) {
                            (Some(d), None) => out.push(def_item(a, d)),
                            _ => out.push(item(&n.local().name, 6, String::new())),
                        }
                    }
                }
                None => {
                    let alias = im
                        .alias
                        .as_ref()
                        .map(|a| a.name.clone())
                        .or_else(|| im.path.parts.last().map(|p| p.name.clone()))
                        .unwrap_or_default();
                    out.push(item(&alias, 9, format!("module {}", im.path.to_string())));
                }
            }
        }
    }
    out.extend(TYPES.iter().map(|t| item(t, 7, String::new())));
    out.extend(KEYWORDS.iter().map(|k| item(k, 14, String::new())));
    out
}

/// `textDocument/formatting`: the file in the `pplc fmt` style, sent as one
/// edit over the part that changes, so the cursor stays where it was.
pub fn formatting(shared: &Shared, params: &Json) -> Answer {
    let Some(path) = params.at("textDocument.uri").str().and_then(uri_path) else {
        return Ok(Json::Null);
    };
    let key = file_key(&path);
    let open = shared
        .docs
        .lock()
        .unwrap()
        .get(&key)
        .map(|d| d.text.clone());
    let Some(text) = open.or_else(|| std::fs::read_to_string(&path).ok()) else {
        return Ok(Json::Null);
    };
    match format_source(FileId(0), &text, crate::lex_options()) {
        Ok(out) if out == text => Ok(Json::Arr(vec![])),
        Ok(out) => {
            let (a, b) = (text.as_bytes(), out.as_bytes());
            let mut pre = a.iter().zip(b).take_while(|(x, y)| x == y).count();
            while !text.is_char_boundary(pre) {
                pre -= 1;
            }
            let max_suf = (a.len() - pre).min(b.len() - pre);
            let mut suf = a
                .iter()
                .rev()
                .zip(b.iter().rev())
                .take(max_suf)
                .take_while(|(x, y)| x == y)
                .count();
            while !text.is_char_boundary(text.len() - suf) {
                suf -= 1;
            }
            let range = Lines::new(&text).range(pre, text.len() - suf, shared.enc());
            let new_text = out[pre..out.len() - suf].to_string();
            Ok(Json::Arr(vec![
                obj! { "range" => range, "newText" => new_text },
            ]))
        }
        // The problems are already shown as diagnostics.
        Err(FormatError::Syntax(_)) => Ok(Json::Null),
        Err(e) => Err((
            -32803,
            format!("pplc fmt left the file as it was, because {}", e.reason()),
        )),
    }
}
