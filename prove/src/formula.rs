//! Restricted integer mathematics: lexer, parser, typed AST, Lean rendering.
//!
//! This module is the **only** mathematical parser in `marqdo-prove`. It
//! implements exactly the fixed first-version fragment of
//! `docs/DEVELOPMENT.md` §4: an optional single leading `\forall ... \in
//! \mathbb{Z}` binder followed by a closed proposition over arbitrary-precision
//! integers, integer variables, literals, parentheses, `+ - \cdot \times`,
//! constant natural exponents, comparisons, negation, conjunction, disjunction
//! and implication. No other LaTeX math is interpreted here: anything outside
//! the documented grammar is either an `Unsupported` (a construct the tool
//! deliberately does not model), a `Syntax` error (a malformed token sequence)
//! or a `FreeVariable` error (an identifier that no binder introduced). The
//! parser never rewrites, repairs or guesses at the author's intent.
//!
//! Design invariants:
//!
//! * Every parse produces one typed [`Goal`]; all input bytes must be consumed.
//! * Bound variables are resolved to de Bruijn-style indices at parse time and
//!   are renamed to internal `mqx0`, `mqx1`, ... names for Lean rendering, so no
//!   user-controlled identifier ever reaches generated Lean source.
//! * Parsing is deterministic and total: no `unwrap` on parsed input, no panics
//!   on arbitrary bytes, and every allocation is bounded by a token/digit budget
//!   before it happens.
//! * The syntax tree is small and explicitly bounded
//!   ([`limits::MAX_AST_DEPTH`], [`limits::MAX_FORMULA_TOKENS`],
//!   [`limits::MAX_VARS`], [`limits::MAX_LITERAL_DIGITS`],
//!   [`limits::MAX_EXPONENT`]); exceeding a budget is a `Budget` error rather
//!   than a crash.
//!
//! The module is deliberately dependency-light (`num-bigint` only) and keeps
//! rendering separate from parsing: [`Goal::lean_prop`] emits the fixed Lean 4
//! target wording (ASCII/Unicode as specified), [`Goal::normal`] emits the
//! deterministic human-readable normal form used in reports, and
//! [`Goal::evaluate`] performs an exact closed-instance evaluation used as a
//! cheap sanity check. The Lean kernel remains the authority for proofs; the
//! evaluator is only a diagnostic aid.

use num_bigint::BigInt;
use std::collections::{BTreeMap, BTreeSet};

use crate::{codes, limits, Span};

/// Result alias for the parser and renderers.
type FormulaResult<T> = std::result::Result<T, FormulaError>;

// ---------------------------------------------------------------------------
// Public typed AST
// ---------------------------------------------------------------------------

/// Binary comparison relation between two integer expressions.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Rel {
    Eq,
    Ne,
    Lt,
    Gt,
    Le,
    Ge,
}

impl Rel {
    /// The surface command for this relation (used only in diagnostics).
    fn command(self) -> &'static str {
        match self {
            Rel::Eq => "=",
            Rel::Ne => "\\neq",
            Rel::Lt => "<",
            Rel::Gt => ">",
            Rel::Le => "\\leq",
            Rel::Ge => "\\geq",
        }
    }

    /// The Unicode glyph used by the report normal form.
    fn glyph(self) -> &'static str {
        match self {
            Rel::Eq => "=",
            Rel::Ne => "≠",
            Rel::Lt => "<",
            Rel::Gt => ">",
            Rel::Le => "≤",
            Rel::Ge => "≥",
        }
    }
}

/// A typed integer expression (`Int` in Lean).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum IntExpr {
    /// Decimal literal. Carries no sign: unary minus is [`IntExpr::Neg`].
    Lit(BigInt),
    /// Bound variable, as an index into [`Goal::vars`] (binder order).
    Var(usize),
    Neg(Box<IntExpr>),
    Add(Box<IntExpr>, Box<IntExpr>),
    Sub(Box<IntExpr>, Box<IntExpr>),
    Mul(Box<IntExpr>, Box<IntExpr>),
    /// Constant natural exponent in `0..=limits::MAX_EXPONENT`.
    Pow(Box<IntExpr>, u32),
    /// A `\operatorname{name}(...)` model call: the alias is bound to an
    /// exact program-model definition elsewhere; arguments are integers.
    ModelCall {
        alias: String,
        args: Vec<IntExpr>,
    },
}

/// A typed proposition (`Prop` in Lean).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PropExpr {
    Cmp(Rel, IntExpr, IntExpr),
    Not(Box<PropExpr>),
    And(Box<PropExpr>, Box<PropExpr>),
    Or(Box<PropExpr>, Box<PropExpr>),
    Imp(Box<PropExpr>, Box<PropExpr>),
}

/// One parsed goal. `vars` is the binder order and `Var(i)` indexes into it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Goal {
    /// Bound variable names in binder order.
    pub vars: Vec<String>,
    /// The proposition body (binder already resolved to indices).
    pub body: PropExpr,
    /// The exact display-math payload text that was parsed.
    pub literal: String,
    /// Caller-supplied span of the display-math block in the source document.
    pub span: Span,
}

/// Classification of a formula failure. The variants map to stable diagnostic
/// codes through [`FormulaError::code`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FormulaErrorKind {
    Syntax,
    Unsupported,
    FreeVariable,
    Budget,
}

/// A structured formula failure: kind, explanation, byte offset into the
/// literal (when known) and an optional corrective hint.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FormulaError {
    pub kind: FormulaErrorKind,
    pub message: String,
    /// Byte offset into the literal where the problem starts.
    pub offset: Option<usize>,
    pub hint: Option<String>,
}

impl FormulaError {
    /// Stable diagnostic code for this failure.
    pub fn code(&self) -> &'static str {
        match self.kind {
            FormulaErrorKind::Syntax | FormulaErrorKind::Budget => codes::FORMULA_SYNTAX,
            FormulaErrorKind::Unsupported => codes::FORMULA_UNSUPPORTED,
            FormulaErrorKind::FreeVariable => codes::FORMULA_FREE_VARIABLE,
        }
    }

    fn new(
        kind: FormulaErrorKind,
        offset: Option<usize>,
        message: impl Into<String>,
    ) -> FormulaError {
        FormulaError {
            kind,
            message: message.into(),
            offset,
            hint: None,
        }
    }

    fn at(kind: FormulaErrorKind, offset: usize, message: impl Into<String>) -> FormulaError {
        FormulaError::new(kind, Some(offset), message)
    }

    fn with_hint(mut self, hint: impl Into<String>) -> FormulaError {
        self.hint = Some(hint.into());
        self
    }
}

impl std::fmt::Display for FormulaError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}: {}", self.code(), self.message)
    }
}

impl std::error::Error for FormulaError {}

fn syntax(offset: usize, message: impl Into<String>) -> FormulaError {
    FormulaError::at(FormulaErrorKind::Syntax, offset, message)
}

fn unsupported(offset: usize, message: impl Into<String>) -> FormulaError {
    FormulaError::at(FormulaErrorKind::Unsupported, offset, message)
}

fn budget(offset: usize, message: impl Into<String>) -> FormulaError {
    FormulaError::at(FormulaErrorKind::Budget, offset, message)
}

fn free_variable(offset: usize, name: &str) -> FormulaError {
    FormulaError::at(
        FormulaErrorKind::FreeVariable,
        offset,
        format!(
            "variable `{}` is not bound by the leading `\\forall` binder",
            excerpt(name)
        ),
    )
    .with_hint("add an explicit binder such as `\\forall x\\in\\mathbb{Z}, ...`; free variables have no integer domain")
}

// ---------------------------------------------------------------------------
// Lexer
// ---------------------------------------------------------------------------

/// One lexical token of the restricted grammar. Whitespace, `\,`, `\;`,
/// `\quad` and `\qquad` are not tokens: they are dropped by the lexer.
#[derive(Clone, Debug)]
enum Tok {
    Forall,
    In,
    Mathbb(char),
    Comma,
    Imp,
    Or,
    And,
    Neg,
    Rel(Rel),
    Plus,
    Minus,
    Star,
    Caret,
    LParen,
    RParen,
    LBrace,
    RBrace,
    /// A maximal run of ASCII digits (decimal only, no sign).
    Nat(String),
    /// A variable or model-name identifier: ASCII letter then letters/digits/`_`.
    Id(String),
    /// A `\operatorname{Id}` command, before its argument list.
    OperatorName(String),
}

#[derive(Clone, Debug)]
struct Token {
    tok: Tok,
    offset: usize,
}

/// Bounded excerpt of an identifier for diagnostics. Identifiers can be as long
/// as the whole payload, so messages never repeat unbounded user text verbatim.
fn excerpt(text: &str) -> String {
    const LIMIT: usize = 48;
    if text.len() <= LIMIT {
        return text.to_owned();
    }
    let mut end = LIMIT;
    while end > 0 && !text.is_char_boundary(end) {
        end -= 1;
    }
    format!("{}…", &text[..end])
}

/// Human-readable token description for diagnostics. Does not include raw
/// multi-kilobyte literal text: only bounded excerpts.
fn tok_name(tok: &Tok) -> String {
    match tok {
        Tok::Forall => "`\\forall`".to_owned(),
        Tok::In => "`\\in`".to_owned(),
        Tok::Mathbb(c) => format!("`\\mathbb{{{c}}}`"),
        Tok::Comma => "`,`".to_owned(),
        Tok::Imp => "`\\Rightarrow`".to_owned(),
        Tok::Or => "`\\lor`".to_owned(),
        Tok::And => "`\\land`".to_owned(),
        Tok::Neg => "`\\neg`".to_owned(),
        Tok::Rel(rel) => format!("`{}`", rel.command()),
        Tok::Plus => "`+`".to_owned(),
        Tok::Minus => "`-`".to_owned(),
        Tok::Star => "`\\cdot`/`\\times`".to_owned(),
        Tok::Caret => "`^`".to_owned(),
        Tok::LParen => "`(`".to_owned(),
        Tok::RParen => "`)`".to_owned(),
        Tok::LBrace => "`{`".to_owned(),
        Tok::RBrace => "`}`".to_owned(),
        Tok::Nat(text) => {
            if text.len() > 8 {
                "a number".to_owned()
            } else {
                format!("the number `{text}`")
            }
        }
        Tok::Id(name) => format!("the identifier `{}`", excerpt(name)),
        Tok::OperatorName(name) => {
            format!("the model call `\\operatorname{{{}}}`", excerpt(name))
        }
    }
}

