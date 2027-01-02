//! Long runs of plain statements, as C functions of their own.
//!
//! The time a C compiler takes grows with the square of the number of calls
//! in one function that take or give strings: GCC spends it in `combine`,
//! Clang in SROA. The start file's statements are one function, so a script
//! of some hundred lines took a minute. Here the statements of a long block
//! go into functions of at most `PART` statements each.
//!
//! Only `echo` and expression statements that write no local, and leave the
//! block in no way but by their end, are moved. The locals they read are
//! passed by value and only lent, as to a function that reads its
//! parameters. A statement inside a loop stays where it is.

use crate::Gen;
use ppl_sema::hir::*;
use ppl_sema::types::{Ty, Types};
use std::collections::BTreeSet;
use std::fmt::Write;

/// A block with fewer statements is left as it is.
const LONG: usize = 64;
/// The most statements in one function.
const PART: usize = 16;
/// The fewest statements worth a function.
const FEW: usize = 4;
/// The most locals passed to one function.
const MAX_ARGS: usize = 16;

impl<'a> Gen<'a> {
    /// Whether the runs in `b` go into functions of their own.
    pub(crate) fn is_long(&self, b: &Block) -> bool {
        b.stmts.len() >= LONG && self.loops.is_empty()
    }

    /// How many of the first statements of `stmts` make one function, and
    /// the locals they read; 0 when they stay where they are.
    pub(crate) fn part_len(&self, stmts: &[Stmt]) -> (usize, BTreeSet<LocalId>) {
        let mut reads = BTreeSet::new();
        let mut n = 0;
        while n < stmts.len().min(PART) {
            let mut more = reads.clone();
            if !self.plain_stmt(&stmts[n], &mut more) || more.len() > MAX_ARGS {
                break;
            }
            reads = more;
            n += 1;
        }
        if n < FEW {
            return (0, BTreeSet::new());
        }
        (n, reads)
    }

    /// Makes a function of `stmts`, which read the locals `reads`; the call
    /// of it.
    pub(crate) fn part(&mut self, stmts: &[Stmt], reads: &BTreeSet<LocalId>) -> String {
        self.part_n += 1;
        let name = format!("ppl_part_{}", self.part_n);
        let mut params = vec![];
        let mut args = vec![];
        for l in reads {
            let (n, t) = self.locals[l.0 as usize].clone();
            params.push(format!("{} {}", self.ct(t), n));
            args.push(n);
        }
        // What belongs to the function around it waits.
        let scopes = std::mem::take(&mut self.scopes);
        let pool = std::mem::take(&mut self.pool_decls);
        let scratch = std::mem::take(&mut self.scratch_decls);
        let indent = std::mem::replace(&mut self.indent, 1);

        let mut body = String::new();
        self.scopes.push(vec![]);
        for s in stmts {
            self.stmt(s, &mut body);
        }
        let decls = self.pool_decl_text();

        self.scopes = scopes;
        self.pool_decls = pool;
        self.scratch_decls = scratch;
        self.indent = indent;
        let params = if params.is_empty() { "void".into() } else { params.join(", ") };
        let _ = writeln!(
            self.parts_out,
            "PPL_APART static void {name}({params}) {{\n{decls}{body}}}\n"
        );
        format!("{}({});", name, args.join(", "))
    }

    fn plain_stmt(&self, s: &Stmt, reads: &mut BTreeSet<LocalId>) -> bool {
        match &s.kind {
            StmtKind::Echo(es) => es.iter().all(|e| self.plain(e, reads)),
            StmtKind::Expr(e) => e.ty != Types::NEVER && self.plain(e, reads),
            _ => false,
        }
    }

    /// Whether `e` writes no local and cannot leave the statement; adds the
    /// locals it reads to `reads`.
    fn plain(&self, e: &Expr, reads: &mut BTreeSet<LocalId>) -> bool {
        let mut all = |xs: &[Expr]| xs.iter().all(|x| self.plain(x, reads));
        match &e.kind {
            ExprKind::Int(_)
            | ExprKind::Float(_)
            | ExprKind::Bool(_)
            | ExprKind::Str(_)
            | ExprKind::Bytes(_)
            | ExprKind::Duration(_)
            | ExprKind::Null
            | ExprKind::Undefined
            | ExprKind::Const(_)
            | ExprKind::EnumCase(..)
            | ExprKind::Static(..)
            | ExprKind::FnRef(_) => true,
            ExprKind::Local(l) => {
                let t = self.locals[l.0 as usize].1;
                reads.insert(*l);
                // A resource or a thread has one owner, and a shared value
                // is reached only through its lock.
                !self.voidish(t)
                    && !self.p.types.holds_resource(t)
                    && !self.p.types.joins(t)
                    && !matches!(self.p.types.get(t), Ty::Handle(..) | Ty::Fixed(..))
            }
            ExprKind::Interp(ps) => ps.iter().all(|p| match p {
                InterpPart::Value(v) => self.plain(v, reads),
                _ => true,
            }),
            ExprKind::Unary(_, x)
            | ExprKind::Is(x, _)
            | ExprKind::Field(x, _)
            | ExprKind::Coerce(x)
            | ExprKind::Narrow(x)
            | ExprKind::ObjField(x, ..) => self.plain(x, reads),
            ExprKind::Binary { lhs, rhs, .. }
            | ExprKind::Concat(lhs, rhs)
            | ExprKind::Coalesce(lhs, rhs) => self.plain(lhs, reads) && self.plain(rhs, reads),
            ExprKind::Ternary(c, a, b) => {
                self.plain(c, reads) && self.plain(a, reads) && self.plain(b, reads)
            }
            ExprKind::Index { object, index, .. } => {
                self.plain(object, reads) && self.plain(index, reads)
            }
            ExprKind::Map(ps) => ps
                .iter()
                .all(|(k, v)| self.plain(k, reads) && self.plain(v, reads)),
            ExprKind::CallValue(f, xs) => {
                self.plain(f, reads) && xs.iter().all(|x| self.plain(x, reads))
            }
            ExprKind::Call(_, xs)
            | ExprKind::Record(_, xs)
            | ExprKind::Array(xs)
            | ExprKind::Set(xs)
            | ExprKind::Coll(_, xs)
            | ExprKind::New(_, xs)
            | ExprKind::Virtual { args: xs, .. }
            | ExprKind::IfaceCall { args: xs, .. }
            | ExprKind::Closure { captures: xs, .. } => all(xs),
            ExprKind::Builtin(b, xs) => {
                matches!(
                    b,
                    Builtin::Assert
                        | Builtin::PlainError
                        | Builtin::StrLen
                        | Builtin::StrIndex
                        | Builtin::Convert
                        | Builtin::Parse
                        | Builtin::EnumValue
                        | Builtin::EnumFrom(_)
                        | Builtin::Wrap
                        | Builtin::CauseText
                        | Builtin::FromEnd
                        | Builtin::TestEqual(_)
                        | Builtin::TestNear
                        | Builtin::TestIsError(_)
                        | Builtin::Identity
                        | Builtin::Prim(_)
                ) && all(xs)
            }
            _ => false,
        }
    }
}
