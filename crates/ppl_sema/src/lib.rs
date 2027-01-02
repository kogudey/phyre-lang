//! The middle of the PPL compiler front end: name resolution, type checking
//! and narrowing (sections 3, 4, 5, 7 and 8 of the specification).

pub mod hir;
pub mod types;

mod check;
mod effects;
mod frozen;
mod joins;
mod keeps;
mod loans;
mod ownership;
mod setup;
mod sharing;
mod statics;

pub use check::{bad_utf8, bodies, check_file, check_program, check_tests, decls, names, read_in_project, Module, EMBED_LIMIT};
pub use statics::{kept_locals, param_use, ParamUse};