/// Lex one `\...` command starting at `start` (which must point at the
/// backslash). Returns the token and the next byte offset, `None` for an
/// ignored formatting command.
fn lex_command(text: &str, start: usize) -> FormulaResult<(Option<Tok>, usize)> {
    let bytes = text.as_bytes();
    let j = start + 1;
    if j >= bytes.len() {
        return Err(syntax(
            start,
            "the formula ends with a dangling backslash; expected a LaTeX command name",
        ));
    }
    if !bytes[j].is_ascii_alphabetic() {
        // Non-alphabetic escapes: only the four documented formatting commands
        // are ignored; everything else is unsupported math.
        return match bytes[j] {
            b',' | b';' => Ok((None, j + 1)),
            other => Err(unsupported(
                start,
                format!(
                    "backslash escape `\\{}` is not supported; only `\\,`, `\\;`, `\\quad` and `\\qquad` are ignored formatting commands",
                    if other.is_ascii_graphic() {
                        (other as char).to_string()
                    } else {
                        format!("U+{other:02X}")
                    }
                ),
            )),
        };
    }
    let mut k = j + 1;
    while k < bytes.len() && bytes[k].is_ascii_alphabetic() {
        k += 1;
    }
    let name = &text[j..k];
    let token = match name {
        "forall" => Tok::Forall,
        "in" => Tok::In,
        "Rightarrow" => Tok::Imp,
        "lor" => Tok::Or,
        "land" => Tok::And,
        "neg" => Tok::Neg,
        "neq" => Tok::Rel(Rel::Ne),
        "leq" => Tok::Rel(Rel::Le),
        "geq" => Tok::Rel(Rel::Ge),
        "cdot" | "times" => Tok::Star,
        "quad" | "qquad" => return Ok((None, k)),
        "mathbb" => {
            if k >= bytes.len() || bytes[k] != b'{' {
                return Err(syntax(
                    k,
                    "expected `{` after `\\mathbb`; write a domain such as `\\mathbb{Z}`",
                ));
            }
            let mut p = k + 1;
            if p >= bytes.len() {
                return Err(syntax(p, "expected a domain letter after `\\mathbb{`"));
            }
            let letter = bytes[p];
            if !letter.is_ascii_alphabetic() {
                return Err(unsupported(
                    p,
                    "the number domain after `\\mathbb{` must be a letter; only `\\mathbb{Z}` is supported",
                ));
            }
            p += 1;
            if p >= bytes.len() || bytes[p] != b'}' {
                return Err(syntax(
                    p,
                    "expected `}` to close the domain; write e.g. `\\mathbb{Z}`",
                ));
            }
            return Ok((Some(Tok::Mathbb(letter as char)), p + 1));
        }
        "operatorname" => {
            if k >= bytes.len() || bytes[k] != b'{' {
                return Err(syntax(
                    k,
                    "`\\operatorname` must be followed by a function name in braces, e.g. `\\operatorname{square}(x)`",
                ));
            }
            let mut p = k + 1;
            if p >= bytes.len() || !bytes[p].is_ascii_alphabetic() {
                return Err(syntax(
                    p.min(bytes.len()),
                    "`\\operatorname{...}` requires an ASCII identifier starting with a letter, e.g. `\\operatorname{square}`",
                ));
            }
            let id_start = p;
            p += 1;
            while p < bytes.len() && (bytes[p].is_ascii_alphanumeric() || bytes[p] == b'_') {
                p += 1;
            }
            let id = text[id_start..p].to_owned();
            if p >= bytes.len() || bytes[p] != b'}' {
                return Err(syntax(
                    p.min(bytes.len()),
                    "expected `}` to close `\\operatorname{...}`",
                ));
            }
            return Ok((Some(Tok::OperatorName(id)), p + 1));
        }
        _ => {
            return Err(unsupported(
                start,
                format!(
                    "LaTeX command `\\{name}` is not supported by the first-version integer fragment"
                ),
            ));
        }
    };
    Ok((Some(token), k))
}

/// Tokenize the whole literal. Rejects unknown constructs and enforces the
/// lexical token budget before the parser runs.
fn lex(text: &str) -> FormulaResult<Vec<Token>> {
    let bytes = text.as_bytes();
    let mut tokens: Vec<Token> = Vec::new();
    let mut i = 0usize;
    while i < bytes.len() {
        let b = bytes[i];
        if matches!(b, b' ' | b'\t' | b'\r' | b'\n') {
            i += 1;
            continue;
        }
        let start = i;
        let token = if b == b'\\' {
            let (token, next) = lex_command(text, start)?;
            i = next;
            match token {
                Some(token) => token,
                None => continue,
            }
        } else if b.is_ascii_digit() {
            let mut j = i + 1;
            while j < bytes.len() && bytes[j].is_ascii_digit() {
                j += 1;
            }
            let digits = &text[i..j];
            if digits == "0"
                && j < bytes.len()
                && (bytes[j] == b'x' || bytes[j] == b'X')
                && (j + 1 >= bytes.len() || bytes[j + 1].is_ascii_hexdigit())
            {
                return Err(unsupported(
                    start,
                    "hexadecimal literals are not supported; write integers in decimal notation",
                ));
            }
            if digits.len() > limits::MAX_LITERAL_DIGITS {
                return Err(budget(
                    start,
                    format!(
                        "integer literal has {} digits, exceeding the limit of {}",
                        digits.len(),
                        limits::MAX_LITERAL_DIGITS
                    ),
                ));
            }
            i = j;
            Tok::Nat(digits.to_owned())
        } else if b.is_ascii_alphabetic() {
            let mut j = i + 1;
            while j < bytes.len() && (bytes[j].is_ascii_alphanumeric() || bytes[j] == b'_') {
                j += 1;
            }
            let id = &text[i..j];
            i = j;
            Tok::Id(id.to_owned())
        } else {
            i += 1;
            match b {
                b',' => Tok::Comma,
                b'+' => Tok::Plus,
                b'-' => Tok::Minus,
                b'^' => Tok::Caret,
                b'(' => Tok::LParen,
                b')' => Tok::RParen,
                b'{' => Tok::LBrace,
                b'}' => Tok::RBrace,
                b'<' => Tok::Rel(Rel::Lt),
                b'>' => Tok::Rel(Rel::Gt),
                b'=' => Tok::Rel(Rel::Eq),
                b'*' => {
                    return Err(unsupported(
                        start,
                        "the `*`/`**` operators are not supported; write `\\cdot` (or `\\times`) for products and `^` for exponentiation",
                    ));
                }
                b'/' => {
                    return Err(unsupported(
                        start,
                        "division (`/`, `//`) is not supported by the integer fragment",
                    ));
                }
                b'%' => {
                    return Err(unsupported(
                        start,
                        "the remainder operator `%` is not supported by the integer fragment",
                    ));
                }
                b'_' => {
                    return Err(unsupported(
                        start,
                        "subscripts are not supported; identifier names may contain `_` but subscripts such as `x_{1}` are not part of the grammar",
                    ));
                }
                b'$' => {
                    return Err(unsupported(
                        start,
                        "a `$` delimiter is not part of a display-math payload; exactly one formula literal is expected",
                    ));
                }
                b'.' => {
                    return Err(unsupported(
                        start,
                        "decimal points are not supported; only arbitrary-precision integer literals are modelled",
                    ));
                }
                _ => {
                    if b.is_ascii() {
                        return Err(unsupported(
                            start,
                            format!(
                                "character `{}` (U+{b:04X}) is not supported in a formula",
                                b as char
                            ),
                        ));
                    }
                    let ch = match text[start..].chars().next() {
                        Some(ch) => ch,
                        None => {
                            return Err(syntax(
                                start,
                                "invalid UTF-8 byte at the end of the formula",
                            ))
                        }
                    };
                    return Err(unsupported(
                        start,
                        format!(
                            "non-ASCII character `{ch}` (U+{:04X}) is not supported; the formula fragment is ASCII-only and uses commands such as `\\geq`",
                            ch as u32
                        ),
                    ));
                }
            }
        };
        tokens.push(Token {
            tok: token,
            offset: start,
        });
        if tokens.len() > limits::MAX_FORMULA_TOKENS {
            return Err(budget(
                start,
                format!(
                    "formula has more than {} lexical tokens",
                    limits::MAX_FORMULA_TOKENS
                ),
            ));
        }
    }
    Ok(tokens)
}

// ---------------------------------------------------------------------------
// Parser
// ---------------------------------------------------------------------------

/// Lean/Marqdo words that may not name a bound variable. This prevents Lean
/// keyword injection through binder names and mirrors the documented list.
const RESERVED: &[&str] = &[
    "forall",
    "fun",
    "let",
    "match",
    "with",
    "in",
    "Prop",
    "Type",
    "Sort",
    "Int",
    "Nat",
    "true",
    "false",
    "if",
    "then",
    "else",
    "do",
    "return",
    "axiom",
    "theorem",
    "def",
    "by",
    "have",
    "show",
    "calc",
    "from",
    "at",
    "using",
    "open",
    "namespace",
    "section",
    "end",
    "variable",
    "universe",
    "quot",
    "sorry",
];

/// An integer expression together with its AST depth (used for the depth
/// budget; parentheses do not add nodes).
struct PInt {
    expr: IntExpr,
    depth: usize,
}

/// A proposition together with its AST depth.
struct PProp {
    expr: PropExpr,
    depth: usize,
}

/// Parser over the token vector. `nest` counts only constructs that recurse
/// (`(`, `\neg`, unary `-`, model-call argument lists and the right operand of
/// `\Rightarrow`), so grammar frames stay bounded while the *AST* depth budget
/// is enforced separately and reports the documented `Budget` kind.
struct Parser<'a> {
    literal: &'a str,
    tokens: Vec<Token>,
    pos: usize,
    nest: usize,
    vars: Vec<String>,
}

