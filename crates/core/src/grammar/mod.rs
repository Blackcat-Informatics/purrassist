// SPDX-FileCopyrightText: 2026 Blackcat Informatics Inc.
// SPDX-License-Identifier: MIT OR Apache-2.0 OR MulanPSL-2.0

//! Weighted, invertible grammars for model output markup.
//!
//! Every tool-call dialect is a declarative grammar written in the small
//! textual DSL below and compiled by [`Grammar::compile_governed`] into a
//! [`CompiledGrammar`]: the productions themselves (retained for printing:
//! literals, slot order and capture placement survive compilation), plus
//! byte-level recognizer tables — a program of terminal instructions per
//! recognized production, literal tries for repair spellings, and dense
//! Aho–Corasick matchers for verbatim bodies. One interpreter runs every
//! dialect of a [`DialectSet`](crate::tool_call::DialectSet) concurrently
//! over these tables (see [`Recognizer`](crate::tool_call::Recognizer)).
//!
//! # The DSL
//!
//! A grammar file is a sequence of `;`-terminated statements. `#` starts a
//! comment that runs to the end of the line. The first statement names the
//! grammar.
//!
//! | Statement | Meaning |
//! | --- | --- |
//! | `grammar "ID";` | Header; `ID` matches `[A-Za-z0-9._-]+`. |
//! | `reasoning "OPEN" "CLOSE";` | Reasoning-block markers for this dialect (one statement per marker pair); a trailing `explicit` marks a block that exists only after its opener, whose closer never ends a block the turn starts in. |
//! | `confusable "CANONICAL" "VARIANT";` | `VARIANT` is a confusable spelling of `CANONICAL` inside any literal. |
//! | `closer NAME = "S1" \| "S2" ...;` | A closer class: `S1` is canonical, the rest are variant spellings. |
//! | `layout NAME "TEXT";` | Printing only: the class production `NAME` is printed as `TEXT` (a member of the class) wherever it occurs uncaptured, optional occurrences included. Recognition is unchanged. |
//! | `line-start "OPEN";` | Restrict matching initial call-opener literals to turn or line start after horizontal whitespace; explicit alternative openers remain unguarded. |
//! | `protocol-fences;` | Keep enclosing Markdown examples as content; validate grammar-owned fence headers and full closing lines, retaining standalone malformed protocol rejections. |
//! | `examples-content;` | Treat calls inside fenced, inline-code, and blockquote examples as content, including rejected attempts. |
//! | `NAME = EXPR;` | A production. |
//!
//! Expressions:
//!
//! | Form | Meaning |
//! | --- | --- |
//! | `"bytes"` | A literal terminal. Escapes: `\\ \" \n \r \t \xHH \u{HEX}`. |
//! | `/pattern/` | A class terminal: a maximal run matching the ECMA-262 `u`-mode pattern as a whole (anchored, non-empty, no backreferences or lookaround; `\/` is a slash). |
//! | `until("D1", "D2", ...)` | A verbatim body up to, not including, the first occurrence of any delimiter (or the end of input). |
//! | `slot(CODEC, "D1", ...)` | Like `until`, with the body decoded by the named [`codec`]. |
//! | `NAME` | A production (inlined; recursion is rejected, since framing is regular) or a closer class. |
//! | `commit` | Zero-width: an attempt opens (becomes a call or result attempt, reported when rejected) only once it passes a `commit` or completes, instead of at its opener literal. |
//! | `next` | Zero-width, in `call` only: the next call of the same attempt begins here (one attempt, several calls, each its own segment; the attempt reads every call it can). |
//! | `insert("bytes")` | Zero-width: a token the model omitted, read as inserted (`tool_call.markup.missing-token`, a markup repair). Never chosen when printing if another alternative can be. |
//! | `KIND:item` | A capture of `item`'s span; `KIND` is one of [`CaptureKind`]. |
//! | `a b` / `a \| b` | Sequence / alternation. |
//! | `item*` `item+` `item?` | Repetition. |
//!
//! Every grammar defines `call`, `result` and `declaration`. The recognizer
//! looks for `call` and `result` in model output; each must begin with a
//! literal opener (that is how a turn knows where a call may start), and
//! must not match the empty string. `declaration` is retained for printing.
//! A `dropped:` capture marks text inside a call that is not part of it
//! (prose or a code-fence marker around a JSON body): the engine records it
//! as a `tool_call.extract.fence` or `tool_call.extract.prose` edit.
//! `arguments:` and `param-value:` captures must wrap a `slot(...)`; a
//! production uses either one `arguments` slot or `param-name`/`param-value`
//! pairs (adjacent, in that order, in one sequence), never both.
//!
//! A worked example (the engine's test grammar, shaped like an
//! XML-parameter dialect: a wrapper around a function element):
//!
//! ```text
//! grammar "mini.v1";
//! reasoning "<think>" "</think>";
//! confusable "｜" "|";
//! closer tool-end = "</tool>" | "</tools>";
//! closer call-end = "</call>" | "</calls>";
//! closer arg-end = "</arg>" | "</args>";
//! ident = /[A-Za-z_][A-Za-z0-9_.:-]*/;
//! param = "<arg=" param-name:ident ">"
//!         param-value:slot(raw, "</arg>", "</args>", "<arg=", "</call>", "</calls>")
//!         arg-end;
//! call = "<tool>" "<call=" name:ident (" id=" id:ident)? ">" param* call-end tool-end;
//! result = "<｜result｜>" content:until("<｜/result｜>") "<｜/result｜>";
//! declaration = "<tool name=\"" name:ident "\"/>";
//! ```
//!
//! It recognizes `<tool><call=read id=c1><arg=path>a.rs</arg></call></tool>`
//! as a call named `read` with id `c1` and arguments `{"path":"a.rs"}`. The
//! `param-value` slot ends at the next parameter opener or call closer, so a
//! missing `</arg>` is detected at the following token; the delimiter sets
//! of `until` and `slot` also match their confusable spellings, so an ASCII
//! `<|/result|>` still ends a result body.
//!
//! # Repairs
//!
//! Recognition is deterministic on well-formed input. Where every
//! configuration of a call attempt fails, a best-first search over
//! `(position, configuration)` applies the weighted [edit
//! operators](edit::EditOperator) — insert a missing closer, delete a stray
//! closer, accept a closer variant or a confusable spelling — and keeps the
//! least-cost repairs. Repair is local to each failure configuration: the
//! search compares repairs by their cost up to the failing byte and does not
//! revisit a cheaper repair whose continuation fails later (it repairs
//! again there). A missing closer inserted mid-message is a *function*
//! close when more of the production follows it and a *wrapper* close when
//! it ends the production; inserting a call's last closer right before a
//! closer spelling of the same grammar is not proposed (deleting that
//! closer is), and closer spellings immediately following a completed call
//! are absorbed into it as stray closers, so a repeated or stray closer
//! never leaks into content. Closers inserted at the end of output (under a
//! non-length stop) are `tool_call.markup.missing-closers-at-end`. The
//! turn-level segmentation over the resulting segments is global. Costs and
//! the linear work bound are in [`cost`].
//!
//! # Built-in dialects and witnesses
//!
//! The built-in dialect grammars (`qwen3-coder-xml.v1`, `hermes.v1`,
//! `openai-tool-calls.v1`) are written in this DSL and embedded in the crate;
//! see [`DialectId`](crate::tool_call::DialectId). The [`print`](mod@print) walker
//! runs productions forward: [`witness::generate`] drives it with seeded
//! choices to print well-formed calls for given argument shapes, together
//! with the calls they denote, and [`tool_call::emit`](crate::tool_call::emit)
//! drives it with canonical choices to print recovered calls, tool results
//! and tool declarations in any dialect.
//!
//! ```
//! use purrassist_core::grammar::{CaptureKind, Expr, Grammar};
//! use purrassist_core::{Budget, Governor};
//! let mut governor = Governor::new(Budget::default());
//! let grammar = Grammar::compile_governed(
//!     r#"grammar "tiny.v1";
//!        closer end = "</c>" | "</cs>";
//!        call = "<c>" name:/[a-z]+/ end;
//!        result = "<r>" content:until("</r>") "</r>";
//!        declaration = "<d " name:/[a-z]+/ ">";"#,
//!     &mut governor,
//! )?;
//! assert_eq!(grammar.id(), "tiny.v1");
//! let Expr::Sequence(items) = grammar.call() else { unreachable!() };
//! assert!(matches!(&items[1], Expr::Capture { kind: CaptureKind::Name, .. }));
//! let Expr::Closer(end) = items[2] else { unreachable!() };
//! let spellings = grammar.closer_spellings(end);
//! assert_eq!(spellings.len(), 2);
//! assert_eq!(spellings[0].as_slice(), b"</c>");
//! assert_eq!(spellings[1].as_slice(), b"</cs>");
//! # Ok::<(), purrassist_core::grammar::GrammarError>(())
//! ```
pub(crate) mod automaton;
pub mod codec;
mod compile;
pub mod cost;
mod derivation;
pub mod edit;
pub(crate) mod engine;
pub(crate) mod misspelling;
mod partition;
pub mod print;
mod repair;
mod syntax;
pub mod witness;

