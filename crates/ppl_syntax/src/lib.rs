//! The front end of the PPL compiler: lexing, parsing and printing.
//!
//! Section numbers in comments refer to the PPL Language Specification.

pub mod ast;
pub mod diag;
pub mod format;
pub mod lexer;
pub mod made;
pub mod parser;
pub mod printer;
pub mod span;
pub mod token;

pub use parser::{parse_file, parse_made, Parsed};