impl<'a> Parser<'a> {
    fn new(literal: &'a str, tokens: Vec<Token>) -> Parser<'a> {
        Parser {
            literal,
            tokens,
            pos: 0,
            nest: 0,
            vars: Vec::new(),
        }
    }

    fn peek(&self) -> Option<&Tok> {
        self.tokens.get(self.pos).map(|token| &token.tok)
    }

    fn tok_offset(&self) -> usize {
        self.tokens
            .get(self.pos)
            .map_or(self.literal.len(), |token| token.offset)
    }

    fn at_end(&self) -> bool {
        self.pos >= self.tokens.len()
    }

    fn bump(&mut self) {
        if self.pos < self.tokens.len() {
            self.pos += 1;
        }
    }

    /// Increment the recursive-construct depth. This is the stack-safety guard
    /// as well as a budget: deep parentheses/negations are rejected as `Budget`
    /// instead of risking a stack overflow.
    fn enter_nest(&mut self, offset: usize) -> FormulaResult<()> {
        self.nest += 1;
        if self.nest > limits::MAX_AST_DEPTH {
            return Err(budget(
                offset,
                format!(
                    "formula nesting depth exceeds the limit of {}",
                    limits::MAX_AST_DEPTH
                ),
            ));
        }
        Ok(())
    }

    fn leave_nest(&mut self) {
        self.nest = self.nest.saturating_sub(1);
    }

    /// Check the AST depth budget after building a node.
    fn check_depth(&self, depth: usize, offset: usize) -> FormulaResult<()> {
        if depth > limits::MAX_AST_DEPTH {
            return Err(budget(
                offset,
                format!(
                    "formula AST depth exceeds the limit of {}",
                    limits::MAX_AST_DEPTH
                ),
            ));
        }
        Ok(())
    }

    /// True when the binder region (bounded by the first non-binder token)
    /// contains `\in`, which distinguishes a missing domain (unsupported) from a
    /// merely malformed binder (syntax).
    fn binder_has_domain(&self) -> bool {
        for token in &self.tokens[self.pos..] {
            match &token.tok {
                Tok::Id(_) | Tok::Comma | Tok::Mathbb(_) => {}
                Tok::In => return true,
                _ => return false,
            }
        }
        false
    }

    fn parse_goal(mut self, span: Span) -> FormulaResult<Goal> {
        if self.at_end() {
            return Err(syntax(
                0,
                "the formula is empty; one display-math block must contain exactly one integer proposition",
            ));
        }
        if matches!(self.peek(), Some(Tok::Forall)) {
            let forall_offset = self.tok_offset();
            self.bump();
            if !self.binder_has_domain() {
                return Err(unsupported(
                    forall_offset,
                    "the `\\forall` binder is missing its domain; write `\\forall x\\in\\mathbb{Z}, ...` (only the integer domain `\\mathbb{Z}` is supported)",
                ));
            }
            loop {
                let Some(token) = self.peek() else {
                    return Err(syntax(
                        self.literal.len(),
                        "expected a variable name after `\\forall`",
                    ));
                };
                let Tok::Id(name) = token else {
                    return Err(syntax(
                        self.tok_offset(),
                        format!(
                            "expected a variable name after `\\forall`, found {}",
                            tok_name(token)
                        ),
                    ));
                };
                let name = name.clone();
                let offset = self.tok_offset();
                if RESERVED.contains(&name.as_str()) {
                    return Err(syntax(
                        offset,
                        format!(
                            "`{}` is a reserved Lean/Marqdo word and cannot be used as a bound variable",
                            excerpt(&name)
                        ),
                    ));
                }
                if self.vars.iter().any(|existing| existing == &name) {
                    return Err(syntax(
                        offset,
                        format!(
                            "duplicate bound variable `{}`; each `\\forall` variable may be bound only once",
                            excerpt(&name)
                        ),
                    ));
                }
                self.vars.push(name);
                if self.vars.len() > limits::MAX_VARS {
                    return Err(budget(
                        offset,
                        format!("`\\forall` binds more than {} variables", limits::MAX_VARS),
                    ));
                }
                self.bump();
                if matches!(self.peek(), Some(Tok::Comma)) {
                    self.bump();
                    continue;
                }
                break;
            }
            match self.peek() {
                Some(Tok::In) => self.bump(),
                Some(token) => {
                    return Err(syntax(
                        self.tok_offset(),
                        format!(
                            "expected `,` or `\\in` after the quantified variables, found {}",
                            tok_name(token)
                        ),
                    ));
                }
                None => {
                    return Err(syntax(
                        self.literal.len(),
                        "expected `\\in\\mathbb{Z}` after the quantified variables",
                    ));
                }
            }
            let (domain, domain_offset) = match self.peek() {
                Some(Tok::Mathbb(letter)) => {
                    let letter = *letter;
                    let offset = self.tok_offset();
                    self.bump();
                    (letter, offset)
                }
                Some(token) => {
                    return Err(syntax(
                        self.tok_offset(),
                        format!(
                            "expected the integer domain `\\mathbb{{Z}}` after `\\in`, found {}",
                            tok_name(token)
                        ),
                    ));
                }
                None => {
                    return Err(syntax(
                        self.literal.len(),
                        "expected the integer domain `\\mathbb{Z}` after `\\in`",
                    ));
                }
            };
            if domain != 'Z' {
                return Err(unsupported(domain_offset, domain_unsupported(domain)));
            }
            match self.peek() {
                Some(Tok::Comma) => self.bump(),
                Some(token) => {
                    return Err(syntax(
                        self.tok_offset(),
                        format!(
                            "expected `,` after the domain `\\mathbb{{Z}}` (write `\\forall x\\in\\mathbb{{Z}}, ...`), found {}",
                            tok_name(token)
                        ),
                    ));
                }
                None => {
                    return Err(syntax(
                        self.literal.len(),
                        "expected `,` after the domain `\\mathbb{Z}` (write `\\forall x\\in\\mathbb{Z}, ...`)",
                    ));
                }
            }
        }
        if self.at_end() {
            if self.vars.is_empty() {
                return Err(syntax(
                    self.literal.len(),
                    "the formula is empty; one display-math block must contain exactly one integer proposition",
                ));
            }
            return Err(syntax(
                self.literal.len(),
                "the formula ends after the `\\forall` binder; expected a proposition",
            ));
        }
        let body = self.parse_imp()?;
        if let Some(token) = self.peek() {
            let offset = self.tok_offset();
            if matches!(token, Tok::Forall) {
                return Err(unsupported(
                    offset,
                    "only one leading `\\forall` binder is supported; nested or repeated quantifiers are not part of the first-version fragment",
                ));
            }
            return Err(syntax(
                offset,
                format!(
                    "unexpected token {} after the end of the formula; the whole display-math payload must be exactly one proposition (implicit multiplication such as `2x` is not supported)",
                    tok_name(token)
                ),
            ));
        }
        Ok(Goal {
            vars: self.vars,
            body: body.expr,
            literal: self.literal.to_owned(),
            span,
        })
    }

    // -- propositions ------------------------------------------------------

    fn parse_imp(&mut self) -> FormulaResult<PProp> {
        let lhs = self.parse_or()?;
        if matches!(self.peek(), Some(Tok::Imp)) {
            let offset = self.tok_offset();
            self.bump();
            self.enter_nest(offset)?;
            let rhs = self.parse_imp();
            self.leave_nest();
            let rhs = rhs?;
            let depth = 1 + lhs.depth.max(rhs.depth);
            self.check_depth(depth, offset)?;
            return Ok(PProp {
                expr: PropExpr::Imp(Box::new(lhs.expr), Box::new(rhs.expr)),
                depth,
            });
        }
        Ok(lhs)
    }

    fn parse_or(&mut self) -> FormulaResult<PProp> {
        let mut lhs = self.parse_and()?;
        while matches!(self.peek(), Some(Tok::Or)) {
            let offset = self.tok_offset();
            self.bump();
            let rhs = self.parse_and()?;
            let depth = 1 + lhs.depth.max(rhs.depth);
            self.check_depth(depth, offset)?;
            lhs = PProp {
                expr: PropExpr::Or(Box::new(lhs.expr), Box::new(rhs.expr)),
                depth,
            };
        }
        Ok(lhs)
    }

    fn parse_and(&mut self) -> FormulaResult<PProp> {
        let mut lhs = self.parse_not()?;
        while matches!(self.peek(), Some(Tok::And)) {
            let offset = self.tok_offset();
            self.bump();
            let rhs = self.parse_not()?;
            let depth = 1 + lhs.depth.max(rhs.depth);
            self.check_depth(depth, offset)?;
            lhs = PProp {
                expr: PropExpr::And(Box::new(lhs.expr), Box::new(rhs.expr)),
                depth,
            };
        }
        Ok(lhs)
    }

    fn parse_not(&mut self) -> FormulaResult<PProp> {
        if matches!(self.peek(), Some(Tok::Neg)) {
            let offset = self.tok_offset();
            self.bump();
            if self.at_end()
                || matches!(
                    self.peek(),
                    Some(Tok::RParen)
                        | Some(Tok::And)
                        | Some(Tok::Or)
                        | Some(Tok::Imp)
                        | Some(Tok::Comma)
                        | Some(Tok::RBrace)
                )
            {
                return Err(syntax(
                    offset,
                    "`\\neg` must be applied to a proposition such as `\\neg (x = 0)`, not to an integer expression",
                ));
            }
            self.enter_nest(offset)?;
            let inner = self.parse_not();
            self.leave_nest();
            let inner = match inner {
                Ok(inner) => inner,
                Err(error) if error.kind == FormulaErrorKind::Syntax => {
                    return Err(syntax(
                        error.offset.unwrap_or(offset),
                        format!(
                            "`\\neg` requires a proposition after it (for example `\\neg (x = 0)`): {}",
                            error.message
                        ),
                    ));
                }
                Err(error) => return Err(error),
            };
            let depth = 1 + inner.depth;
            self.check_depth(depth, offset)?;
            return Ok(PProp {
                expr: PropExpr::Not(Box::new(inner.expr)),
                depth,
            });
        }
        self.parse_atom_prop()
    }

    /// `AtomProp = "(" Imp ")" | Compare`, with bounded backtracking: a leading
    /// `(` is first tried as a proposition parenthesis; if that fails with a
    /// syntax error it is reinterpreted as the start of an integer comparison
    /// (`(x+1) = 0`). Budget/unsupported/free-variable errors are never
    /// swallowed by the backtracking.
    fn parse_atom_prop(&mut self) -> FormulaResult<PProp> {
        if matches!(self.peek(), Some(Tok::LParen)) {
            let save = self.pos;
            let offset = self.tok_offset();
            self.bump();
            self.enter_nest(offset)?;
            let inner = self.parse_imp();
            self.leave_nest();
            match inner {
                Ok(prop) => {
                    if matches!(self.peek(), Some(Tok::RParen)) {
                        self.bump();
                        return Ok(prop);
                    }
                    self.pos = save;
                }
                Err(error) if error.kind == FormulaErrorKind::Syntax => {
                    self.pos = save;
                }
                Err(error) => return Err(error),
            }
        }
        self.parse_compare()
    }

    fn parse_compare(&mut self) -> FormulaResult<PProp> {
        let offset = self.tok_offset();
        let lhs = self.parse_sum()?;
        let rel = match self.peek() {
            Some(Tok::Rel(rel)) => {
                let rel = *rel;
                self.bump();
                rel
            }
            Some(Tok::In) => {
                return Err(unsupported(
                    self.tok_offset(),
                    "set membership `\\in` is supported only in the leading `\\forall ... \\in \\mathbb{Z}` binder",
                ));
            }
            Some(token) => {
                if is_integer_term_start(token) {
                    return Err(syntax(
                        self.tok_offset(),
                        "implicit multiplication is not supported; write `\\cdot` or `\\times` between factors (for example `2 \\cdot x`)",
                    ));
                }
                return Err(syntax(
                    self.tok_offset(),
                    format!(
                        "expected a comparison operator (`=`, `\\neq`, `<`, `>`, `\\leq`, `\\geq`) after the integer expression, found {}",
                        tok_name(token)
                    ),
                ));
            }
            None => {
                return Err(syntax(
                    self.literal.len(),
                    "expected a comparison operator (`=`, `\\neq`, `<`, `>`, `\\leq`, `\\geq`) but the formula ended; a proposition needs a comparison",
                ));
            }
        };
        let rhs = self.parse_sum()?;
        if matches!(self.peek(), Some(Tok::Rel(_))) {
            return Err(syntax(
                self.tok_offset(),
                "comparison operators cannot be chained; write the conjunction explicitly, e.g. `0 < x \\land x < 1` instead of `0 < x < 1`",
            ));
        }
        let depth = 1 + lhs.depth.max(rhs.depth);
        self.check_depth(depth, offset)?;
        Ok(PProp {
            expr: PropExpr::Cmp(rel, lhs.expr, rhs.expr),
            depth,
        })
    }

    // -- integer expressions ----------------------------------------------

    fn parse_sum(&mut self) -> FormulaResult<PInt> {
        let mut lhs = self.parse_product()?;
        loop {
            let op = match self.peek() {
                Some(Tok::Plus) => Some(true),
                Some(Tok::Minus) => Some(false),
                _ => None,
            };
            let Some(is_add) = op else { break };
            let offset = self.tok_offset();
            self.bump();
            let rhs = self.parse_product()?;
            let depth = 1 + lhs.depth.max(rhs.depth);
            self.check_depth(depth, offset)?;
            let expr = if is_add {
                IntExpr::Add(Box::new(lhs.expr), Box::new(rhs.expr))
            } else {
                IntExpr::Sub(Box::new(lhs.expr), Box::new(rhs.expr))
            };
            lhs = PInt { expr, depth };
        }
        Ok(lhs)
    }

    fn parse_product(&mut self) -> FormulaResult<PInt> {
        let mut lhs = self.parse_signed()?;
        while matches!(self.peek(), Some(Tok::Star)) {
            let offset = self.tok_offset();
            self.bump();
            let rhs = self.parse_signed()?;
            let depth = 1 + lhs.depth.max(rhs.depth);
            self.check_depth(depth, offset)?;
            lhs = PInt {
                expr: IntExpr::Mul(Box::new(lhs.expr), Box::new(rhs.expr)),
                depth,
            };
        }
        Ok(lhs)
    }

    fn parse_signed(&mut self) -> FormulaResult<PInt> {
        if matches!(self.peek(), Some(Tok::Minus)) {
            let offset = self.tok_offset();
            self.bump();
            self.enter_nest(offset)?;
            let inner = self.parse_signed();
            self.leave_nest();
            let inner = inner?;
            let depth = 1 + inner.depth;
            self.check_depth(depth, offset)?;
            return Ok(PInt {
                expr: IntExpr::Neg(Box::new(inner.expr)),
                depth,
            });
        }
        self.parse_power()
    }

    fn parse_power(&mut self) -> FormulaResult<PInt> {
        let base = self.parse_atom_int()?;
        if matches!(self.peek(), Some(Tok::Caret)) {
            let caret_offset = self.tok_offset();
            self.bump();
            let exponent = self.parse_exponent(caret_offset)?;
            let depth = 1 + base.depth;
            self.check_depth(depth, caret_offset)?;
            return Ok(PInt {
                expr: IntExpr::Pow(Box::new(base.expr), exponent),
                depth,
            });
        }
        Ok(base)
    }

    fn parse_exponent(&mut self, caret_offset: usize) -> FormulaResult<u32> {
        if self.at_end() {
            return Err(syntax(
                self.literal.len(),
                "expected an exponent after `^`; a bare exponent is one digit (`x^2`) and a multi-digit exponent needs braces (`x^{12}`)",
            ));
        }
        match self.peek() {
            Some(Tok::Nat(text)) => {
                let text = text.clone();
                let offset = self.tok_offset();
                self.bump();
                if text.len() != 1 {
                    return Err(syntax(
                        offset,
                        format!(
                            "an unbraced exponent must be a single digit; write `x^{{{text}}}` instead of `x^{text}`"
                        ),
                    ));
                }
                let digit = match text.bytes().next() {
                    Some(digit) => digit,
                    None => {
                        return Err(syntax(offset, "expected a single-digit exponent after `^`"))
                    }
                };
                Ok(u32::from(digit - b'0'))
            }
            Some(Tok::LBrace) => {
                self.bump();
                let Some(Tok::Nat(text)) = self.peek() else {
                    return Err(syntax(
                        self.tok_offset(),
                        "expected a natural-number exponent inside `{...}`, e.g. `x^{12}`",
                    ));
                };
                let text = text.clone();
                let offset = self.tok_offset();
                self.bump();
                let value = exponent_value(&text, offset)?;
                match self.peek() {
                    Some(Tok::RBrace) => self.bump(),
                    Some(token) => {
                        return Err(syntax(
                            self.tok_offset(),
                            format!("expected `}}` to close the exponent, found {}", tok_name(token)),
                        ));
                    }
                    None => {
                        return Err(syntax(
                            self.literal.len(),
                            "expected `}` to close the exponent",
                        ));
                    }
                }
                Ok(value)
            }
            Some(token) => Err(syntax(
                self.tok_offset(),
                format!(
                    "expected an exponent after `^`, found {}; write a single digit or braces such as `x^{{12}}`",
                    tok_name(token)
                ),
            )),
            None => Err(syntax(
                self.literal.len(),
                format!(
                    "expected an exponent after `^` (offset {caret_offset}); write a single digit or braces such as `x^{{12}}`"
                ),
            )),
        }
    }

    fn parse_atom_int(&mut self) -> FormulaResult<PInt> {
        let Some(token) = self.peek() else {
            return Err(syntax(
                self.literal.len(),
                "expected an integer expression but the formula ended",
            ));
        };
        let token = token.clone();
        let offset = self.tok_offset();
        match token {
            Tok::Nat(text) => {
                self.bump();
                let Some(value) = BigInt::parse_bytes(text.as_bytes(), 10) else {
                    return Err(syntax(offset, "invalid decimal integer literal"));
                };
                Ok(PInt {
                    expr: IntExpr::Lit(value),
                    depth: 1,
                })
            }
            Tok::Id(name) => {
                self.bump();
                if matches!(self.peek(), Some(Tok::LBrace)) {
                    return Err(unsupported(
                        self.tok_offset(),
                        "subscripts are not supported; identifiers are plain ASCII names (letters, digits and `_`) without a following `{...}`",
                    ));
                }
                let Some(index) = self.vars.iter().position(|bound| bound == &name) else {
                    return Err(free_variable(offset, &name));
                };
                Ok(PInt {
                    expr: IntExpr::Var(index),
                    depth: 1,
                })
            }
            Tok::LParen => {
                self.bump();
                self.enter_nest(offset)?;
                let inner = self.parse_sum();
                self.leave_nest();
                let inner = inner?;
                match self.peek() {
                    Some(Tok::RParen) => self.bump(),
                    Some(token) => {
                        let found = tok_name(token);
                        return Err(syntax(
                            self.tok_offset(),
                            format!(
                                "expected `)` to close the integer parenthesis opened at byte {offset}, found {found}"
                            ),
                        ));
                    }
                    None => {
                        return Err(syntax(
                            self.literal.len(),
                            format!(
                                "expected `)` to close the integer parenthesis opened at byte {offset}"
                            ),
                        ));
                    }
                }
                Ok(inner)
            }
            Tok::OperatorName(alias) => {
                self.bump();
                if !matches!(self.peek(), Some(Tok::LParen)) {
                    return Err(syntax(
                        self.tok_offset(),
                        format!(
                            "`\\operatorname{{{}}}` must be applied to an argument list, e.g. `\\operatorname{{{}}}(x)`",
                            excerpt(&alias),
                            excerpt(&alias)
                        ),
                    ));
                }
                self.bump();
                self.enter_nest(offset)?;
                let parsed_args = self.parse_call_args();
                self.leave_nest();
                let parsed_args = parsed_args?;
                let depth = 1 + parsed_args
                    .iter()
                    .map(|arg| arg.depth)
                    .max()
                    .unwrap_or(0);
                self.check_depth(depth, offset)?;
                let args = parsed_args.into_iter().map(|arg| arg.expr).collect();
                Ok(PInt {
                    expr: IntExpr::ModelCall { alias, args },
                    depth,
                })
            }
            Tok::Forall => Err(unsupported(
                offset,
                "nested or repeated `\\forall` is not supported; the first version allows only one leading `\\forall` binder",
            )),
            Tok::Mathbb(letter) => Err(unsupported(
                offset,
                format!(
                    "the domain `\\mathbb{{{letter}}}` may appear only in the leading `\\forall ... \\in \\mathbb{{Z}}` binder"
                ),
            )),
            Tok::In => Err(unsupported(
                offset,
                "set membership `\\in` is supported only in the leading `\\forall ... \\in \\mathbb{Z}` binder",
            )),
            other => Err(syntax(
                offset,
                format!(
                    "expected an integer expression (a number, a bound variable, `( ... )` or a `\\operatorname{{...}}` model call), found {}",
                    tok_name(&other)
                ),
            )),
        }
    }

    fn parse_call_args(&mut self) -> FormulaResult<Vec<PInt>> {
        let mut args = Vec::new();
        if matches!(self.peek(), Some(Tok::RParen)) {
            self.bump();
            return Ok(args);
        }
        loop {
            let arg = self.parse_sum()?;
            args.push(arg);
            match self.peek() {
                Some(Tok::Comma) => self.bump(),
                Some(Tok::RParen) => {
                    self.bump();
                    return Ok(args);
                }
                Some(token) => {
                    return Err(syntax(
                        self.tok_offset(),
                        format!(
                            "expected `,` or `)` in the model-call argument list, found {}",
                            tok_name(token)
                        ),
                    ));
                }
                None => {
                    return Err(syntax(
                        self.literal.len(),
                        "expected `)` to close the model-call argument list",
                    ));
                }
            }
        }
    }
}

/// Parse a braced exponent decimal string, enforcing the documented exponent
/// bound as an `Unsupported` (never truncating).
fn exponent_value(text: &str, offset: usize) -> FormulaResult<u32> {
    let significant = text.trim_start_matches('0');
    if significant.len() > 2 {
        return Err(unsupported(
            offset,
            format!(
                "exponent `{text}` exceeds the maximum supported exponent {}",
                limits::MAX_EXPONENT
            ),
        ));
    }
    let value: u32 = if significant.is_empty() {
        0
    } else {
        match significant.parse::<u32>() {
            Ok(value) => value,
            Err(_) => {
                return Err(unsupported(
                    offset,
                    format!(
                        "exponent `{text}` exceeds the maximum supported exponent {}",
                        limits::MAX_EXPONENT
                    ),
                ))
            }
        }
    };
    if value > limits::MAX_EXPONENT {
        return Err(unsupported(
            offset,
            format!(
                "exponent `{text}` exceeds the maximum supported exponent {}",
                limits::MAX_EXPONENT
            ),
        ));
    }
    Ok(value)
}

/// Does this token start an integer term? Used to turn `2x`/`a b` style token
/// sequences into a clear implicit-multiplication syntax error.
fn is_integer_term_start(tok: &Tok) -> bool {
    matches!(
        tok,
        Tok::Nat(_) | Tok::Id(_) | Tok::OperatorName(_) | Tok::LParen
    )
}

/// Message for an unsupported numeric domain named after `\mathbb{...}`.
fn domain_unsupported(letter: char) -> String {
    match letter {
        'R' => "the real-number domain `\\mathbb{R}` is not supported; the first version reasons only about integers `\\mathbb{Z}`".to_owned(),
        'N' => "the natural-number domain `\\mathbb{N}` is not supported; write the integers `\\mathbb{Z}` and any non-negativity premise explicitly".to_owned(),
        'Q' => "the rational-number domain `\\mathbb{Q}` is not supported; the first version reasons only about integers `\\mathbb{Z}`".to_owned(),
        'C' => "the complex-number domain `\\mathbb{C}` is not supported; the first version reasons only about integers `\\mathbb{Z}`".to_owned(),
        other => format!("the number domain `\\mathbb{{{other}}}` is not supported; only the integer domain `\\mathbb{{Z}}` is supported"),
    }
}

/// Validate an identifier produced by the parser: ASCII letter then ASCII
/// letters/digits/underscore.
fn is_ascii_id(name: &str) -> bool {
    let mut bytes = name.bytes();
    match bytes.next() {
        Some(first) if first.is_ascii_alphabetic() => {}
        _ => return false,
    }
    bytes.all(|byte| byte.is_ascii_alphanumeric() || byte == b'_')
}

/// Validate a Lean definition name supplied through the alias map before it is
/// placed into generated source. The map is internal/trusted, but generated
/// source must stay structured even if a caller passes something odd.
fn is_valid_lean_def_name(name: &str) -> bool {
    if name.is_empty() || name == "sorry" || name == "axiom" {
        return false;
    }
    !name
        .chars()
        .any(|ch| ch.is_whitespace() || ch.is_control() || matches!(ch, '(' | ')' | '"' | '\\'))
}

// ---------------------------------------------------------------------------
// Normal-form rendering (reports and tests)
// ---------------------------------------------------------------------------

const PROP_IMP: i32 = 0;
const PROP_OR: i32 = 1;
const PROP_AND: i32 = 2;
const PROP_NOT: i32 = 3;
const PROP_CMP: i32 = 4;

const INT_SUM: i32 = 1;
const INT_MUL: i32 = 2;
const INT_NEG: i32 = 3;
const INT_POW: i32 = 4;
const INT_ATOM: i32 = 5;

fn prop_precedence(prop: &PropExpr) -> i32 {
    match prop {
        PropExpr::Imp(_, _) => PROP_IMP,
        PropExpr::Or(_, _) => PROP_OR,
        PropExpr::And(_, _) => PROP_AND,
        PropExpr::Not(_) => PROP_NOT,
        PropExpr::Cmp(_, _, _) => PROP_CMP,
    }
}

fn int_precedence(expr: &IntExpr) -> i32 {
    match expr {
        IntExpr::Add(_, _) | IntExpr::Sub(_, _) => INT_SUM,
        IntExpr::Mul(_, _) => INT_MUL,
        IntExpr::Neg(_) => INT_NEG,
        IntExpr::Pow(_, _) => INT_POW,
        IntExpr::Lit(_) | IntExpr::Var(_) | IntExpr::ModelCall { .. } => INT_ATOM,
    }
}

fn render_prop_normal(prop: &PropExpr, vars: &[String], min_precedence: i32, out: &mut String) {
    let precedence = prop_precedence(prop);
    let parenthesize = precedence < min_precedence;
    if parenthesize {
        out.push('(');
    }
    match prop {
        PropExpr::Cmp(rel, lhs, rhs) => {
            render_int_normal(lhs, vars, INT_SUM, out);
            out.push(' ');
            out.push_str(rel.glyph());
            out.push(' ');
            render_int_normal(rhs, vars, INT_SUM, out);
        }
        PropExpr::Not(inner) => {
            out.push('¬');
            out.push('(');
            render_prop_normal(inner, vars, PROP_IMP, out);
            out.push(')');
        }
        PropExpr::And(lhs, rhs) => {
            render_prop_normal(lhs, vars, PROP_AND, out);
            out.push_str(" ∧ ");
            render_prop_normal(rhs, vars, PROP_AND, out);
        }
        PropExpr::Or(lhs, rhs) => {
            render_prop_normal(lhs, vars, PROP_OR, out);
            out.push_str(" ∨ ");
            render_prop_normal(rhs, vars, PROP_OR, out);
        }
        PropExpr::Imp(lhs, rhs) => {
            render_prop_normal(lhs, vars, PROP_NOT + 1, out);
            out.push_str(" → ");
            render_prop_normal(rhs, vars, PROP_IMP, out);
        }
    }
    if parenthesize {
        out.push(')');
    }
}

fn render_int_normal(expr: &IntExpr, vars: &[String], min_precedence: i32, out: &mut String) {
    let precedence = int_precedence(expr);
    let parenthesize = precedence < min_precedence;
    if parenthesize {
        out.push('(');
    }
    match expr {
        IntExpr::Lit(value) => out.push_str(&value.to_string()),
        IntExpr::Var(index) => match vars.get(*index) {
            Some(name) => out.push_str(name),
            None => {
                // Defensive: only reachable for hand-built ASTs; never panic.
                out.push('m');
                out.push('q');
                out.push('x');
                out.push_str(&index.to_string());
            }
        },
        IntExpr::Neg(inner) => {
            out.push('-');
            render_int_normal(inner, vars, INT_NEG + 1, out);
        }
        IntExpr::Add(lhs, rhs) => {
            render_int_normal(lhs, vars, INT_SUM, out);
            out.push_str(" + ");
            render_int_normal(rhs, vars, INT_MUL, out);
        }
        IntExpr::Sub(lhs, rhs) => {
            render_int_normal(lhs, vars, INT_SUM, out);
            out.push_str(" - ");
            render_int_normal(rhs, vars, INT_MUL, out);
        }
        IntExpr::Mul(lhs, rhs) => {
            render_int_normal(lhs, vars, INT_MUL, out);
            out.push_str(" · ");
            render_int_normal(rhs, vars, INT_NEG, out);
        }
        IntExpr::Pow(base, exponent) => {
            render_int_normal(base, vars, INT_ATOM, out);
            out.push('^');
            out.push_str(&exponent.to_string());
        }
        IntExpr::ModelCall { alias, args } => {
            out.push_str(alias);
            out.push('(');
            for (position, arg) in args.iter().enumerate() {
                if position > 0 {
                    out.push_str(", ");
                }
                render_int_normal(arg, vars, INT_SUM, out);
            }
            out.push(')');
        }
    }
    if parenthesize {
        out.push(')');
    }
}

// ---------------------------------------------------------------------------
// Lean rendering
// ---------------------------------------------------------------------------

fn render_prop_lean(
    prop: &PropExpr,
    var_count: usize,
    aliases: &BTreeMap<String, String>,
    out: &mut String,
) -> FormulaResult<()> {
    match prop {
        PropExpr::Cmp(rel, lhs, rhs) => {
            out.push('(');
            render_int_lean(lhs, var_count, aliases, out)?;
            out.push(' ');
            out.push_str(rel.glyph());
            out.push(' ');
            render_int_lean(rhs, var_count, aliases, out)?;
            out.push(')');
        }
        PropExpr::Not(inner) => {
            out.push_str("¬(");
            render_prop_lean(inner, var_count, aliases, out)?;
            out.push(')');
        }
        PropExpr::And(lhs, rhs) => {
            out.push('(');
            render_prop_lean(lhs, var_count, aliases, out)?;
            out.push_str(" ∧ ");
            render_prop_lean(rhs, var_count, aliases, out)?;
            out.push(')');
        }
        PropExpr::Or(lhs, rhs) => {
            out.push('(');
            render_prop_lean(lhs, var_count, aliases, out)?;
            out.push_str(" ∨ ");
            render_prop_lean(rhs, var_count, aliases, out)?;
            out.push(')');
        }
        PropExpr::Imp(lhs, rhs) => {
            out.push('(');
            render_prop_lean(lhs, var_count, aliases, out)?;
            out.push_str(" → ");
            render_prop_lean(rhs, var_count, aliases, out)?;
            out.push(')');
        }
    }
    Ok(())
}

fn render_int_lean(
    expr: &IntExpr,
    var_count: usize,
    aliases: &BTreeMap<String, String>,
    out: &mut String,
) -> FormulaResult<()> {
    match expr {
        IntExpr::Lit(value) => {
            out.push('(');
            out.push_str(&value.to_string());
            out.push_str(" : Int)");
        }
        IntExpr::Var(index) => {
            if *index >= var_count {
                return Err(FormulaError::new(
                    FormulaErrorKind::Unsupported,
                    None,
                    "internal variable index is out of range while rendering the Lean goal",
                ));
            }
            out.push_str("mqx");
            out.push_str(&index.to_string());
        }
        IntExpr::Neg(inner) => {
            out.push_str("(- ");
            render_int_lean(inner, var_count, aliases, out)?;
            out.push(')');
        }
        IntExpr::Add(lhs, rhs) => {
            out.push('(');
            render_int_lean(lhs, var_count, aliases, out)?;
            out.push_str(" + ");
            render_int_lean(rhs, var_count, aliases, out)?;
            out.push(')');
        }
        IntExpr::Sub(lhs, rhs) => {
            out.push('(');
            render_int_lean(lhs, var_count, aliases, out)?;
            out.push_str(" - ");
            render_int_lean(rhs, var_count, aliases, out)?;
            out.push(')');
        }
        IntExpr::Mul(lhs, rhs) => {
            out.push('(');
            render_int_lean(lhs, var_count, aliases, out)?;
            out.push_str(" * ");
            render_int_lean(rhs, var_count, aliases, out)?;
            out.push(')');
        }
        IntExpr::Pow(base, exponent) => {
            out.push('(');
            render_int_lean(base, var_count, aliases, out)?;
            out.push_str(" ^ (");
            out.push_str(&exponent.to_string());
            out.push_str(" : Nat))");
        }
        IntExpr::ModelCall { alias, args } => {
            if !is_ascii_id(alias) {
                return Err(FormulaError::new(
                    FormulaErrorKind::Unsupported,
                    None,
                    format!(
                        "model-call name `{}` is not a valid ASCII identifier",
                        excerpt(alias)
                    ),
                ));
            }
            let Some(lean_name) = aliases.get(alias) else {
                return Err(FormulaError::new(
                    FormulaErrorKind::Unsupported,
                    None,
                    format!(
                        "model function `{}` is not bound to a Lean definition; declare it in the proof dependency list and pass its exact signature",
                        excerpt(alias)
                    ),
                ));
            };
            if !is_valid_lean_def_name(lean_name) {
                return Err(FormulaError::new(
                    FormulaErrorKind::Unsupported,
                    None,
                    format!(
                        "the Lean definition name bound to model function `{}` is not a safe Lean identifier",
                        excerpt(alias)
                    ),
                ));
            }
            out.push('(');
            out.push_str(lean_name);
            for arg in args {
                out.push(' ');
                render_int_lean(arg, var_count, aliases, out)?;
            }
            out.push(')');
        }
    }
    Ok(())
}

// ---------------------------------------------------------------------------
// Alias collection and evaluation
// ---------------------------------------------------------------------------

fn collect_aliases_int(expr: &IntExpr, aliases: &mut BTreeSet<String>) {
    match expr {
        IntExpr::Lit(_) | IntExpr::Var(_) => {}
        IntExpr::Neg(inner) => collect_aliases_int(inner, aliases),
        IntExpr::Add(lhs, rhs) | IntExpr::Sub(lhs, rhs) | IntExpr::Mul(lhs, rhs) => {
            collect_aliases_int(lhs, aliases);
            collect_aliases_int(rhs, aliases);
        }
        IntExpr::Pow(base, _) => collect_aliases_int(base, aliases),
        IntExpr::ModelCall { alias, args } => {
            aliases.insert(alias.clone());
            for arg in args {
                collect_aliases_int(arg, aliases);
            }
        }
    }
}

fn collect_aliases_prop(prop: &PropExpr, aliases: &mut BTreeSet<String>) {
    match prop {
        PropExpr::Cmp(_, lhs, rhs) => {
            collect_aliases_int(lhs, aliases);
            collect_aliases_int(rhs, aliases);
        }
        PropExpr::Not(inner) => collect_aliases_prop(inner, aliases),
        PropExpr::And(lhs, rhs) | PropExpr::Or(lhs, rhs) | PropExpr::Imp(lhs, rhs) => {
            collect_aliases_prop(lhs, aliases);
            collect_aliases_prop(rhs, aliases);
        }
    }
}

/// Upper bound on the bit length of any intermediate value during
/// [`Goal::evaluate`]. Values beyond it are absurd artefacts of a pathological
/// instance, not mathematics: returning `None` is preferable to unbounded
/// allocation.
const MAX_EVAL_BITS: u64 = 1_000_000;

fn eval_int(expr: &IntExpr, values: &[BigInt]) -> Option<BigInt> {
    match expr {
        IntExpr::Lit(value) => {
            if value.bits() > MAX_EVAL_BITS {
                return None;
            }
            Some(value.clone())
        }
        IntExpr::Var(index) => {
            let value = values.get(*index)?;
            if value.bits() > MAX_EVAL_BITS {
                return None;
            }
            Some(value.clone())
        }
        IntExpr::Neg(inner) => {
            let value = eval_int(inner, values)?;
            Some(-value)
        }
        IntExpr::Add(lhs, rhs) => {
            let left = eval_int(lhs, values)?;
            let right = eval_int(rhs, values)?;
            let value = left + right;
            if value.bits() > MAX_EVAL_BITS {
                return None;
            }
            Some(value)
        }
        IntExpr::Sub(lhs, rhs) => {
            let left = eval_int(lhs, values)?;
            let right = eval_int(rhs, values)?;
            let value = left - right;
            if value.bits() > MAX_EVAL_BITS {
                return None;
            }
            Some(value)
        }
        IntExpr::Mul(lhs, rhs) => {
            let left = eval_int(lhs, values)?;
            let right = eval_int(rhs, values)?;
            if left.bits().saturating_add(right.bits()) > MAX_EVAL_BITS {
                return None;
            }
            let value = left * right;
            if value.bits() > MAX_EVAL_BITS {
                return None;
            }
            Some(value)
        }
        IntExpr::Pow(base, exponent) => {
            if *exponent > limits::MAX_EXPONENT {
                return None;
            }
            let base = eval_int(base, values)?;
            if base.bits().saturating_mul(u64::from(*exponent)) > MAX_EVAL_BITS {
                return None;
            }
            let value = base.pow(*exponent);
            if value.bits() > MAX_EVAL_BITS {
                return None;
            }
            Some(value)
        }
        IntExpr::ModelCall { .. } => None,
    }
}

fn eval_prop(prop: &PropExpr, values: &[BigInt]) -> Option<bool> {
    match prop {
        PropExpr::Cmp(rel, lhs, rhs) => {
            let left = eval_int(lhs, values)?;
            let right = eval_int(rhs, values)?;
            Some(match rel {
                Rel::Eq => left == right,
                Rel::Ne => left != right,
                Rel::Lt => left < right,
                Rel::Gt => left > right,
                Rel::Le => left <= right,
                Rel::Ge => left >= right,
            })
        }
        PropExpr::Not(inner) => Some(!eval_prop(inner, values)?),
        PropExpr::And(lhs, rhs) => {
            let left = eval_prop(lhs, values)?;
            let right = eval_prop(rhs, values)?;
            Some(left && right)
        }
        PropExpr::Or(lhs, rhs) => {
            let left = eval_prop(lhs, values)?;
            let right = eval_prop(rhs, values)?;
            Some(left || right)
        }
        PropExpr::Imp(lhs, rhs) => {
            let left = eval_prop(lhs, values)?;
            let right = eval_prop(rhs, values)?;
            Some(!left || right)
        }
    }
}

// ---------------------------------------------------------------------------
// Public entry point and Goal methods
// ---------------------------------------------------------------------------

/// Parse one display-math payload into a typed [`Goal`]. The entire literal
/// must be consumed; trailing tokens are an error. `span` is the source span of
/// the display-math block, preserved verbatim on the returned goal.
pub fn parse(literal: &str, span: Span) -> std::result::Result<Goal, FormulaError> {
    let tokens = lex(literal)?;
    if tokens.is_empty() {
        return Err(syntax(
            0,
            "the formula is empty; one display-math block must contain exactly one integer proposition",
        ));
    }
    Parser::new(literal, tokens).parse_goal(span)
}

impl Goal {
    /// Names used in `\operatorname{...}` calls, sorted and deduplicated.
    pub fn used_aliases(&self) -> BTreeSet<String> {
        let mut aliases = BTreeSet::new();
        collect_aliases_prop(&self.body, &mut aliases);
        aliases
    }