use crate::contract::{Governor, StopReason};
use crate::digest::Digest;
use crate::pattern::ByteAutomaton;
use codec::CodecKind;
use core::fmt;

pub(crate) use compile::{Inst, LiteralTables, Program};
pub use derivation::{CallAnchor, DerivedRecipe, GrammarRecipe, Suppression};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum LineSuffix {
    Horizontal,
    CarriageReturn,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum LineDecision {
    More,
    End,
    Invalid,
}
impl LineSuffix {
    pub(crate) const fn step(&mut self, byte: u8) -> LineDecision {
        match (*self, byte) {
            (Self::Horizontal, b' ' | b'\t') => LineDecision::More,
            (Self::Horizontal, b'\r') => {
                *self = Self::CarriageReturn;
                LineDecision::More
            }
            (_, b'\n') => LineDecision::End,
            _ => LineDecision::Invalid,
        }
    }
    pub(crate) const fn at_end(self) -> bool {
        matches!(self, Self::Horizontal)
    }
    /// Whether a suffix already proves a complete closing line.
    /// The caller admits the bounded byte scan before calling this helper.
    pub(crate) fn complete(bytes: &[u8], eof: bool) -> bool {
        let mut suffix = Self::Horizontal;
        for &byte in bytes {
            match suffix.step(byte) {
                LineDecision::More => {}
                LineDecision::End => return true,
                LineDecision::Invalid => return false,
            }
        }
        eof && suffix.at_end()
    }
}

/// A named capture recorded into the recognized IR.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum CaptureKind {
    /// `name:` — the tool name.
    Name,
    /// `id:` — the call identifier.
    Id,
    /// `arguments:` — the whole argument value (wraps a slot).
    Arguments,
    /// `param-name:` — one parameter's name.
    ParamName,
    /// `param-value:` — one parameter's value (wraps a slot).
    ParamValue,
    /// `reasoning:` — reasoning text inside a production.
    Reasoning,
    /// `content:` — free content (for example a tool result's body).
    Content,
    /// `dropped:` — text inside a call's markup that is not part of the
    /// call (prose or a code-fence marker around a JSON body). The engine
    /// records each as a `tool_call.extract.fence` edit when the text is
    /// only a fence marker and as `tool_call.extract.prose` (a data loss)
    /// otherwise.
    Dropped,
}

impl CaptureKind {
    /// Every capture kind, in declaration order.
    pub const ALL: [Self; 8] = [
        Self::Name,
        Self::Id,
        Self::Arguments,
        Self::ParamName,
        Self::ParamValue,
        Self::Reasoning,
        Self::Content,
        Self::Dropped,
    ];

    /// The DSL spelling of this capture.
    ///
    /// ```
    /// use purrassist_core::grammar::CaptureKind;
    /// assert_eq!(CaptureKind::ParamName.name(), "param-name");
    /// ```
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::Name => "name",
            Self::Id => "id",
            Self::Arguments => "arguments",
            Self::ParamName => "param-name",
            Self::ParamValue => "param-value",
            Self::Reasoning => "reasoning",
            Self::Content => "content",
            Self::Dropped => "dropped",
        }
    }

    /// The capture spelled `name` in the DSL.
    ///
    /// ```
    /// use purrassist_core::grammar::CaptureKind;
    /// assert_eq!(CaptureKind::from_name("id"), Some(CaptureKind::Id));
    /// assert_eq!(CaptureKind::from_name("body"), None);
    /// ```
    #[must_use]
    pub fn from_name(name: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|kind| kind.name() == name)
    }
}

