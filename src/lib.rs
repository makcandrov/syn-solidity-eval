#![doc = include_str!("../README.md")]

mod error;
mod eval;
mod lit;
mod ops;
mod value;

pub use error::{EvalError, EvalErrorKind, UnknownIdentifier};
pub use eval::Evaluator;

use alloy_primitives::U256;
use syn_solidity::{Expr, SolIdent, SolPath};

/// Resolves identifiers (`FOO`, `Lib.FOO`) to the expressions they stand for.
pub trait Resolver<'e> {
    type Error;

    /// Returns the expression bound to `path`, or why it cannot be resolved.
    fn resolve(&mut self, path: &SolPath) -> Result<&'e Expr, Self::Error>;

    /// Returns the expression bound to the single identifier `ident`, or why it cannot be resolved.
    ///
    /// Defaults to [`resolve`](Self::resolve) with a one-segment path.
    fn resolve_ident(&mut self, ident: &SolIdent) -> Result<&'e Expr, Self::Error> {
        let path = SolPath::from_iter(std::iter::once(ident.clone()));
        self.resolve(&path)
    }
}

impl<'e> Resolver<'e> for () {
    type Error = UnknownIdentifier;

    fn resolve(&mut self, _path: &SolPath) -> Result<&'e Expr, Self::Error> {
        Err(UnknownIdentifier)
    }
}

impl<'e, F, E> Resolver<'e> for F
where
    F: FnMut(&SolPath) -> Result<&'e Expr, E>,
{
    type Error = E;

    fn resolve(&mut self, path: &SolPath) -> Result<&'e Expr, Self::Error> {
        self(path)
    }
}

/// Evaluates a constant expression to a 256-bit word, laid out as on the EVM stack.
///
/// Fails on any identifier; use [`eval_with`] to resolve them.
pub fn eval(expr: &Expr) -> Result<U256, EvalError<UnknownIdentifier>> {
    eval_with(expr, ())
}

/// Evaluates a constant expression to a 256-bit word, laid out as on the EVM stack.
///
/// Identifiers are replaced by the expression `resolver` returns for them.
pub fn eval_with<'e, R: Resolver<'e>>(
    expr: &Expr,
    resolver: R,
) -> Result<U256, EvalError<R::Error>> {
    Evaluator::new(resolver).eval(expr)
}