    /// Lean 4 source for the proposition, using only the fixed grammar
    /// specified for the backend.
    ///
    /// Bound variables are renamed to `mqx0`, `mqx1`, ... in binder order, so
    /// no user-controlled identifier is ever emitted. Returns an `Unsupported`
    /// error when a model-call alias is absent from `aliases`.
    pub fn lean_prop(
        &self,
        aliases: &BTreeMap<String, String>,
    ) -> std::result::Result<String, FormulaError> {
        let mut out = String::new();
        if !self.vars.is_empty() {
            out.push('∀');
            for index in 0..self.vars.len() {
                out.push(' ');
                out.push_str("mqx");
                out.push_str(&index.to_string());
            }
            out.push_str(" : Int, ");
        }
        render_prop_lean(&self.body, self.vars.len(), aliases, &mut out)?;
        Ok(out)
    }

    /// Deterministic, human-readable normalized statement used in reports.
    pub fn normal(&self) -> String {
        let mut out = String::new();
        if !self.vars.is_empty() {
            out.push('∀');
            for name in &self.vars {
                out.push(' ');
                out.push_str(name);
            }
            out.push_str(" : ℤ, ");
        }
        render_prop_normal(&self.body, &self.vars, PROP_IMP, &mut out);
        out
    }

    /// Top-level antecedents of the closed proposition, in order, rendered with
    /// the same surface syntax as [`Goal::normal`]. Display premises only: no
    /// logical rewriting takes place.
    pub fn premises(&self) -> Vec<String> {
        let mut premises = Vec::new();
        let mut current = &self.body;
        while let PropExpr::Imp(lhs, rhs) = current {
            let mut rendered = String::new();
            render_prop_normal(lhs, &self.vars, PROP_IMP, &mut rendered);
            premises.push(rendered);
            current = rhs;
        }
        premises
    }