macro_rules! table_id {
    ($(#[$doc:meta])* $name:ident) => {
        $(#[$doc])*
        #[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
        pub struct $name(pub(crate) u32);

        impl $name {
            /// This id's index in its compiled table.
            #[must_use]
            pub const fn index(self) -> usize {
                self.0 as usize
            }
        }
    };
}

table_id!(
    /// A literal terminal of one [`CompiledGrammar`]; see
    /// [`CompiledGrammar::literal`].
    LiteralId
);
table_id!(
    /// A closer class of one [`CompiledGrammar`]; see
    /// [`CompiledGrammar::closer_spellings`].
    CloserId
);
table_id!(
    /// A class terminal of one [`CompiledGrammar`]; see
    /// [`CompiledGrammar::class_source`].
    ClassId
);
table_id!(
    /// A delimiter set of one [`CompiledGrammar`]; see
    /// [`CompiledGrammar::delimiters`].
    DelimiterSetId
);
table_id!(
    /// A production of one [`CompiledGrammar`]; see
    /// [`CompiledGrammar::production`].
    ProductionId
);

/// Read-only, fallibly allocated expression items retained by their grammar.
///
/// Equality compares expressions, independent of the admitting governor.
/// Construction belongs to [`Grammar::compile_governed`]; borrowing items
/// never clones their storage or changes their admission.
///
/// ```
/// use purrassist_core::{Budget, Governor, grammar::{Grammar, Expr}};
/// let source = r#"grammar "items"; call = "<c>" ("a" | "b")?; result = "<r>"; declaration = "<d>";"#;
/// let grammar = Grammar::compile_governed(source, &mut Governor::new(Budget::default())).unwrap();
/// let Expr::Sequence(items) = grammar.call() else { unreachable!() };
/// let Expr::Repeat { inner, .. } = &items[1] else { unreachable!() };
/// assert!(matches!(&**inner, Expr::Choice(alternatives) if alternatives.len() == 2));
/// ```
#[derive(Debug, PartialEq, Eq)]
pub struct ExprItems(crate::contract::ScratchVec<Expr>);
impl core::ops::Deref for ExprItems {
    type Target = [Expr];
    fn deref(&self) -> &[Expr] {
        self.0.as_slice()
    }
}
impl<'a> IntoIterator for &'a ExprItems {
    type Item = &'a Expr;
    type IntoIter = core::slice::Iter<'a, Expr>;
    fn into_iter(self) -> Self::IntoIter {
        self.iter()
    }
}
/// Exactly one read-only expression; its storage remains release-owned.
///
/// The compiler alone constructs this cardinality invariant. Dereferencing
/// borrows the child as shown in [`ExprItems`]; equality compares its content.
#[derive(Debug, PartialEq, Eq)]
pub struct ExprChild(crate::contract::ScratchVec<Expr>);
impl core::ops::Deref for ExprChild {
    type Target = Expr;
    fn deref(&self) -> &Expr {
        &self.0.as_slice()[0]
    }
}
impl crate::contract::ScratchCharge for Expr {
    const CHARGE: usize = 64;
}
const _: () = assert!(core::mem::size_of::<Expr>() <= 64);

/// A compiled production expression, as written (references are not
/// inlined), so a printer can interpret it in reverse.
#[derive(Debug, PartialEq, Eq)]
pub enum Expr {
    /// A literal terminal.
    Literal(LiteralId),
    /// A closer class terminal; it prints as the canonical spelling.
    Closer(CloserId),
    /// A class terminal.
    Class(ClassId),
    /// A verbatim body up to a delimiter.
    Until(DelimiterSetId),
    /// A codec slot.
    Slot {
        /// The codec decoding the body.
        codec: CodecKind,
        /// The delimiters ending the body.
        delimiters: DelimiterSetId,
    },
    /// A named capture.
    Capture {
        /// What the capture records.
        kind: CaptureKind,
        /// The captured expression.
        inner: ExprChild,
    },
    /// Items in order.
    Sequence(ExprItems),
    /// Alternatives.
    Choice(ExprItems),
    /// `inner` repeated between `min` and `max` (unbounded when `None`) times.
    Repeat {
        /// The repeated expression.
        inner: ExprChild,
        /// Minimum repetitions.
        min: u32,
        /// Maximum repetitions.
        max: Option<u32>,
    },
    /// Another production.
    Reference(ProductionId),
    /// `commit`: zero-width; an attempt that passes it is a call (or
    /// result) attempt from here on. It prints nothing.
    Commit,
    /// `next`: zero-width; the next call of the same attempt begins here
    /// (see [`Expr::Next`] in the DSL table). It prints nothing and moves
    /// the printer to the next call.
    Next,
    /// `insert("bytes")`: zero-width; a token the model omitted, recorded
    /// as an inserted markup repair (`tool_call.markup.missing-token`). It
    /// prints nothing.
    Insert(LiteralId),
}

/// Why a grammar did not compile. Every syntax or semantic error carries
/// the byte offset in the grammar source where it was found.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum GrammarError {
    /// Malformed DSL syntax.
    Syntax {
        /// Byte offset of the problem.
        offset: usize,
        /// What was expected or found.
        message: String,
    },
    /// A literal (or delimiter, spelling or marker) is the empty string.
    EmptyLiteral {
        /// Byte offset of the literal.
        offset: usize,
    },
    /// A keyword used as a production or closer name.
    ReservedName {
        /// Byte offset of the name.
        offset: usize,
        /// The name.
        name: String,
    },
    /// A name defined twice (productions and closers share one namespace),
    /// or a `reasoning` statement repeating an earlier marker pair.
    DuplicateName {
        /// Byte offset of the second definition.
        offset: usize,
        /// The name.
        name: String,
    },
    /// A reference to an undefined production or closer.
    UnknownName {
        /// Byte offset of the reference.
        offset: usize,
        /// The name.
        name: String,
    },
    /// A production that refers to itself, directly or indirectly.
    Recursive {
        /// Byte offset of the production on the cycle.
        offset: usize,
        /// The production's name.
        name: String,
    },
    /// A capture kind that is not one of [`CaptureKind`].
    UnknownCapture {
        /// Byte offset of the capture.
        offset: usize,
        /// The capture name.
        name: String,
    },
    /// A slot naming a codec that is not one of [`CodecKind`].
    UnknownCodec {
        /// Byte offset of the codec name.
        offset: usize,
        /// The codec name.
        name: String,
    },
    /// A class pattern that is malformed, needs backtracking, or matches
    /// the empty string.
    InvalidClass {
        /// Byte offset of the class.
        offset: usize,
        /// Why it was refused.
        message: String,
    },
    /// A required production (`call`, `result`, `declaration`) is missing.
    MissingProduction {
        /// The production's name.
        name: &'static str,
    },
    /// A recognized production does not begin with a literal opener, or
    /// matches the empty string.
    InvalidOpener {
        /// Byte offset of the production.
        offset: usize,
        /// The production's name.
        production: String,
    },
    /// An `arguments:` or `param-value:` capture that does not wrap a slot.
    CaptureTarget {
        /// Byte offset of the capture.
        offset: usize,
        /// The capture name.
        capture: &'static str,
    },
    /// A `param-name`/`param-value` capture outside an adjacent pair in one
    /// sequence.
    UnpairedParameter {
        /// Byte offset of the capture.
        offset: usize,
    },
    /// A production with both an `arguments` slot and parameter pairs.
    ConflictingArguments {
        /// Byte offset of the production.
        offset: usize,
    },
    /// A `layout` statement naming something other than a class production,
    /// or giving text the class does not match.
    InvalidLayout {
        /// Byte offset of the named production.
        offset: usize,
        /// The name.
        name: String,
        /// Why it was refused.
        message: String,
    },
    /// A `next` inside a capture, or reachable from the `result` or
    /// `declaration` production: `next` separates the calls of one `call`
    /// attempt.
    MisplacedNext {
        /// Byte offset of the production holding it.
        offset: usize,
        /// The production's name.
        name: String,
    },
    /// The governor's budget was exhausted, or the caller cancelled.
    Resource(StopReason),
}

impl GrammarError {
    /// The byte offset in the grammar source, when the error has one.
    ///
    /// ```
    /// use purrassist_core::grammar::GrammarError;
    /// assert_eq!(GrammarError::EmptyLiteral { offset: 4 }.offset(), Some(4));
    /// assert_eq!(GrammarError::MissingProduction { name: "call" }.offset(), None);
    /// ```
    #[must_use]
    pub const fn offset(&self) -> Option<usize> {
        match self {
            Self::Syntax { offset, .. }
            | Self::EmptyLiteral { offset }
            | Self::ReservedName { offset, .. }
            | Self::DuplicateName { offset, .. }
            | Self::UnknownName { offset, .. }
            | Self::Recursive { offset, .. }
            | Self::UnknownCapture { offset, .. }
            | Self::UnknownCodec { offset, .. }
            | Self::InvalidClass { offset, .. }
            | Self::InvalidOpener { offset, .. }
            | Self::CaptureTarget { offset, .. }
            | Self::UnpairedParameter { offset }
            | Self::ConflictingArguments { offset }
            | Self::InvalidLayout { offset, .. }
            | Self::MisplacedNext { offset, .. } => Some(*offset),
            Self::MissingProduction { .. } | Self::Resource(_) => None,
        }
    }
}

impl fmt::Display for GrammarError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Syntax { offset, message } => write!(formatter, "byte {offset}: {message}"),
            Self::EmptyLiteral { offset } => write!(formatter, "byte {offset}: empty literal"),
            Self::ReservedName { offset, name } => {
                write!(formatter, "byte {offset}: `{name}` is a keyword")
            }
            Self::DuplicateName { offset, name } => {
                write!(formatter, "byte {offset}: `{name}` is defined twice")
            }
            Self::UnknownName { offset, name } => {
                write!(formatter, "byte {offset}: `{name}` is not defined")
            }
            Self::Recursive { offset, name } => {
                write!(formatter, "byte {offset}: production `{name}` is recursive")
            }
            Self::UnknownCapture { offset, name } => {
                write!(formatter, "byte {offset}: unknown capture `{name}`")
            }
            Self::UnknownCodec { offset, name } => {
                write!(formatter, "byte {offset}: unknown codec `{name}`")
            }
            Self::InvalidClass { offset, message } => {
                write!(formatter, "byte {offset}: invalid class: {message}")
            }
            Self::MissingProduction { name } => {
                write!(formatter, "missing required production `{name}`")
            }
            Self::InvalidOpener { offset, production } => write!(
                formatter,
                "byte {offset}: production `{production}` must begin with a literal opener and must not match the empty string"
            ),
            Self::CaptureTarget { offset, capture } => {
                write!(
                    formatter,
                    "byte {offset}: `{capture}:` must wrap a slot(...)"
                )
            }
            Self::UnpairedParameter { offset } => write!(
                formatter,
                "byte {offset}: param-name/param-value captures must be adjacent pairs in one sequence"
            ),
            Self::ConflictingArguments { offset } => write!(
                formatter,
                "byte {offset}: a production uses either an arguments slot or parameter pairs"
            ),
            Self::InvalidLayout {
                offset,
                name,
                message,
            } => write!(formatter, "byte {offset}: layout `{name}`: {message}"),
            Self::MisplacedNext { offset, name } => write!(
                formatter,
                "byte {offset}: production `{name}`: `next` separates calls of a call attempt; it may not appear inside a capture, a result or a declaration"
            ),
            Self::Resource(reason) => write!(formatter, "{reason}"),
        }
    }
}

