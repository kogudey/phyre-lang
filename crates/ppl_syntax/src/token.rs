//! Tokens (section 2 of the specification).

use crate::span::Span;
use std::fmt;

#[derive(Clone, Copy, PartialEq, Eq, Debug, Hash)]
pub enum IntSuffix {
    I8,
    I16,
    I32,
    I64,
    U8,
    U16,
    U32,
    U64,
}

impl IntSuffix {
    pub fn as_str(self) -> &'static str {
        match self {
            IntSuffix::I8 => "i8",
            IntSuffix::I16 => "i16",
            IntSuffix::I32 => "i32",
            IntSuffix::I64 => "i64",
            IntSuffix::U8 => "u8",
            IntSuffix::U16 => "u16",
            IntSuffix::U32 => "u32",
            IntSuffix::U64 => "u64",
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Hash)]
pub enum FloatSuffix {
    F32,
    F64,
}

/// Units of a duration literal (section 2.4).
#[derive(Clone, Copy, PartialEq, Eq, Debug, Hash)]
pub enum DurationUnit {
    Ns,
    Us,
    Ms,
    S,
    M,
    H,
}

impl DurationUnit {
    pub fn as_str(self) -> &'static str {
        match self {
            DurationUnit::Ns => "ns",
            DurationUnit::Us => "us",
            DurationUnit::Ms => "ms",
            DurationUnit::S => "s",
            DurationUnit::M => "m",
            DurationUnit::H => "h",
        }
    }

    pub fn nanos(self) -> u128 {
        match self {
            DurationUnit::Ns => 1,
            DurationUnit::Us => 1_000,
            DurationUnit::Ms => 1_000_000,
            DurationUnit::S => 1_000_000_000,
            DurationUnit::M => 60_000_000_000,
            DurationUnit::H => 3_600_000_000_000,
        }
    }
}

/// One piece of a double-quoted string.
#[derive(Clone, PartialEq, Debug)]
pub enum StrPart {
    Text(String),
    /// `{a.b.c}`: a dotted path, each name with its span.
    Interp(Vec<(String, Span)>),
}

/// The three delimiter forms of a DSL block (section 14.1).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum DslForm {
    Plain,
    Bracket,
    Brace,
}

#[derive(Clone, PartialEq, Debug)]
pub struct DslToken {
    /// The block's name; `txt` for a bare `<: … :>` block.
    pub name: String,
    /// Written as `<:` with no name, which means `txt` (section 2.6).
    pub bare: bool,
    pub modes: Vec<String>,
    /// The one whitespace character (or `\r\n`) between the header and
    /// the text, empty when `:>` follows the header at once.
    pub sep: String,
    pub text: String,
    pub form: DslForm,
    /// The span of the text alone, inside the token's span.
    pub text_span: Span,
}

impl DslToken {
    /// The header as written: `<:name`, or `<:` for a bare block.
    pub fn head(&self) -> String {
        if self.bare {
            "<:".to_string()
        } else {
            format!("<:{}", self.name)
        }
    }

    /// The string a built-in `txt` block stands for (section 14.6), or the
    /// byte offset in `text` of a line that breaks the indentation rule.
    ///
    /// - A newline right after the header (`<:txt`, `[` or `{{`), with
    ///   only spaces before it, is dropped.
    /// - When the closing `:>` stands on a line of its own, the newline
    ///   before that line and the line's spaces are dropped, and the same
    ///   spaces are taken off the start of every line, so the block can be
    ///   indented with the code around it. A line that does not start with
    ///   them is an error, unless it holds only spaces.
    pub fn txt_value(&self) -> Result<String, usize> {
        let mut t: &str = &self.text;
        let mut base = 0;
        let sep_was_newline = self.sep.ends_with('\n');
        if !(self.form == DslForm::Plain && sep_was_newline) {
            if let Some(nl) = t.find('\n') {
                if t[..nl].chars().all(|c| c == ' ' || c == '\t' || c == '\r') {
                    base = nl + 1;
                    t = &t[nl + 1..];
                }
            }
        }
        let Some(last_nl) = t.rfind('\n') else {
            // The closing line right after the opening one: no lines.
            let opened = base > 0 || (self.form == DslForm::Plain && sep_was_newline);
            if opened && t.chars().all(|c| c == ' ' || c == '\t') {
                return Ok(String::new());
            }
            return Ok(t.to_string());
        };
        let indent = &t[last_nl + 1..];
        if !indent.chars().all(|c| c == ' ' || c == '\t') {
            return Ok(t.to_string());
        }
        let mut body = &t[..last_nl];
        if body.ends_with('\r') {
            body = &body[..body.len() - 1];
        }
        if indent.is_empty() {
            return Ok(body.to_string());
        }
        let mut out = String::with_capacity(body.len());
        let mut at = 0;
        for (i, line) in body.split('\n').enumerate() {
            if i > 0 {
                out.push('\n');
            }
            if let Some(rest) = line.strip_prefix(indent) {
                out.push_str(rest);
            } else if line
                .trim_end_matches('\r')
                .chars()
                .all(|c| c == ' ' || c == '\t')
            {
                if line.ends_with('\r') {
                    out.push('\r');
                }
            } else {
                return Err(base + at);
            }
            at += line.len() + 1;
        }
        Ok(out)
    }
}

