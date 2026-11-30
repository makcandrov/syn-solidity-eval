use syn_solidity::{Expr, SolIdent, SolPath};

use crate::{OptResolveError, UnknownIdentifier};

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

impl<'e, R> Resolver<'e> for Option<R>
where
    R: Resolver<'e>,
{
    type Error = OptResolveError<R::Error>;

    fn resolve(&mut self, path: &SolPath) -> Result<&'e Expr, Self::Error> {
        self.as_mut().map_or(Err(OptResolveError::NoResolver), |r| {
            r.resolve(path).map_err(OptResolveError::Resolve)
        })
    }

    fn resolve_ident(&mut self, ident: &SolIdent) -> Result<&'e Expr, Self::Error> {
        self.as_mut().map_or(Err(OptResolveError::NoResolver), |r| {
            r.resolve_ident(ident).map_err(OptResolveError::Resolve)
        })
    }
}