impl std::error::Error for GrammarError {}

impl From<StopReason> for GrammarError {
    fn from(reason: StopReason) -> Self {
        Self::Resource(reason)
    }
}

/// The grammar compiler.
///
/// See the [module documentation](self) for the DSL.
#[derive(Clone, Copy, Debug)]
pub struct Grammar;

impl Grammar {
    /// Compile a grammar under a caller-owned governor.
    ///
    /// Private DSL syntax admission governs original source input, scans,
    /// decoding, copies, diagnostics and fallible token/tree storage. Syntax
    /// owners release their reservations after lowering or on failure; only
    /// the grammar identity is retained with the successful public artifact.
    /// Parser recursion and AST ownership height each have a native ceiling
    /// of 128 in addition to caller `Depth`, including postfix nesting.
    ///
    /// First-party declarations, source identity hashing, name/codec/capture
    /// binding and retained expression storage also admit scans, copies,
    /// diagnostics and fallible ownership. Source/expression owners remain live
    /// through later failures and the compiled artifact lifetime. Public
    /// [`ExprChild`]/[`ExprItems`] provide read-only borrowed views.
    ///
    /// The same cycle admission precedes layout traversal and caches expanded
    /// reference heights, including finished shared tails. Caller depth and a
    /// native aggregate ceiling of 128 apply before recursive backend use.
    /// Derived spellings, sparse repair tries, JSON key flags/renames and outer
    /// repair/delimiter tables use governed fallible owners. Trie construction
    /// borrows labels, admitting searches and insertion shifts before processing;
    /// its iterative storage preserves byte lengths beyond 128. Temporary
    /// delimiter expansions release after the existing dense matcher call.
    /// Recognizer Program instructions/control tables and all choice, closure,
    /// reverse-edge and traversal temporaries use fallible retained owners.
    /// Scans, sorting, renames, checked PCs/bounds and recursive caller/native
    /// depth admit work before processing through the same ordinary/JSON path.
    /// Dense matcher construction/storage and derived call metadata retain
    /// governed owners. Closer IDs, capture memo and metadata query scans admit
    /// fallible storage/work; [`CallEnd`] getters borrow read-only byte owners.
    /// Dialect-set metadata preparation also admits scans and retained storage.
    /// Native pattern preparation and engine/recovery runtime allocations remain
    /// separate; full cold governance remains #36.
    ///
    /// # Errors
    /// Returns a typed [`GrammarError`] with the source offset for malformed
    /// or semantically invalid grammars, and [`GrammarError::Resource`] when
    /// the governor's budget is exhausted or the caller cancelled.
    ///
    /// ```
    /// use purrassist_core::grammar::{Grammar, GrammarError};
    /// use purrassist_core::{Budget, Governor, StopReason, contract::Resource};
    /// let text = "grammar \"g\";\ncall = \"<c>\" undefined;";
    /// let error = Grammar::compile_governed(text, &mut Governor::new(Budget::default()));
    /// assert_eq!(
    ///     error.unwrap_err(),
    ///     GrammarError::UnknownName { offset: 26, name: "undefined".into() }
    /// );
    /// let mut starved = Governor::new(Budget { work: 0, ..Budget::default() });
    /// assert_eq!(
    ///     Grammar::compile_governed(text, &mut starved).unwrap_err(),
    ///     GrammarError::Resource(StopReason::BudgetExceeded(Resource::Work))
    /// );
    /// ```
    pub fn compile_governed(
        text: &str,
        governor: &mut Governor,
    ) -> Result<CompiledGrammar, GrammarError> {
        let document = syntax::parse(text, governor)?;
        // The source identity is another first-party scan, separate from syntax.
        let hash_work = u64::try_from(text.len())
            .ok()
            .ok_or_else(|| governor.stop_resource(crate::contract::Resource::Work))?;
        governor.charge(crate::contract::Resource::Work, hash_work)?;
        compile::compile(document, Digest::of(text.as_bytes()), governor)
    }
}

/// The literal spellings a closer class accepts, canonical first.
#[derive(Debug)]
pub(crate) struct CloserClass {
    pub(crate) name: crate::contract::ScratchString,
    pub(crate) spellings: crate::contract::ScratchVec<crate::contract::ScratchVec<u8>>,
}

/// One literal terminal: its bytes and, for a closer reference, its class.
#[derive(Debug)]
pub(crate) struct Literal {
    pub(crate) bytes: crate::contract::ScratchVec<u8>,
    pub(crate) closer: Option<CloserId>,
}

/// One class terminal: its source and compiled automaton.
#[derive(Debug)]
pub(crate) struct ClassTerminal {
    pub(crate) source: crate::contract::ScratchString,
    pub(crate) automaton: ByteAutomaton,
}

impl ClassTerminal {
    /// Whether the class matches all of `text` (never the empty string).
    pub(crate) fn accepts(&self, text: &[u8], governor: &mut Governor) -> Result<bool, StopReason> {
        if text.is_empty() {
            return Ok(false);
        }
        let mut dfa = self.automaton.dfa(governor)?;
        let mut state = dfa.start();
        for &byte in text {
            state = dfa.step(state, byte, governor)?;
        }
        dfa.accepting(state, governor)
    }
}