macro_rules! keywords {
    ($($variant:ident = $text:literal,)*) => {
        #[derive(Clone, Copy, PartialEq, Eq, Debug, Hash)]
        pub enum Kw { $($variant,)* }

        impl Kw {
            pub fn from_str(s: &str) -> Option<Kw> {
                match s { $($text => Some(Kw::$variant),)* _ => None }
            }
            pub fn as_str(self) -> &'static str {
                match self { $(Kw::$variant => $text,)* }
            }
        }
    };
}

// Section 2.3.
keywords! {
    Abstract = "abstract", As = "as", Async = "async", Auto = "auto", Await = "await",
    Break = "break", Class = "class", Const = "const",
    Construct = "construct", Continue = "continue", Default = "default",
    Destruct = "destruct", Discard = "discard", Do = "do", Echo = "echo", Else = "else",
    Elseif = "elseif", Enum = "enum", Error = "error", Export = "export",
    Extend = "extend", Extends = "extends", Extern = "extern", False = "false",
    Final = "final", Fn = "fn", For = "for", Foreach = "foreach", If = "if",
    Implements = "implements", Import = "import", Init = "init", Interface = "interface",
    Is = "is", Lock = "lock", Move = "move", Namespace = "namespace",
    New = "new", Null = "null", Private = "private", Protected = "protected",
    Public = "public", Readonly = "readonly", Record = "record", Resource = "resource",
    Return = "return", Select = "select", Shared = "shared", Spawn = "spawn",
    Static = "static", Test = "test", This = "this", True = "true", Try = "try",
    Type = "type", Undefined = "undefined", Unsafe = "unsafe", Use = "use",
    Using = "using", Wait = "wait", Weak = "weak", While = "while", With = "with",
    Yield = "yield",
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Hash)]
pub enum Punct {
    Plus,
    Minus,
    Star,
    Slash,
    Percent,
    StarStar,
    PlusPlus,
    MinusMinus,
    EqEq,
    NotEq,
    Lt,
    Le,
    Gt,
    Ge,
    Spaceship,
    AndAnd,
    OrOr,
    Bang,
    Amp,
    Pipe,
    Caret,
    Tilde,
    Shl,
    Shr,
    Eq,
    PlusEq,
    MinusEq,
    StarEq,
    SlashEq,
    PercentEq,
    StarStarEq,
    AmpEq,
    PipeEq,
    CaretEq,
    ShlEq,
    ShrEq,
    Question,
    QuestionQuestion,
    Colon,
    Dot,
    Comma,
    Semi,
    LParen,
    RParen,
    LBracket,
    RBracket,
    LBrace,
    RBrace,
    FatArrow,
    Ellipsis,
    /// `..` in a slice, `a[1..5]` (Numeric work, A1).
    DotDot,
    /// `?.`, a member of a value that may be absent (section 5.8).
    QuestionDot,
    At,
}

