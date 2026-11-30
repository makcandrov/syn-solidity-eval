#![doc = include_str!("../README.md")]

mod error;
mod eval;
mod lit;
mod ops;
mod resolver;
mod value;

pub use error::{EvalError, EvalErrorKind, EvalResult, OptResolveError, UnknownIdentifier};
pub use eval::Evaluator;
pub use resolver::{Resolved, Resolver, ResolverResult};

use alloy_primitives::U256;
use syn_solidity::Expr;

/// Evaluates a constant expression to a 256-bit word, laid out as on the EVM stack.
///
/// Fails on any identifier; use [`eval_with`] to resolve them.
pub fn eval(expr: &Expr) -> EvalResult<U256, UnknownIdentifier> {
    eval_with(expr, ())
}

/// Evaluates a constant expression to a 256-bit word, laid out as on the EVM stack.
///
/// Identifiers are replaced by the expression `resolver` returns for them.
pub fn eval_with<'e, R: Resolver<'e>>(expr: &Expr, resolver: R) -> EvalResult<U256, R::Error> {
    Evaluator::new(resolver).eval(expr)
}