/// One delimiter set: the declared literals, and the matcher over them and
/// their confusable spellings.
#[derive(Debug)]
pub(crate) struct DelimiterSet {
    pub(crate) declared: crate::contract::ScratchVec<crate::contract::ScratchVec<u8>>,
    pub(crate) matcher: automaton::Matcher,
}

/// One named production.
#[derive(Debug)]
pub(crate) struct Production {
    pub(crate) name: crate::contract::ScratchString,
    pub(crate) expr: Expr,
}

/// One opener alternative of a grammar's `call` production (see
/// [`CompiledGrammar::call_ends`]).
#[derive(Debug, PartialEq, Eq)]
pub struct CallEnd {
    openers: crate::contract::ScratchVec<crate::contract::ScratchVec<u8>>,
    closers: crate::contract::ScratchVec<crate::contract::ScratchVec<u8>>,
    /// The spellings of the literals that can end one call of it: the
    /// literals that can end it, and those after which the next call of an
    /// attempt reading several calls begins (Kimi-K2's
    /// `<|tool_call_end|>` inside a section). A superset of `closers`.
    call_closers: crate::contract::ScratchVec<crate::contract::ScratchVec<u8>>,
    /// Whether its opener literal recurs inside one call (an attempt that
    /// reads several calls chained with no separator, each opening with
    /// it, as Kimi-K2's `<|tool_call_begin|>` elements): a repeated opener
    /// then continues the attempt rather than nesting a level.
    pub chained: bool,
}

impl CallEnd {
    /// Borrow its opener spellings, canonical first, without copying storage.
    ///
    /// These read-only bytes retain their compiler admission for the grammar's
    /// lifetime. See [`CompiledGrammar::call_ends`] for an example.
    #[must_use]
    pub fn openers(&self) -> &[crate::contract::ScratchVec<u8>] {
        &self.openers
    }

    /// Borrow the spellings that can end this alternative, in encounter order.
    ///
    /// No allocation or resource admission occurs when borrowing. See
    /// [`CompiledGrammar::call_ends`] for an example.
    #[must_use]
    pub fn closers(&self) -> &[crate::contract::ScratchVec<u8>] {
        &self.closers
    }

    /// Borrow the spellings that can end one call, including chained calls.
    ///
    /// This is a superset of [`Self::closers`]; borrowing never clones the
    /// retained owners. See [`CompiledGrammar::call_ends`] for an example.
    #[must_use]
    pub fn call_closers(&self) -> &[crate::contract::ScratchVec<u8>] {
        &self.call_closers
    }
}

/// A compiled, invertible dialect grammar.
///
/// Holds the productions as written ([`Expr`]), the terminal tables they
/// reference, and the byte-level recognizer tables for `call` and `result`.
/// Grammars are identified by their id and the SHA-256 digest of their
/// source text.
#[derive(Debug)]
pub struct CompiledGrammar {
    pub(crate) id: String,
    pub(crate) digest: Digest,
    pub(crate) origin: GrammarOrigin,
    /// Whether the recipe proved every original call ending wholly erased.
    pub(crate) call_ending_proof: CallEndingProof,
    joint_captures: crate::contract::ScratchVec<partition::JointCapture>,
    pub(crate) literals: crate::contract::ScratchVec<Literal>,
    pub(crate) literal_tables: crate::contract::ScratchVec<LiteralTables>,
    pub(crate) closers: crate::contract::ScratchVec<CloserClass>,
    pub(crate) confusables: crate::contract::ScratchVec<(
        crate::contract::ScratchVec<u8>,
        crate::contract::ScratchVec<u8>,
    )>,
    pub(crate) classes: crate::contract::ScratchVec<ClassTerminal>,
    pub(crate) delimiters: crate::contract::ScratchVec<DelimiterSet>,
    pub(crate) productions: crate::contract::ScratchVec<Production>,
    pub(crate) call: ProductionId,
    pub(crate) call_ids: bool,
    pub(crate) declaration_content: bool,
    pub(crate) examples: ExamplePolicy,
    pub(crate) json_envelope: bool,
    pub(crate) result: ProductionId,
    pub(crate) declaration: ProductionId,
    pub(crate) reasoning: crate::contract::ScratchVec<(
        crate::contract::ScratchVec<u8>,
        crate::contract::ScratchVec<u8>,
    )>,
    /// Per `reasoning` pair, whether it is declared `explicit`.
    pub(crate) explicit_reasoning: crate::contract::ScratchVec<bool>,
    /// See [`Self::call_ends`].
    pub(crate) call_ends: crate::contract::ScratchVec<CallEnd>,
    /// See [`Self::call_literals`].
    pub(crate) call_literals: crate::contract::ScratchVec<crate::contract::ScratchVec<u8>>,
    /// Every spelling of a call opener, then of a literal ending a call,
    /// of any alternative (see `CodecContext::openers`).
    pub(crate) call_markup: [crate::contract::ScratchVec<crate::contract::ScratchVec<u8>>; 2],
    pub(crate) programs: [Program; 2],
    /// Exact native priority for deciding inserted-wrapper completions.
    pub(crate) trail_matcher: compile::TrailMatcher,
    pub(crate) stray: automaton::Trie,
    pub(crate) longest: usize,
    pub(crate) layouts: crate::contract::ScratchVec<Option<crate::contract::ScratchVec<u8>>>,
}

/// Permission established on the original grammar before marker suppression.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum CallEndingProof {
    Unproven,
    AllErased,
}

const _: () = assert!(core::mem::size_of::<CallEndingProof>() <= 1);

/// Whether recognition uses the original grammar or its marker projection.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum GrammarOrigin {
    Native,
    Projected,
}

impl GrammarOrigin {
    pub(crate) const fn from_derived(derived: bool) -> Self {
        if derived {
            Self::Projected
        } else {
            Self::Native
        }
    }

    pub(crate) const fn is_projected(self) -> bool {
        matches!(self, Self::Projected)
    }
}

/// How recognized markup inside Markdown examples is handled.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ExamplePolicy {
    /// Preserve the existing recovery policy and its example guess flag.
    Recover,
    /// Keep examples as assistant content.
    Content,
    /// Grammar-owned protocol fence lines are markup, including rejected calls.
    ProtocolFences,
}

// Compiled grammars are shared across threads (`DialectId::Custom` holds an
// `Arc`). Retained source owners are Send + Sync; their shared scratch meter
// accounts for lifetime and does not participate in semantic reads.
const _: fn() = || {
    const fn shareable<T: Send + Sync>() {}
    shareable::<CompiledGrammar>();
};

impl CompiledGrammar {
    /// Whether this grammar was compiled from a marker-suppression recipe.
    ///
    /// The recipe identity includes its unchanged parent source and policy.
    #[must_use]
    pub const fn is_derived(&self) -> bool {
        self.origin.is_projected()
    }

    pub(crate) const fn protocol_fences(&self) -> bool {
        matches!(self.examples, ExamplePolicy::ProtocolFences)
    }

    pub(crate) const fn examples_content(&self) -> bool {
        matches!(
            self.examples,
            ExamplePolicy::Content | ExamplePolicy::ProtocolFences
        )
    }

    /// The grammar's declared id.
    ///
    /// See [`Grammar::compile_governed`]'s module example.
    #[must_use]
    pub fn id(&self) -> &str {
        &self.id
    }