impl Punct {
    pub fn as_str(self) -> &'static str {
        use Punct::*;
        match self {
            Plus => "+",
            Minus => "-",
            Star => "*",
            Slash => "/",
            Percent => "%",
            StarStar => "**",
            PlusPlus => "++",
            MinusMinus => "--",
            EqEq => "==",
            NotEq => "!=",
            Lt => "<",
            Le => "<=",
            Gt => ">",
            Ge => ">=",
            Spaceship => "<=>",
            AndAnd => "&&",
            OrOr => "||",
            Bang => "!",
            Amp => "&",
            Pipe => "|",
            Caret => "^",
            Tilde => "~",
            Shl => "<<",
            Shr => ">>",
            Eq => "=",
            PlusEq => "+=",
            MinusEq => "-=",
            StarEq => "*=",
            SlashEq => "/=",
            PercentEq => "%=",
            StarStarEq => "**=",
            AmpEq => "&=",
            PipeEq => "|=",
            CaretEq => "^=",
            ShlEq => "<<=",
            ShrEq => ">>=",
            Question => "?",
            QuestionQuestion => "??",
            Colon => ":",
            Dot => ".",
            Comma => ",",
            Semi => ";",
            LParen => "(",
            RParen => ")",
            LBracket => "[",
            RBracket => "]",
            LBrace => "{",
            RBrace => "}",
            FatArrow => "=>",
            Ellipsis => "...",
            DotDot => "..",
            QuestionDot => "?.",
            At => "@",
        }
    }
}

/// Punctuation ordered longest first, so the lexer can match greedily.
pub const PUNCTS: &[Punct] = {
    use Punct::*;
    &[
        StarStarEq,
        Spaceship,
        ShlEq,
        ShrEq,
        Ellipsis,
        DotDot,
        QuestionDot,
        StarStar,
        PlusPlus,
        MinusMinus,
        EqEq,
        NotEq,
        Le,
        Ge,
        AndAnd,
        OrOr,
        Shl,
        Shr,
        PlusEq,
        MinusEq,
        StarEq,
        SlashEq,
        PercentEq,
        AmpEq,
        PipeEq,
        CaretEq,
        QuestionQuestion,
        FatArrow,
        Plus,
        Minus,
        Star,
        Slash,
        Percent,
        Lt,
        Gt,
        Bang,
        Amp,
        Pipe,
        Caret,
        Tilde,
        Eq,
        Question,
        Colon,
        Dot,
        Comma,
        Semi,
        LParen,
        RParen,
        LBracket,
        RBracket,
        LBrace,
        RBrace,
        At,
    ]
};

#[derive(Clone, PartialEq, Debug)]
pub enum TokenKind {
    Ident(String),
    Keyword(Kw),
    Punct(Punct),
    /// Value and suffix; digits are already joined and converted.
    Int {
        value: u128,
        suffix: Option<IntSuffix>,
    },
    /// The literal text without `_` and without its suffix, so it can be parsed exactly later.
    Float {
        text: String,
        suffix: Option<FloatSuffix>,
    },
    Duration {
        value: u128,
        unit: DurationUnit,
    },
    Str(Vec<StrPart>),
    /// A single-quoted raw string.
    RawStr(String),
    Bytes(Vec<u8>),
    Dsl(Box<DslToken>),
    /// `…`, used in specification examples to elide code. Only produced when
    /// [`crate::lexer::LexOptions::allow_ellipsis`] is set.
    Elided,
    Eof,
}

#[derive(Clone, PartialEq, Debug)]
pub struct Token {
    pub kind: TokenKind,
    pub span: Span,
    /// `///` documentation lines directly before this token.
    pub doc: Option<String>,
}

impl fmt::Display for TokenKind {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            TokenKind::Ident(s) => write!(f, "name `{}`", s),
            TokenKind::Keyword(k) => write!(f, "`{}`", k.as_str()),
            TokenKind::Punct(p) => write!(f, "`{}`", p.as_str()),
            TokenKind::Int { .. } => write!(f, "integer literal"),
            TokenKind::Float { .. } => write!(f, "float literal"),
            TokenKind::Duration { .. } => write!(f, "duration literal"),
            TokenKind::Str(_) | TokenKind::RawStr(_) => write!(f, "string literal"),
            TokenKind::Bytes(_) => write!(f, "bytes literal"),
            TokenKind::Dsl(d) => write!(f, "`{}` block", d.head()),
            TokenKind::Elided => write!(f, "`…`"),
            TokenKind::Eof => write!(f, "end of file"),
        }
    }
}
