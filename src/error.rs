use proc_macro2::Span;
use quick_impl::quick_impl_all;
use std::fmt;

/// Why an evaluation failed. `E` is the resolver's error type.
#[derive(Debug, Clone, thiserror::Error)]
#[quick_impl_all(pub const is)]
pub enum EvalErrorKind<E> {
    /// The expression nests deeper than the evaluator's depth limit.
    #[error("recursion limit reached ({max_depth})")]
    RecursionLimit { max_depth: usize },
    /// The resolver does not know this path.
    #[error("cannot resolve `{0}`")]
    Unresolved(String),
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
#[derive(Debug)]
pub struct EvalError<E> {
    kind: EvalErrorKind<E>,
    span: Span,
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

impl<E: fmt::Display> fmt::Display for EvalError<E> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.kind.fmt(f)
    }
}

impl<E: fmt::Debug + fmt::Display> std::error::Error for EvalError<E> {}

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
