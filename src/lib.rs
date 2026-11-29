#![doc = include_str!("../README.md")]

mod error;
mod eval;
mod lit;
mod ops;
mod value;

pub use error::{EvalError, EvalErrorKind};
pub use eval::Evaluator;

use alloy_primitives::U256;
use syn_solidity::{Expr, SolPath};

/// Resolves identifiers (`FOO`, `Lib.FOO`) to the expressions they stand for.
///
/// Implemented for `()`, which resolves nothing, and for closures.
pub trait Resolver {
    type Error;

    /// Returns the expression bound to `path`, or `None` if it is unknown.
    fn resolve(&mut self, path: &SolPath) -> Result<Option<Expr>, Self::Error>;
}

impl Resolver for () {
    type Error = !;

    fn resolve(&mut self, _path: &SolPath) -> Result<Option<Expr>, Self::Error> {
        Ok(None)
    }
}

impl<F, E> Resolver for F
where
    F: FnMut(&SolPath) -> Result<Option<Expr>, E>,
{
    type Error = E;

    fn resolve(&mut self, path: &SolPath) -> Result<Option<Expr>, Self::Error> {
        self(path)
    }
}

/// Evaluates a constant expression to a 256-bit word, laid out as on the EVM stack.
///
/// Fails on any identifier; use [`eval_with`] to resolve them.
pub fn eval(expr: &Expr) -> Result<U256, EvalError<!>> {
    eval_with(expr, ())
}

/// Evaluates a constant expression to a 256-bit word, laid out as on the EVM stack.
///
/// Identifiers are replaced by the expression `resolver` returns for them.
pub fn eval_with<R: Resolver>(expr: &Expr, resolver: R) -> Result<U256, EvalError<R::Error>> {
    Evaluator::new(resolver).eval(expr)
}