    /// The SHA-256 digest of the grammar source text.
    ///
    /// ```
    /// # use purrassist_core::grammar::Grammar;
    /// # use purrassist_core::{Budget, Governor, digest::Digest};
    /// let text = "grammar \"g\"; call = \"<c>\"; result = \"<r>\"; declaration = \"<d>\";";
    /// let grammar = Grammar::compile_governed(text, &mut Governor::new(Budget::default())).unwrap();
    /// assert_eq!(grammar.digest(), Digest::of(text.as_bytes()));
    /// ```
    #[must_use]
    pub const fn digest(&self) -> Digest {
        self.digest
    }

    /// The `call` production.
    ///
    /// See the [module documentation](self) for an example.
    #[must_use]
    pub fn call(&self) -> &Expr {
        &self.productions[self.call.index()].expr
    }

    /// Whether the `call` production carries call ids: some path through
    /// it, following references, holds an `id:` capture, and the grammar
    /// does not declare `optional-id;`. A call of such a dialect that has
    /// no id omitted one the markup provides for, and printing writes the
    /// call's id. An `optional-id` grammar still reads an id a model adds
    /// (kept as the call's source id), but a call without one omitted
    /// nothing, and printing writes none.
    ///
    /// ```
    /// use purrassist_core::tool_call::DialectId;
    /// assert!(DialectId::OpenAiToolCalls.grammar().call_carries_ids());
    /// assert!(!DialectId::Hermes.grammar().call_carries_ids());
    /// assert!(!DialectId::Qwen3CoderXml.grammar().call_carries_ids());
    /// ```
    #[must_use]
    pub const fn call_carries_ids(&self) -> bool {
        self.call_ids
    }

    /// Whether the grammar declares `declaration-content;`: a call of this
    /// dialect whose source begins with its JSON object (no opener token
    /// before it) and whose arguments have the shape of a tool
    /// declaration's parameters schema (an object with `"type": "object"`
    /// and a `"properties"` object) is content, not a call, unless the
    /// named tool is declared and resolves those arguments with no guess
    /// and no loss (`CallOutcome::Resolved`). A pasted JSON Schema or tool
    /// declaration is then never read as a call to the tool it describes.
    ///
    /// ```
    /// use purrassist_core::tool_call::DialectId;
    /// assert!(DialectId::Llama3Json.grammar().declaration_content());
    /// assert!(DialectId::BareJson.grammar().declaration_content());
    /// assert!(!DialectId::Hermes.grammar().declaration_content());
    /// ```
    #[must_use]
    pub const fn declaration_content(&self) -> bool {
        self.declaration_content
    }

    /// Whether the grammar declares `json-envelope;`: its call markup is a
    /// JSON envelope, which the repair search reads with the JSON syntax
    /// slips the `json` codec repairs inside arguments, each recorded under
    /// the same `json.syntax.*` rule: single quotes, or raw control
    /// characters beside a string's quotes, deleted (`json.syntax.string`),
    /// a member key without quotes (`json.syntax.bare-key`), a missing `:`
    /// (`json.syntax.missing-colon`) or `,` (`json.syntax.missing-comma`),
    /// a trailing comma before `}` or `]` (`json.syntax.trailing-comma`),
    /// and a comment (`json.syntax.comment`). Each is a non-guess
    /// single-reading repair, so a call keeps the outcome it would have
    /// with the same slip inside its arguments.
    ///
    /// ```
    /// use purrassist_core::tool_call::{
    ///     CallOutcome, DialectId, ToolDefinition, ToolRecoveryRequest, ToolSet,
    /// };
    /// use purrassist_core::{Budget, Outcome};
    /// assert!(DialectId::Hermes.grammar().json_envelope());
    /// assert!(!DialectId::Qwen3CoderXml.grammar().json_envelope());
    ///
    /// // A Python-repr envelope with a trailing comma is still a call.
    /// let tools = ToolSet::compile([ToolDefinition::new("ls")], Budget::default()).unwrap();
    /// let output = b"<tool_call>{'name': 'ls', 'arguments': {},}</tool_call>";
    /// let result = tools.recover(output, &ToolRecoveryRequest::default(), purrassist_core::tool_call::DialectSet::built_in());
    /// let Outcome::Resolved(calls) = &result.outcome else { panic!() };
    /// let call = &calls.calls[0];
    /// assert_eq!(call.outcome, CallOutcome::Resolved);
    /// let rules: Vec<&str> = call.repairs.evidence.iter().map(|e| e.rule.as_str()).collect();
    /// assert!(rules.contains(&"json.syntax.string"));
    /// assert!(rules.contains(&"json.syntax.trailing-comma"));
    /// ```
    #[must_use]
    pub const fn json_envelope(&self) -> bool {
        self.json_envelope
    }

    /// The `result` production.
    ///
    /// ```
    /// # use purrassist_core::grammar::{Expr, Grammar};
    /// # use purrassist_core::{Budget, Governor};
    /// let text = "grammar \"g\"; call = \"<c>\"; result = \"<r>\"; declaration = \"<d>\";";
    /// let grammar = Grammar::compile_governed(text, &mut Governor::new(Budget::default())).unwrap();
    /// let Expr::Literal(opener) = grammar.result() else { unreachable!() };
    /// assert_eq!(grammar.literal(*opener), b"<r>");
    /// ```
    #[must_use]
    pub fn result(&self) -> &Expr {
        &self.productions[self.result.index()].expr
    }

    /// The `declaration` production, retained for printing.
    ///
    /// ```
    /// # use purrassist_core::grammar::{Expr, Grammar};
    /// # use purrassist_core::{Budget, Governor};
    /// let text = "grammar \"g\"; call = \"<c>\"; result = \"<r>\"; declaration = \"<d>\";";
    /// let grammar = Grammar::compile_governed(text, &mut Governor::new(Budget::default())).unwrap();
    /// assert!(matches!(grammar.declaration(), Expr::Literal(_)));
    /// ```
    #[must_use]
    pub fn declaration(&self) -> &Expr {
        &self.productions[self.declaration.index()].expr
    }

    /// The production named `name`, with its id.
    ///
    /// ```
    /// # use purrassist_core::grammar::Grammar;
    /// # use purrassist_core::{Budget, Governor};
    /// let text = "grammar \"g\"; w = /[a-z]+/; call = \"<c>\" w; result = \"<r>\"; declaration = \"<d>\";";
    /// let grammar = Grammar::compile_governed(text, &mut Governor::new(Budget::default())).unwrap();
    /// let (id, _) = grammar.production("w").unwrap();
    /// assert_eq!(grammar.production_name(id), "w");
    /// assert!(grammar.production("missing").is_none());
    /// ```
    #[must_use]
    pub fn production(&self, name: &str) -> Option<(ProductionId, &Expr)> {
        self.productions
            .iter()
            .enumerate()
            .find(|(_, production)| production.name.as_str() == name)
            .map(|(index, production)| (ProductionId(index_u32(index)), &production.expr))
    }

    /// The name of production `id`.
    ///
    /// See [`CompiledGrammar::production`].
    #[must_use]
    pub fn production_name(&self, id: ProductionId) -> &str {
        &self.productions[id.index()].name
    }

