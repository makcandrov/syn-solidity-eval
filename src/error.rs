use proc_macro2::Span;
use quick_impl::quick_impl_all;
use std::fmt;

/// Why an evaluation failed. `E` is the resolver's error type.
#[quick_impl_all(pub const is)]
#[derive(Debug, Clone, thiserror::Error)]
pub enum EvalErrorKind<E> {
    /// The expression nests deeper than the evaluator's depth limit.
    #[error("recursion limit reached ({max_depth})")]
    RecursionLimit { max_depth: usize },
    /// The resolver failed on this path.
    #[error("failed to resolve `{path}`: {error}")]
    Resolver { path: String, error: E },
    /// The expression is not a compile-time constant, or is not supported yet.
    #[error("unsupported expression: {0}")]
    Unsupported(String),
    /// A literal is malformed, not an integer, or does not fit in 256 bits.
    #[error("invalid literal: {0}")]
    InvalidLiteral(String),
    /// An operator, conversion or builtin was applied to the wrong types.
    #[error("type error: {0}")]
    Type(String),
    /// Division, modulo, `addmod` or `mulmod` by zero.
    #[error("division by zero")]
    DivisionByZero,
}

/// An evaluation error, with the span of the expression that caused it.
#[derive(Debug, thiserror::Error)]
#[error("{kind}")]
pub struct EvalError<E> {
    kind: EvalErrorKind<E>,
    span: Span,
}

/// The result of an evaluation. `E` is the resolver's error type.
pub type EvalResult<T, E> = Result<T, EvalError<E>>;

/// Unknown identifier.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, thiserror::Error)]
#[error("unknown identifier")]
pub struct UnknownIdentifier;

/// The error of an `Option<R>` resolver. `E` is the error type of `R`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, thiserror::Error)]
pub enum OptResolveError<E> {
    /// The inner resolver failed.
    #[error(transparent)]
    Resolve(E),
    /// The resolver is `None`.
    #[error("no resolver")]
    NoResolver,
}

impl<E> EvalError<E> {
    /// Creates an error of `kind` at `span`.
    pub const fn new(kind: EvalErrorKind<E>, span: Span) -> Self {
        Self { kind, span }
    }

    /// Creates an [`EvalErrorKind::RecursionLimit`] error at `span`.
    pub const fn recursion_limit(max_depth: usize, span: Span) -> Self {
        Self::new(EvalErrorKind::RecursionLimit { max_depth }, span)
    }

    /// Returns why the evaluation failed.
    pub const fn kind(&self) -> &EvalErrorKind<E> {
        &self.kind
    }

    /// Returns why the evaluation failed, discarding the span.
    pub fn into_kind(self) -> EvalErrorKind<E> {
        self.kind
    }

    /// Returns the span of the expression that caused the error.
    pub const fn span(&self) -> Span {
        self.span
    }
}

impl<E: fmt::Display> From<EvalError<E>> for syn::Error {
    fn from(error: EvalError<E>) -> Self {
        Self::new(error.span, error.kind)
    }
}

pub(crate) trait At<T, E> {
    fn at(self, span: Span) -> Result<T, EvalError<E>>;
}

impl<T, E> At<T, E> for Result<T, EvalErrorKind<E>> {
    fn at(self, span: Span) -> Result<T, EvalError<E>> {
        self.map_err(|kind| EvalError::new(kind, span))
    }
}

pub(crate) fn type_err<T, E>(msg: impl Into<String>) -> Result<T, EvalErrorKind<E>> {
    Err(EvalErrorKind::Type(msg.into()))
}
