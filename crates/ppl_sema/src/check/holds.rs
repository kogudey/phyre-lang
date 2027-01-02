//! `@holds` (section 9.6): reads each function's annotations into
//! [`hir::HoldDecl`]s. The ownership pass then checks every use of what a
//! value holds.

use super::*;
use crate::types::Ty;

impl<'a> Checker<'a> {
    /// The holds of each function, and the class of each instance method.
    pub(crate) fn resolve_holds(
        &mut self,
        fns: &[hir::Function],
    ) -> (HashMap<u32, Vec<hir::HoldDecl>>, HashMap<u32, ClassId>) {
        let mut holds: HashMap<u32, Vec<hir::HoldDecl>> = HashMap::new();
        let mut methods_of = HashMap::new();
        for i in 0..self.fn_ast.len() {
            let (decl, class) = match self.fn_ast[i] {
                FnSrc::Plain(d) => (d, None),
                FnSrc::Method {
                    decl,
                    owner,
                    is_static,
                } => {
                    let c = match owner {
                        Owner::Class(c) if !is_static => {
                            methods_of.insert(i as u32, c);
                            Some(c)
                        }
                        _ => None,
                    };
                    if is_static || c.is_none() {
                        if let Some(anns) = self.holds_ann.get(&decl.name.span) {
                            let sp = anns[0].span;
                            self.error(sp, "`@holds` on a static method or a record's method names a parameter; only functions and the methods of classes and resources take it (section 9.6)");
                        }
                        continue;
                    }
                    (decl, c)
                }
                _ => continue,
            };
            let Some(anns) = self.holds_ann.get(&decl.name.span).cloned() else {
                continue;
            };
            let Some(f) = fns.get(i) else { continue };
            for a in anns {
                if let Some(h) = self.hold_decl(a, f, class) {
                    holds.entry(i as u32).or_default().push(h);
                }
            }
        }
        (holds, methods_of)
    }

    fn hold_decl(
        &mut self,
        a: &ast::Annotation,
        f: &hir::Function,
        class: Option<ClassId>,
    ) -> Option<hir::HoldDecl> {
        let Some(target) = a.names.first() else {
            self.error(
                a.span,
                "`@holds` names what the result holds: `@holds(this)`, `@holds(this, exec)` or `@holds(conn)` (section 9.6)",
            );
            return None;
        };
        // A method's parameter 0 is `this`; a plain function has none.
        let param = if target.name == "this" {
            if class.is_none() {
                self.error(
                    target.span,
                    "`this` exists only in a method; name the parameter the result holds (section 9.6)",
                );
                return None;
            }
            0
        } else {
            let skip = usize::from(class.is_some());
            match f
                .params
                .iter()
                .skip(skip)
                .position(|p| p.name == target.name)
            {
                Some(k) => k + skip,
                None => {
                    self.error(
                        target.span,
                        format!(
                            "`{}` has no parameter `{}` (section 9.6)",
                            f.name, target.name
                        ),
                    );
                    return None;
                }
            }
        };
        let p = &f.params[param];
        let held_class = match self.types.get(p.ty) {
            Ty::Class(c) if self.classes[c.0 as usize].resource => *c,
            _ => {
                let t = self.types.show(p.ty);
                self.error(
                    target.span,
                    format!("`@holds` works on resources, which have one owner, so every use can be followed; `{}` is `{}` (section 9.6)", target.name, t),
                );
                return None;
            }
        };
        if p.moved {
            self.error(
                target.span,
                format!("`{}` is a `move` parameter, so the function owns it and nothing is left to hold (section 9.6)", target.name),
            );
            return None;
        }
        if !self.types.holds_resource(f.ret) {
            let t = self.types.show(f.ret);
            self.error(
                a.span,
                format!("the result of `@holds` must be a resource, so it can be closed to end the hold; `{}` returns `{}` (section 9.6)", f.name, t),
            );
            return None;
        }
        let mut names = vec![];
        for n in &a.names[1..] {
            let ci = held_class.0 as usize;
            match self.class_info[ci].methods.get(&n.name) {
                Some(m) if !m.is_static => {
                    if !names.contains(&m.fn_id) {
                        names.push(m.fn_id);
                    }
                }
                _ => {
                    let cn = self.classes[ci].name.clone();
                    self.error(
                        n.span,
                        format!(
                            "resource `{}` has no method `{}` to hold (section 9.6)",
                            cn, n.name
                        ),
                    );
                    return None;
                }
            }
        }
        Some(hir::HoldDecl {
            param,
            names,
            span: a.span,
        })
    }
}