    /// Evaluate the proposition after substituting one integer per bound
    /// variable. Returns `None` when a model call remains, when the assignment
    /// length does not match, or when an absurd intermediate value is produced.
    pub fn evaluate(&self, values: &[BigInt]) -> Option<bool> {
        if values.len() != self.vars.len() {
            return None;
        }
        eval_prop(&self.body, values)
    }

    /// True when the goal has an explicit outer universal binder.
    pub fn is_universally_quantified(&self) -> bool {
        !self.vars.is_empty()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{codes, Span};
    use std::collections::{BTreeMap, BTreeSet};

    const FIXTURE_SQUARE: &str = "\\forall x\\in\\mathbb{Z},\\quad x^2\\geq 0";
    const FIXTURE_ADD: &str =
        "\\forall a,b\\in\\mathbb{Z},\\quad (a\\geq0\\land b\\geq0)\\Rightarrow a+b\\geq0";

    fn fixture_span(literal: &str) -> Span {
        Span::new(100, 100 + literal.len())
    }

    fn ok(literal: &str) -> Goal {
        match parse(literal, fixture_span(literal)) {
            Ok(goal) => goal,
            Err(error) => panic!(
                "expected `{literal}` to parse, got {:?}: {}",
                error.kind, error.message
            ),
        }
    }

    fn err(literal: &str) -> FormulaError {
        match parse(literal, fixture_span(literal)) {
            Ok(goal) => panic!(
                "expected `{literal}` to fail, but it parsed as `{}`",
                goal.normal()
            ),
            Err(error) => error,
        }
    }

    fn err_kind(literal: &str, kind: FormulaErrorKind) -> FormulaError {
        let error = err(literal);
        assert_eq!(
            error.kind, kind,
            "literal `{literal}` produced {:?} ({}), expected {:?}",
            error.kind, error.message, kind
        );
        error
    }

    fn aliases(pairs: &[(&str, &str)]) -> BTreeMap<String, String> {
        pairs
            .iter()
            .map(|(alias, lean)| ((*alias).to_owned(), (*lean).to_owned()))
            .collect()
    }

    fn no_aliases() -> BTreeMap<String, String> {
        BTreeMap::new()
    }

    fn ten_pow(exponent: u32) -> BigInt {
        let mut value = BigInt::from(1);
        for _ in 0..exponent {
            value *= BigInt::from(10);
        }
        value
    }

    // -- required fixture tests -------------------------------------------

    #[test]
    fn parses_square_fixture() {
        let goal = ok(FIXTURE_SQUARE);
        assert_eq!(goal.vars, vec!["x".to_owned()]);
        assert_eq!(
            goal.lean_prop(&no_aliases()).expect("lean_prop"),
            "∀ mqx0 : Int, ((mqx0 ^ (2 : Nat)) ≥ (0 : Int))"
        );
        assert_eq!(goal.normal(), "∀ x : ℤ, x^2 ≥ 0");
        assert!(goal.premises().is_empty());
        assert!(goal.is_universally_quantified());
        assert_eq!(goal.literal, FIXTURE_SQUARE);
        assert_eq!(goal.span, fixture_span(FIXTURE_SQUARE));
    }

    #[test]
    fn parses_add_fixture() {
        let goal = ok(FIXTURE_ADD);
        assert_eq!(goal.vars, vec!["a".to_owned(), "b".to_owned()]);
        assert_eq!(
            goal.lean_prop(&no_aliases()).expect("lean_prop"),
            "∀ mqx0 mqx1 : Int, (((mqx0 ≥ (0 : Int)) ∧ (mqx1 ≥ (0 : Int))) → ((mqx0 + mqx1) ≥ (0 : Int)))"
        );
        assert_eq!(goal.normal(), "∀ a b : ℤ, (a ≥ 0 ∧ b ≥ 0) → a + b ≥ 0");
        assert_eq!(goal.premises(), vec!["a ≥ 0 ∧ b ≥ 0".to_owned()]);
        assert!(goal.is_universally_quantified());
    }

    #[test]
    fn fixture_premises_are_display_only() {
        // A conjunction inside an implication has exactly one displayed premise.
        let goal = ok(FIXTURE_ADD);
        assert_eq!(goal.premises().len(), 1);
        // A goal whose body is not an implication has no premises.
        assert!(ok(FIXTURE_SQUARE).premises().is_empty());
        // Right-associated implication chain: every antecedent is listed in order.
        let chained = ok("1=1\\Rightarrow 2=2\\Rightarrow 3=3");
        assert_eq!(
            chained.premises(),
            vec!["1 = 1".to_owned(), "2 = 2".to_owned()]
        );
    }

    #[test]
    fn fixture_spans_and_literals_are_preserved() {
        let literal = "  \\forall x\\in\\mathbb{Z}, x = 0  ";
        let span = Span::new(7, 7 + literal.len());
        let goal = parse(literal, span).expect("parse");
        assert_eq!(goal.span, span);
        assert_eq!(goal.literal, literal);
    }

    // -- precedence and associativity -------------------------------------

    #[test]
    fn unary_minus_binds_weaker_than_power() {
        let goal = ok("\\forall x\\in\\mathbb{Z}, -x^2 \\geq 0");
        assert_eq!(
            goal.lean_prop(&no_aliases()).expect("lean_prop"),
            "∀ mqx0 : Int, ((- (mqx0 ^ (2 : Nat))) ≥ (0 : Int))"
        );
        assert_eq!(goal.normal(), "∀ x : ℤ, -x^2 ≥ 0");
    }

    #[test]
    fn parenthesized_negative_base_of_power() {
        let goal = ok("\\forall x\\in\\mathbb{Z}, (-x)^2 \\geq 0");
        assert_eq!(
            goal.lean_prop(&no_aliases()).expect("lean_prop"),
            "∀ mqx0 : Int, (((- mqx0) ^ (2 : Nat)) ≥ (0 : Int))"
        );
        assert_eq!(goal.normal(), "∀ x : ℤ, (-x)^2 ≥ 0");
    }

    #[test]
    fn subtraction_is_left_associative() {
        let goal = ok("\\forall a,b,c\\in\\mathbb{Z}, a-b-c = 0");
        assert_eq!(
            goal.lean_prop(&no_aliases()).expect("lean_prop"),
            "∀ mqx0 mqx1 mqx2 : Int, (((mqx0 - mqx1) - mqx2) = (0 : Int))"
        );
        assert_eq!(goal.normal(), "∀ a b c : ℤ, a - b - c = 0");
    }

    #[test]
    fn implication_is_right_associative() {
        let goal = ok("1=1\\Rightarrow 2=2\\Rightarrow 3=3");
        assert_eq!(
            goal.lean_prop(&no_aliases()).expect("lean_prop"),
            "(((1 : Int) = (1 : Int)) → (((2 : Int) = (2 : Int)) → ((3 : Int) = (3 : Int))))"
        );
        assert_eq!(goal.normal(), "1 = 1 → 2 = 2 → 3 = 3");
        assert_eq!(goal.vars, Vec::<String>::new());
    }

    #[test]
    fn conjunction_binds_tighter_than_disjunction() {
        let goal = ok("1=1\\land 2=2\\lor 3=3");
        assert_eq!(
            goal.lean_prop(&no_aliases()).expect("lean_prop"),
            "((((1 : Int) = (1 : Int)) ∧ ((2 : Int) = (2 : Int))) ∨ ((3 : Int) = (3 : Int)))"
        );
        assert_eq!(goal.normal(), "1 = 1 ∧ 2 = 2 ∨ 3 = 3");
    }

    #[test]
    fn double_negation() {
        let goal = ok("\\neg\\neg 1=1");
        assert_eq!(
            goal.lean_prop(&no_aliases()).expect("lean_prop"),
            "¬(¬(((1 : Int) = (1 : Int))))"
        );
        assert_eq!(goal.normal(), "¬(¬(1 = 1))");
    }

    #[test]
    fn negation_of_comparison_with_and_without_parentheses() {
        let bare = ok("\\forall x\\in\\mathbb{Z}, \\neg x = 0");
        let wrapped = ok("\\forall x\\in\\mathbb{Z}, \\neg (x = 0)");
        assert_eq!(bare.normal(), "∀ x : ℤ, ¬(x = 0)");
        assert_eq!(bare.normal(), wrapped.normal());
        assert_eq!(
            bare.lean_prop(&no_aliases()).expect("lean_prop"),
            wrapped.lean_prop(&no_aliases()).expect("lean_prop")
        );
    }

    #[test]
    fn normal_form_precedence_details() {
        let goal = ok("\\forall x\\in\\mathbb{Z}, -(x+1) = -x - 1");
        assert_eq!(goal.normal(), "∀ x : ℤ, -(x + 1) = -x - 1");

        let product = ok("\\forall x\\in\\mathbb{Z}, x\\cdot(x+2) = 0");
        assert_eq!(product.normal(), "∀ x : ℤ, x · (x + 2) = 0");

        let nested = ok("\\forall x\\in\\mathbb{Z}, x + (x + 1) = 0");
        assert_eq!(nested.normal(), "∀ x : ℤ, x + (x + 1) = 0");
    }

    // -- exponents ---------------------------------------------------------

    #[test]
    fn exponent_forms() {
        let braced = ok("\\forall x\\in\\mathbb{Z}, x^{12} = 0");
        assert!(
            braced
                .lean_prop(&no_aliases())
                .expect("lean_prop")
                .contains("(mqx0 ^ (12 : Nat))"),
            "braced 12-digit exponent must render as a Nat power"
        );
        let single = ok("\\forall x\\in\\mathbb{Z}, x^9 = 0");
        assert!(single
            .lean_prop(&no_aliases())
            .expect("lean_prop")
            .contains("(mqx0 ^ (9 : Nat))"));
        let zero = ok("\\forall x\\in\\mathbb{Z}, x^0 = 0");
        assert!(zero
            .lean_prop(&no_aliases())
            .expect("lean_prop")
            .contains("(mqx0 ^ (0 : Nat))"));
        let max = ok("\\forall x\\in\\mathbb{Z}, x^{16} = 0");
        assert!(max
            .lean_prop(&no_aliases())
            .expect("lean_prop")
            .contains("(mqx0 ^ (16 : Nat))"));
    }

    #[test]
    fn exponent_errors() {
        let multiline = err_kind(
            "\\forall x\\in\\mathbb{Z}, x^12 = 0",
            FormulaErrorKind::Syntax,
        );
        assert!(
            multiline.message.contains("braces") || multiline.message.contains('{'),
            "message should explain that multi-digit exponents need braces: {}",
            multiline.message
        );
        let too_big = err_kind(
            "\\forall x\\in\\mathbb{Z}, x^{17} = 0",
            FormulaErrorKind::Unsupported,
        );
        assert!(
            too_big.message.contains("16"),
            "message should name the exponent limit: {}",
            too_big.message
        );
        err_kind(
            "\\forall x\\in\\mathbb{Z}, x^{} = 0",
            FormulaErrorKind::Syntax,
        );
        err_kind(
            "\\forall x\\in\\mathbb{Z}, x^{12 = 0",
            FormulaErrorKind::Syntax,
        );
        err_kind(
            "\\forall x\\in\\mathbb{Z}, x^ = 0",
            FormulaErrorKind::Syntax,
        );
    }

    // -- rejection tests ---------------------------------------------------

    #[test]
    fn rejects_free_variables() {
        let error = err_kind("x^2\\geq0", FormulaErrorKind::FreeVariable);
        assert_eq!(error.code(), codes::FORMULA_FREE_VARIABLE);
        assert!(error.hint.is_some());
        assert!(error.message.contains('x'));
        err_kind(
            "\\forall x\\in\\mathbb{Z}, x + y = 0",
            FormulaErrorKind::FreeVariable,
        );
        // The `A^2 = I` matrix-looking input is not guessed: it is a free symbol.
        err_kind("A^2=I", FormulaErrorKind::FreeVariable);
    }

    #[test]
    fn rejects_unsupported_domains() {
        let real = err_kind(
            "\\forall x\\in\\mathbb{R}, x^2\\geq0",
            FormulaErrorKind::Unsupported,
        );
        assert_eq!(real.code(), codes::FORMULA_UNSUPPORTED);
        assert!(real.message.contains("\\mathbb{R}"));
        assert!(real.message.contains("integers"));
        err_kind(
            "\\forall x\\in\\mathbb{N}, x = 0",
            FormulaErrorKind::Unsupported,
        );
        err_kind(
            "\\forall x\\in\\mathbb{Q}, x = 0",
            FormulaErrorKind::Unsupported,
        );
        err_kind(
            "\\forall x\\in\\mathbb{C}, x = 0",
            FormulaErrorKind::Unsupported,
        );
        let missing = err_kind("\\forall x, x = 0", FormulaErrorKind::Unsupported);
        assert!(missing.message.contains("domain"));
        err_kind("\\forall x\\in\\mathbb{Z} x>0", FormulaErrorKind::Syntax);
        let second = err_kind(
            "\\forall x\\in\\mathbb{Z}, \\forall y\\in\\mathbb{Z}, x = y",
            FormulaErrorKind::Unsupported,
        );
        assert!(second.message.contains("one leading"));
    }

    #[test]
    fn rejects_unsupported_math() {
        err_kind("\\frac{1}{2} = 0", FormulaErrorKind::Unsupported);
        err_kind("\\exists x, x = 0", FormulaErrorKind::Unsupported);
        err_kind("\\sum x = 0", FormulaErrorKind::Unsupported);
        err_kind(
            "\\forall x\\in\\mathbb{Z}, x / 2 = 0",
            FormulaErrorKind::Unsupported,
        );
        err_kind(
            "\\forall x\\in\\mathbb{Z}, x // 2 = 0",
            FormulaErrorKind::Unsupported,
        );
        err_kind(
            "\\forall x\\in\\mathbb{Z}, x % 2 = 0",
            FormulaErrorKind::Unsupported,
        );
        err_kind(
            "\\forall x\\in\\mathbb{Z}, x ** 2 = 0",
            FormulaErrorKind::Unsupported,
        );
        err_kind(
            "\\forall x\\in\\mathbb{Z}, x \\geq 0.5",
            FormulaErrorKind::Unsupported,
        );
        err_kind(
            "\\forall x\\in\\mathbb{Z}, x \\geq 0x10",
            FormulaErrorKind::Unsupported,
        );
        err_kind(
            "\\forall x\\in\\mathbb{Z}, x_{1} = 0",
            FormulaErrorKind::Unsupported,
        );
        err_kind(
            "\\forall x\\in\\mathbb{Z}, x ≥ 0",
            FormulaErrorKind::Unsupported,
        );
        err_kind(
            "\\forall x\\in\\mathbb{Z}, \\mathbb{R} = 0",
            FormulaErrorKind::Unsupported,
        );
    }

    #[test]
    fn rejects_implicit_multiplication() {
        let implicit = err_kind(
            "\\forall x\\in\\mathbb{Z}, 2x\\geq0",
            FormulaErrorKind::Syntax,
        );
        assert!(
            implicit.message.contains("implicit multiplication"),
            "message should name implicit multiplication: {}",
            implicit.message
        );
        err_kind(
            "\\forall x\\in\\mathbb{Z}, x y = 0",
            FormulaErrorKind::Syntax,
        );
        err_kind(
            "\\forall x\\in\\mathbb{Z}, 2(x+1) = 0",
            FormulaErrorKind::Syntax,
        );
    }

    #[test]
    fn rejects_chained_comparisons() {
        let error = err_kind("\\forall x\\in\\mathbb{Z}, 0<x<1", FormulaErrorKind::Syntax);
        assert!(
            error.message.contains("0 < x \\land x < 1"),
            "message must tell the author to write the conjunction: {}",
            error.message
        );
    }

    #[test]
    fn rejects_trailing_tokens() {
        err_kind(
            "\\forall x\\in\\mathbb{Z}, x=0 y=1",
            FormulaErrorKind::Syntax,
        );
        err_kind("1=1 2", FormulaErrorKind::Syntax);
        err_kind(
            "\\forall x\\in\\mathbb{Z}, x = 0 \\land",
            FormulaErrorKind::Syntax,
        );
    }

    #[test]
    fn rejects_unbalanced_parentheses() {
        err_kind(
            "\\forall x\\in\\mathbb{Z}, (x+1 = 0",
            FormulaErrorKind::Syntax,
        );
        err_kind(
            "\\forall x\\in\\mathbb{Z}, (x+1) = 0)",
            FormulaErrorKind::Syntax,
        );
        err_kind(
            "\\forall x\\in\\mathbb{Z}, x = (0",
            FormulaErrorKind::Syntax,
        );
    }

    #[test]
    fn rejects_empty_formula() {
        err_kind("", FormulaErrorKind::Syntax);
        err_kind(" \t\r\n ", FormulaErrorKind::Syntax);
        err_kind("\\quad", FormulaErrorKind::Syntax);
    }

    #[test]
    fn rejects_duplicate_and_reserved_binders() {
        let duplicate = err_kind(
            "\\forall x,x\\in\\mathbb{Z}, x = 0",
            FormulaErrorKind::Syntax,
        );
        assert!(duplicate.message.contains("duplicate"));
        let reserved = err_kind(
            "\\forall let\\in\\mathbb{Z}, let = 0",
            FormulaErrorKind::Syntax,
        );
        assert!(reserved.message.contains("reserved"));
        err_kind(
            "\\forall Prop\\in\\mathbb{Z}, Prop = 0",
            FormulaErrorKind::Syntax,
        );
        // Reserved words are only rejected as binder names, not as model names.
        ok("\\forall x\\in\\mathbb{Z}, \\operatorname{sorry}(x) = 0");
    }

    #[test]
    fn budget_for_too_many_variables() {
        let names: Vec<String> = (0..17u8)
            .map(|index| ((b'a' + index) as char).to_string())
            .collect();
        let literal = format!("\\forall {}\\in\\mathbb{{Z}}, a = 0", names.join(","));
        let error = err_kind(&literal, FormulaErrorKind::Budget);
        assert_eq!(error.code(), codes::FORMULA_SYNTAX);
        let names16: Vec<String> = (0..16u8)
            .map(|index| ((b'a' + index) as char).to_string())
            .collect();
        let literal16 = format!("\\forall {}\\in\\mathbb{{Z}}, a = 0", names16.join(","));
        let goal = ok(&literal16);
        assert_eq!(goal.vars.len(), 16);
    }

    #[test]
    fn budget_for_too_many_tokens() {
        let literal = "x ".repeat(limits::MAX_FORMULA_TOKENS + 1);
        let error = err_kind(&literal, FormulaErrorKind::Budget);
        assert!(error.message.contains("tokens"));
    }

    #[test]
    fn budget_for_literal_digits() {
        let literal = format!(
            "\\forall x\\in\\mathbb{{Z}}, {} = 0",
            "9".repeat(limits::MAX_LITERAL_DIGITS + 1)
        );
        let error = err_kind(&literal, FormulaErrorKind::Budget);
        assert!(error.message.contains("digits"));

        let accepted = format!(
            "\\forall x\\in\\mathbb{{Z}}, {} = 0",
            "9".repeat(limits::MAX_LITERAL_DIGITS)
        );
        let goal = ok(&accepted);
        assert_eq!(goal.vars, vec!["x".to_owned()]);
    }

    #[test]
    fn budget_for_deep_nesting() {
        let literal = format!(
            "{}1=1{}",
            "(".repeat(limits::MAX_AST_DEPTH + 12),
            ")".repeat(limits::MAX_AST_DEPTH + 12)
        );
        err_kind(&literal, FormulaErrorKind::Budget);

        let negations = format!(
            "\\forall x\\in\\mathbb{{Z}}, {}-x \\geq 0",
            "-".repeat(limits::MAX_AST_DEPTH + 12)
        );
        err_kind(&negations, FormulaErrorKind::Budget);

        let sums = format!(
            "\\forall x\\in\\mathbb{{Z}}, x{} = 0",
            " + x".repeat(limits::MAX_AST_DEPTH + 12)
        );
        err_kind(&sums, FormulaErrorKind::Budget);
    }

    #[test]
    fn rejects_negation_without_proposition() {
        let error = err_kind(
            "\\forall x\\in\\mathbb{Z}, \\neg x",
            FormulaErrorKind::Syntax,
        );
        assert!(error.message.contains("\\neg"), "{}", error.message);
        err_kind("\\neg", FormulaErrorKind::Syntax);
        // A negated comparison is valid, including the unparenthesized form.
        ok("\\forall x\\in\\mathbb{Z}, \\neg x = 0");
        ok("\\forall x\\in\\mathbb{Z}, \\neg x \\geq 0");
    }

    #[test]
    fn rejects_malformed_binders_and_calls() {
        err_kind("\\forall x\\in\\mathbb{Z} x>0", FormulaErrorKind::Syntax);
        err_kind(
            "\\forall x y\\in\\mathbb{Z}, x = y",
            FormulaErrorKind::Syntax,
        );
        err_kind("\\forall x\\in\\mathbb{Z},", FormulaErrorKind::Syntax);
        err_kind("\\forall \\in\\mathbb{Z}, x = 0", FormulaErrorKind::Syntax);
        err_kind("\\mathbb{Z} = 0", FormulaErrorKind::Unsupported);
        err_kind("\\operatorname{} = 0", FormulaErrorKind::Syntax);
        err_kind("\\operatorname{9f}(1) = 0", FormulaErrorKind::Syntax);
        err_kind(
            "\\forall x\\in\\mathbb{Z}, \\operatorname{f} = 0",
            FormulaErrorKind::Syntax,
        );
        err_kind(
            "\\forall x\\in\\mathbb{Z}, \\operatorname{f}(x = 0",
            FormulaErrorKind::Syntax,
        );
    }

    // -- parentheses and parsing structure ---------------------------------

    #[test]
    fn distinguishes_integer_and_proposition_parentheses() {
        let arithmetic = ok("\\forall x\\in\\mathbb{Z}, (x+1) = 0");
        assert_eq!(arithmetic.normal(), "∀ x : ℤ, x + 1 = 0");
        let logic = ok("\\forall x,y\\in\\mathbb{Z}, (x = 0) \\land (y = 0)");
        assert_eq!(logic.normal(), "∀ x y : ℤ, x = 0 ∧ y = 0");
        let nested = ok("\\forall x\\in\\mathbb{Z}, ((x+1)) = 0");
        assert_eq!(nested.normal(), "∀ x : ℤ, x + 1 = 0");
        let negated = ok("\\forall x\\in\\mathbb{Z}, \\neg (x+1) = 0");
        assert_eq!(negated.normal(), "∀ x : ℤ, ¬(x + 1 = 0)");
    }

    #[test]
    fn closed_ground_formula() {
        let goal = ok("1 + 2 \\cdot 3 = 7");
        assert!(goal.vars.is_empty());
        assert!(!goal.is_universally_quantified());
        assert!(goal.premises().is_empty());
        assert_eq!(goal.normal(), "1 + 2 · 3 = 7");
        assert_eq!(
            goal.lean_prop(&no_aliases()).expect("lean_prop"),
            "(((1 : Int) + ((2 : Int) * (3 : Int))) = (7 : Int))"
        );
        assert_eq!(goal.evaluate(&[]), Some(true));
    }

    #[test]
    fn ignores_documented_formatting_commands() {
        let goal = ok("\\forall x \\in \\mathbb{Z}, \\quad x \\, + \\; 1 = 1");
        assert_eq!(goal.vars, vec!["x".to_owned()]);
        assert_eq!(goal.normal(), "∀ x : ℤ, x + 1 = 1");
    }

    #[test]
    fn parses_all_relations() {
        let goal = ok(
            "\\forall x\\in\\mathbb{Z}, x = 0 \\land x \\neq 1 \\land x < 2 \\land x > -1 \\land x \\leq 3 \\land x \\geq 4",
        );
        let normal = goal.normal();
        for glyph in ["=", "≠", "<", ">", "≤", "≥"] {
            assert!(
                normal.contains(glyph),
                "normal form missing {glyph}: {normal}"
            );
        }
    }

    // -- model calls -------------------------------------------------------

    #[test]
    fn parses_model_call_and_collects_alias() {
        let goal = ok("\\forall x\\in\\mathbb{Z},\\quad \\operatorname{square}(x)\\geq0");
        assert_eq!(goal.used_aliases(), BTreeSet::from(["square".to_owned()]));
        let lean = goal
            .lean_prop(&aliases(&[("square", "marqdoModel_square")]))
            .expect("lean_prop");
        assert_eq!(
            lean,
            "∀ mqx0 : Int, ((marqdoModel_square mqx0) ≥ (0 : Int))"
        );
        assert!(!lean.contains("\\operatorname"));
        assert!(!lean.contains("square("));

        let missing = goal.lean_prop(&no_aliases()).expect_err("missing alias");
        assert_eq!(missing.kind, FormulaErrorKind::Unsupported);
        assert_eq!(missing.code(), codes::FORMULA_UNSUPPORTED);
        assert!(missing.message.contains("square"));
    }

    #[test]
    fn preserves_model_call_arity() {
        let goal = ok("\\forall x\\in\\mathbb{Z}, \\operatorname{add}(x, 1) = 0");
        assert_eq!(
            goal.lean_prop(&aliases(&[("add", "marqdoModel_add")]))
                .expect("lean_prop"),
            "∀ mqx0 : Int, ((marqdoModel_add mqx0 (1 : Int)) = (0 : Int))"
        );
        let two = ok("\\forall x\\in\\mathbb{Z}, \\operatorname{add}(x, x) = 0");
        assert_eq!(
            two.lean_prop(&aliases(&[("add", "marqdoModel_add")]))
                .expect("lean_prop"),
            "∀ mqx0 : Int, ((marqdoModel_add mqx0 mqx0) = (0 : Int))"
        );
        let zero = ok("\\forall x\\in\\mathbb{Z}, \\operatorname{c}() = x");
        assert_eq!(
            zero.lean_prop(&aliases(&[("c", "marqdoModel_c")]))
                .expect("lean_prop"),
            "∀ mqx0 : Int, ((marqdoModel_c) = mqx0)"
        );
    }

    #[test]
    fn nested_model_calls_and_alias_sorting() {
        let goal = ok(
            "\\forall x\\in\\mathbb{Z}, \\operatorname{f}(\\operatorname{g}(x), \\operatorname{h}(1, 2)) = 0",
        );
        assert_eq!(
            goal.used_aliases(),
            BTreeSet::from(["f".to_owned(), "g".to_owned(), "h".to_owned()])
        );
        let map = aliases(&[
            ("f", "marqdoModel_f"),
            ("g", "marqdoModel_g"),
            ("h", "marqdoModel_h"),
        ]);
        assert_eq!(
            goal.lean_prop(&map).expect("lean_prop"),
            "∀ mqx0 : Int, ((marqdoModel_f (marqdoModel_g mqx0) (marqdoModel_h (1 : Int) (2 : Int))) = (0 : Int))"
        );
        // Deterministic ordering: the BTreeSet iteration is sorted.
        assert_eq!(
            goal.used_aliases().into_iter().collect::<Vec<_>>(),
            vec!["f".to_owned(), "g".to_owned(), "h".to_owned()]
        );
    }

    #[test]
    fn lean_output_never_contains_user_variable_names() {
        let goal = ok("\\forall zzz\\in\\mathbb{Z}, zzz = 0");
        let lean = goal.lean_prop(&no_aliases()).expect("lean_prop");
        assert!(lean.contains("mqx0"));
        assert!(!lean.contains("zzz"));
        assert!(!lean.contains("sorry"));
        assert!(!lean.contains("axiom"));
    }

    // -- evaluation --------------------------------------------------------

    #[test]
    fn evaluates_square_nonnegative() {
        let goal = ok("\\forall x\\in\\mathbb{Z}, x^2 \\geq 0");
        assert_eq!(goal.evaluate(&[BigInt::from(0)]), Some(true));
        assert_eq!(goal.evaluate(&[BigInt::from(-3)]), Some(true));
        assert_eq!(goal.evaluate(&[ten_pow(200)]), Some(true));
    }

    #[test]
    fn evaluates_square_less_than_zero() {
        let goal = ok("\\forall x\\in\\mathbb{Z}, x^2 < 0");
        assert_eq!(goal.evaluate(&[BigInt::from(0)]), Some(false));
        assert_eq!(goal.evaluate(&[BigInt::from(1)]), Some(false));
        assert_eq!(goal.evaluate(&[BigInt::from(-2)]), Some(false));
    }

    #[test]
    fn evaluates_conditional_product() {
        let goal = ok("\\forall a,b\\in\\mathbb{Z}, (a>0\\land b>0)\\Rightarrow a\\cdot b>0");
        assert_eq!(
            goal.evaluate(&[BigInt::from(2), BigInt::from(3)]),
            Some(true)
        );
        // Non-positive inputs make the antecedent false, hence the implication true.
        assert_eq!(
            goal.evaluate(&[BigInt::from(0), BigInt::from(3)]),
            Some(true)
        );
        assert_eq!(
            goal.evaluate(&[BigInt::from(-2), BigInt::from(-2)]),
            Some(true)
        );
    }

    #[test]
    fn evaluation_returns_none_for_model_calls_and_arity_mismatch() {
        let model = ok("\\forall x\\in\\mathbb{Z}, \\operatorname{square}(x)\\geq0");
        assert_eq!(model.evaluate(&[BigInt::from(1)]), None);

        let plain = ok("\\forall x\\in\\mathbb{Z}, x^2 \\geq 0");
        assert_eq!(plain.evaluate(&[]), None);
        assert_eq!(plain.evaluate(&[BigInt::from(1), BigInt::from(2)]), None);
    }

    #[test]
    fn evaluation_handles_logic_combinators() {
        let goal = ok("\\forall x\\in\\mathbb{Z}, (x = 0 \\lor x = 1) \\land \\neg (x = 5)");
        assert_eq!(goal.evaluate(&[BigInt::from(0)]), Some(true));
        assert_eq!(goal.evaluate(&[BigInt::from(5)]), Some(false));
        assert_eq!(goal.evaluate(&[BigInt::from(2)]), Some(false));
    }

    // -- diagnostics and robustness ---------------------------------------

    #[test]
    fn diagnostic_codes_are_stable() {
        assert_eq!(
            err("1 + = 2").code(),
            codes::FORMULA_SYNTAX,
            "syntax errors map to formula.syntax"
        );
        assert_eq!(
            err_kind("9 ** 2", FormulaErrorKind::Unsupported).code(),
            codes::FORMULA_UNSUPPORTED
        );
        assert_eq!(
            err_kind("x = 0", FormulaErrorKind::FreeVariable).code(),
            codes::FORMULA_FREE_VARIABLE
        );
        assert_eq!(
            err_kind(
                &"(".repeat(limits::MAX_AST_DEPTH + 1),
                FormulaErrorKind::Budget
            )
            .code(),
            codes::FORMULA_SYNTAX,
            "budget errors share the formula.syntax code"
        );
    }

    #[test]
    fn parser_is_total_on_adversarial_fragments() {
        let fragments = [
            "",
            " ",
            "\\",
            "\\\\",
            "(",
            ")",
            "()",
            "(((((((((((",
            "\\forall",
            "\\forall x",
            "\\forall x\\in",
            "\\forall x\\in\\mathbb{Z}",
            "\\forall x\\in\\mathbb{Z},",
            "\\mathbb",
            "\\mathbb{",
            "\\mathbb{}",
            "\\mathbb{Z",
            "\\operatorname",
            "\\operatorname{",
            "\\operatorname{f",
            "\\neg",
            "\\neg\\neg\\neg",
            "x",
            "1",
            "1=1\\land",
            "1=1\\Rightarrow",
            "^",
            "^{}",
            "x^",
            "x^{",
            "x^{}",
            "$x$",
            "x=y=z",
            "\\frac",
            "\\forall x\\in\\mathbb{Z}, \\quad",
            "a b c",
            "0x10",
        ];
        for fragment in fragments {
            // The contract is that `parse` returns a structured error, never panics.
            let result = parse(fragment, Span::new(0, fragment.len()));
            assert!(
                result.is_err(),
                "adversarial fragment `{fragment}` should not parse"
            );
        }
        // Random-ish byte prefixes of a valid formula must also be total.
        let valid = FIXTURE_ADD;
        for end in 0..=valid.len() {
            let _ = parse(&valid[..end], Span::new(0, end));
        }
    }
}