    /// The expression of production `id`.
    ///
    /// ```
    /// # use purrassist_core::grammar::{Expr, Grammar};
    /// # use purrassist_core::{Budget, Governor};
    /// let text = "grammar \"g\"; w = /[a-z]+/; call = \"<c>\" w; result = \"<r>\"; declaration = \"<d>\";";
    /// let grammar = Grammar::compile_governed(text, &mut Governor::new(Budget::default())).unwrap();
    /// let (id, _) = grammar.production("w").unwrap();
    /// let Expr::Class(class) = grammar.production_expr(id) else { unreachable!() };
    /// assert_eq!(grammar.class_source(*class), "[a-z]+");
    /// ```
    #[must_use]
    pub fn production_expr(&self, id: ProductionId) -> &Expr {
        &self.productions[id.index()].expr
    }

    /// The bytes of literal `id`.
    ///
    /// See [`CompiledGrammar::result`].
    #[must_use]
    pub fn literal(&self, id: LiteralId) -> &[u8] {
        &self.literals[id.index()].bytes
    }

    /// The spellings of closer class `id`, canonical first.
    ///
    /// See the [module documentation](self) for an example.
    #[must_use]
    pub fn closer_spellings(&self, id: CloserId) -> &[crate::contract::ScratchVec<u8>] {
        &self.closers[id.index()].spellings
    }

    /// The declared name of closer class `id`.
    ///
    /// ```
    /// # use purrassist_core::grammar::{Expr, Grammar};
    /// # use purrassist_core::{Budget, Governor};
    /// let text = "grammar \"g\"; closer end = \"</c>\"; call = \"<c>\" end; result = \"<r>\"; declaration = \"<d>\";";
    /// let grammar = Grammar::compile_governed(text, &mut Governor::new(Budget::default())).unwrap();
    /// let Expr::Sequence(items) = grammar.call() else { unreachable!() };
    /// let Expr::Closer(end) = items[1] else { unreachable!() };
    /// assert_eq!(grammar.closer_name(end), "end");
    /// ```
    #[must_use]
    pub fn closer_name(&self, id: CloserId) -> &str {
        &self.closers[id.index()].name
    }

    /// The pattern source of class terminal `id`, as written.
    ///
    /// See [`CompiledGrammar::production_expr`].
    #[must_use]
    pub fn class_source(&self, id: ClassId) -> &str {
        &self.classes[id.index()].source
    }

    /// The declared delimiters of delimiter set `id` (confusable spellings
    /// the matcher also accepts are not listed).
    ///
    /// ```
    /// # use purrassist_core::grammar::{Expr, Grammar};
    /// # use purrassist_core::{Budget, Governor};
    /// let text = "grammar \"g\"; call = \"<c>\" until(\"</c>\", \"<c>\"); result = \"<r>\"; declaration = \"<d>\";";
    /// let grammar = Grammar::compile_governed(text, &mut Governor::new(Budget::default())).unwrap();
    /// let Expr::Sequence(items) = grammar.call() else { unreachable!() };
    /// let Expr::Until(set) = items[1] else { unreachable!() };
    /// assert_eq!(grammar.delimiters(set).iter().map(|bytes| bytes.as_slice()).collect::<Vec<_>>(), [&b"</c>"[..], &b"<c>"[..]]);
    /// ```
    #[must_use]
    pub fn delimiters(&self, id: DelimiterSetId) -> &[crate::contract::ScratchVec<u8>] {
        &self.delimiters[id.index()].declared
    }

    /// The declared confusable pairs `(canonical, variant)`.
    ///
    /// ```
    /// # use purrassist_core::grammar::Grammar;
    /// # use purrassist_core::{Budget, Governor};
    /// let text = "grammar \"g\"; confusable \"｜\" \"|\"; call = \"<｜c｜>\"; result = \"<r>\"; declaration = \"<d>\";";
    /// let grammar = Grammar::compile_governed(text, &mut Governor::new(Budget::default())).unwrap();
    /// assert_eq!(grammar.confusables()[0].0.as_slice(), "｜".as_bytes());
    /// assert_eq!(grammar.confusables()[0].1.as_slice(), b"|");
    /// ```
    #[must_use]
    pub fn confusables(
        &self,
    ) -> &[(
        crate::contract::ScratchVec<u8>,
        crate::contract::ScratchVec<u8>,
    )] {
        &self.confusables
    }

    /// The printing layout of production `id`: the text a `layout`
    /// statement gives it, which the canonical printer writes where the
    /// production occurs uncaptured (including where it is optional).
    ///
    /// ```
    /// # use purrassist_core::grammar::Grammar;
    /// # use purrassist_core::{Budget, Governor};
    /// let text = "grammar \"g\"; ws = /[ \\n]+/; layout ws \"\\n\"; call = \"<c>\" ws?; result = \"<r>\"; declaration = \"<d>\";";
    /// let grammar = Grammar::compile_governed(text, &mut Governor::new(Budget::default())).unwrap();
    /// let (ws, _) = grammar.production("ws").unwrap();
    /// assert_eq!(grammar.layout(ws), Some(&b"\n"[..]));
    /// let (call, _) = grammar.production("call").unwrap();
    /// assert_eq!(grammar.layout(call), None);
    /// ```
    #[must_use]
    pub fn layout(&self, id: ProductionId) -> Option<&[u8]> {
        self.layouts[id.index()].as_deref()
    }

    /// The first reasoning marker pair `(open, close)`, when declared (see
    /// [`CompiledGrammar::reasoning_markers`] for every pair).
    ///
    /// ```
    /// # use purrassist_core::grammar::Grammar;
    /// # use purrassist_core::{Budget, Governor};
    /// let text = "grammar \"g\"; reasoning \"<think>\" \"</think>\"; call = \"<c>\"; result = \"<r>\"; declaration = \"<d>\";";
    /// let grammar = Grammar::compile_governed(text, &mut Governor::new(Budget::default())).unwrap();
    /// assert_eq!(grammar.reasoning(), Some((&b"<think>"[..], &b"</think>"[..])));
    /// ```
    #[must_use]
    pub fn reasoning(&self) -> Option<(&[u8], &[u8])> {
        self.reasoning
            .first()
            .map(|(open, close)| (open.as_slice(), close.as_slice()))
    }

    /// Every reasoning marker pair `(open, close)`, in declaration order: a
    /// grammar may declare several (one per spelling of a reasoning block).
    ///
    /// ```
    /// # use purrassist_core::grammar::Grammar;
    /// # use purrassist_core::{Budget, Governor};
    /// let text = "grammar \"g\"; reasoning \"<think>\" \"</think>\"; reasoning \"[T]\" \"[/T]\"; call = \"<c>\"; result = \"<r>\"; declaration = \"<d>\";";
    /// let grammar = Grammar::compile_governed(text, &mut Governor::new(Budget::default())).unwrap();
    /// assert_eq!(grammar.reasoning_markers().len(), 2);
    /// assert_eq!(grammar.reasoning_markers()[1].0.as_slice(), b"[T]");
    /// assert_eq!(grammar.reasoning_markers()[1].1.as_slice(), b"[/T]");
    /// ```
    #[must_use]
    pub fn reasoning_markers(
        &self,
    ) -> &[(
        crate::contract::ScratchVec<u8>,
        crate::contract::ScratchVec<u8>,
    )] {
        &self.reasoning
    }

