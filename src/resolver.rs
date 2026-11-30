use crate::{OptResolveError, UnknownIdentifier};
use std::iter;
use syn_solidity::{Expr, SolIdent, SolPath};

/// An expression returned by a [`Resolver`], with the resolver for the identifiers inside it.
#[derive(Debug, Clone)]
pub struct Resolved<'e, R> {
    /// The expression bound to the resolved path.
    pub expr: &'e Expr,
    /// Resolves the identifiers in `expr`, e.g. in the scope of the library that defines it.
    pub resolver: R,
}

impl<'e, R> Resolved<'e, R> {
    /// Maps the resolver with `map`, keeping the expression.
    pub fn map_resolver<S>(self, map: impl FnOnce(R) -> S) -> Resolved<'e, S> {
        Resolved {
            expr: self.expr,
            resolver: map(self.resolver),
        }
    }
}

/// The result of [`Resolver::resolve`].
pub type ResolverResult<'e, R> = Result<Resolved<'e, R>, <R as Resolver<'e>>::Error>;

/// Resolves identifiers (`FOO`, `Lib.FOO`) to the expressions they stand for.
pub trait Resolver<'e>: Sized {
    /// Why a path cannot be resolved.
    type Error;

    /// Returns the expression bound to `path` and the resolver for its identifiers, or why it
    /// cannot be resolved.
    fn resolve(&self, path: &SolPath) -> ResolverResult<'e, Self>;

    /// Returns the expression bound to the single identifier `ident` and the resolver for its
    /// identifiers, or why it cannot be resolved.
    ///
    /// Defaults to [`resolve`](Self::resolve) with a one-segment path.
    #[inline]
    fn resolve_ident(&self, ident: &SolIdent) -> ResolverResult<'e, Self> {
        let path = SolPath::from_iter(iter::once(ident.clone()));
        self.resolve(&path)
    }
}

impl<'e> Resolver<'e> for () {
    type Error = UnknownIdentifier;

    fn resolve(&self, _: &SolPath) -> ResolverResult<'e, Self> {
        Err(UnknownIdentifier)
    }

    fn resolve_ident(&self, _: &SolIdent) -> ResolverResult<'e, Self> {
        Err(UnknownIdentifier)
    }
}

impl<'e, R> Resolver<'e> for Option<R>
where
    R: Resolver<'e>,
{
    type Error = OptResolveError<R::Error>;

    fn resolve(&self, path: &SolPath) -> ResolverResult<'e, Self> {
        match self {
            Some(r) => {
                let resolved = r.resolve(path).map_err(OptResolveError::Resolve)?;
                Ok(resolved.map_resolver(Option::Some))
            }
            None => Err(OptResolveError::NoResolver),
        }
    }

    fn resolve_ident(&self, ident: &SolIdent) -> ResolverResult<'e, Self> {
        match self {
            Some(r) => {
                let resolved = r.resolve_ident(ident).map_err(OptResolveError::Resolve)?;
                Ok(resolved.map_resolver(Option::Some))
            }
            None => Err(OptResolveError::NoResolver),
        }
    }
}