    /// Per [`Self::reasoning_markers`] pair, whether it is declared
    /// `explicit` (`reasoning "OPEN" "CLOSE" explicit;`): its block exists
    /// only after its own opener in the output, never opened by a prompt
    /// template, so its closer never ends a block the turn starts in
    /// ([`ReasoningPolicy::Separate`](crate::tool_call::ReasoningPolicy::Separate)
    /// with `starts_open`). Anthropic's thinking content blocks are
    /// explicit: their closers (`"}`, `", "signature": "`) are ordinary JSON
    /// that a call's arguments also contain.
    ///
    /// ```
    /// # use purrassist_core::grammar::Grammar;
    /// # use purrassist_core::{Budget, Governor};
    /// let text = "grammar \"g\"; reasoning \"<think>\" \"</think>\"; reasoning \"{\\\"t\\\":\\\"\" \"\\\"}\" explicit; call = \"<c>\"; result = \"<r>\"; declaration = \"<d>\";";
    /// let grammar = Grammar::compile_governed(text, &mut Governor::new(Budget::default())).unwrap();
    /// assert_eq!(grammar.reasoning_explicit(), [false, true]);
    /// ```
    #[must_use]
    pub fn reasoning_explicit(&self) -> &[bool] {
        &self.explicit_reasoning
    }

    /// The maximum number of simultaneously live recognizer configurations
    /// for this grammar's `call` and `result` productions: one per program
    /// location, plus one per byte position of each literal (canonical,
    /// variant, confusable and stray-closer spellings). `K_THREAD` times
    /// this bounds the configuration-step work per input byte; see
    /// [`cost`].
    ///
    /// ```
    /// # use purrassist_core::grammar::Grammar;
    /// # use purrassist_core::{Budget, Governor};
    /// let text = "grammar \"g\"; call = \"<c>\"; result = \"<r>\"; declaration = \"<d>\";";
    /// let grammar = Grammar::compile_governed(text, &mut Governor::new(Budget::default())).unwrap();
    /// assert_eq!(grammar.configuration_bound(), 6); // two 3-byte literals
    /// ```
    #[must_use]
    pub fn configuration_bound(&self) -> u64 {
        self.programs.iter().map(|program| program.bound).sum()
    }

    /// Per opener alternative of the `call` production, the spellings of its
    /// opener and of the literals that can end it (a literal from which the
    /// production completes without further input: the wrapper or section
    /// closer, the final brace of a bare object), each with its declared
    /// closer variants and confusable spellings, computed when the grammar
    /// is compiled, and whether its opener recurs inside one call. A
    /// rejected attempt's markup runs to its alternative's end literal (see
    /// [`ToolSet::recover`](crate::tool_call::ToolSet::recover)).
    ///
    /// ```
    /// use purrassist_core::tool_call::DialectId;
    /// let ends = DialectId::Hermes.grammar().call_ends();
    /// assert!(ends[0].openers().iter().any(|bytes| bytes.as_slice() == b"<tool_call>"));
    /// assert!(ends[0].closers().iter().any(|bytes| bytes.as_slice() == b"</tool_call>"));
    /// assert!(!ends[0].chained);
    /// assert!(ends[0].call_closers().iter().any(|bytes| bytes.as_slice() == b"</tool_call>"));
    /// // A section-less Kimi-K2 attempt chains its calls.
    /// let kimi = DialectId::KimiK2.grammar().call_ends();
    /// let bare = kimi.iter().find(|end| end.openers().iter().any(|bytes| bytes.as_slice() == b"<|tool_call_begin|>")).unwrap();
    /// assert!(bare.chained);
    /// // Each chained call ends at its own closer.
    /// assert!(bare.call_closers().iter().any(|bytes| bytes.as_slice() == b"<|tool_call_end|>"));
    /// ```
    #[must_use]
    pub fn call_ends(&self) -> &[CallEnd] {
        &self.call_ends
    }

    /// Every spelling (canonical, declared closer variant, confusable) of
    /// every literal the `call` and `result` productions match, longest
    /// first. A rejected attempt's span never ends inside one of them that
    /// began in the span, and its failure lies at most this long past the
    /// span's end. The returned slice borrows read-only retained owners;
    /// it does not allocate or clone their compiler admission.
    ///
    /// ```
    /// use purrassist_core::tool_call::DialectId;
    /// let literals = DialectId::Qwen3CoderXml.grammar().call_literals();
    /// assert!(literals.iter().any(|bytes| bytes.as_slice() == b"</function>"));
    /// assert!(literals.windows(2).all(|pair| pair[0].len() >= pair[1].len()));
    /// ```
    #[must_use]
    pub fn call_literals(&self) -> &[crate::contract::ScratchVec<u8>] {
        &self.call_literals
    }

    /// How many byte offsets of `output` begin a spelling of one of the
    /// `call` production's opener literals: the canonical spelling, a
    /// declared closer variant, a confusable spelling, or (with
    /// `json-envelope`) a JSON syntax spelling. Every call this
    /// grammar can read, and every attempt it can reject, starts at one of
    /// them, so the count bounds the calls and call attempts of the output
    /// (an opener cut off by the end of the output is not counted).
    ///
    /// A pure function of the bytes and the grammar: a scan of each byte
    /// that can begin an opener against the opener spellings, with no
    /// allocation and no governor, so it can size a budget before the
    /// governed recovery starts (see
    /// [`ToolRecoveryRequest::sized`](crate::tool_call::ToolRecoveryRequest::sized)).
    ///
    /// ```
    /// # use purrassist_core::grammar::Grammar;
    /// # use purrassist_core::{Budget, Governor};
    /// let text = "grammar \"g\"; call = (\"<c>\" | \"[c]\") \"x\"; result = \"<r>\"; declaration = \"<d>\";";
    /// let grammar = Grammar::compile_governed(text, &mut Governor::new(Budget::default())).unwrap();
    /// assert_eq!(grammar.call_openers(b"<c>x [c]x <r> <c"), 2);
    /// assert_eq!(grammar.call_openers(b""), 0);
    /// ```
    #[must_use]
    pub fn call_openers(&self, output: &[u8]) -> u64 {
        let program = &self.programs[0];
        let opens_at = |rest: &[u8]| {
            program.openers.iter().any(|&pc| {
                let compile::Inst::Lit { lit, .. } = program.insts[pc as usize] else {
                    return false;
                };
                let tables = &self.literal_tables[lit as usize];
                rest.starts_with(&self.literals[lit as usize].bytes)
                    || tables
                        .variants
                        .list
                        .iter()
                        .chain(&tables.confusables.list)
                        .chain(tables.json.iter().flat_map(|json| &json.list))
                        .any(|spelling| rest.starts_with(spelling))
            })
        };
        let mut count = 0_u64;
        for (at, &byte) in output.iter().enumerate() {
            if program.starts_with(byte) && opens_at(&output[at..]) {
                count += 1;
            }
        }
        count
    }

    /// The longest byte length of any literal spelling, delimiter, or
    /// reasoning marker in this grammar: how far a repair or a delimiter
    /// replay may look back.
    ///
    /// ```
    /// # use purrassist_core::grammar::Grammar;
    /// # use purrassist_core::{Budget, Governor};
    /// let text = "grammar \"g\"; call = \"<call>\"; result = \"<r>\"; declaration = \"<d>\";";
    /// let grammar = Grammar::compile_governed(text, &mut Governor::new(Budget::default())).unwrap();
    /// assert_eq!(grammar.longest_literal(), 6);
    /// ```
    #[must_use]
    pub const fn longest_literal(&self) -> usize {
        self.longest
    }
}

/// A table index as a compact `u32` id (tables never approach `u32::MAX`
/// entries under any governed budget; an overflow saturates).
pub(crate) fn index_u32(index: usize) -> u32 {
    u32::try_from(index).unwrap_or(u32::MAX)
}
