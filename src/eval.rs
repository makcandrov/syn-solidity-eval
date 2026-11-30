use crate::{
    Resolved, Resolver,
    error::{At, EvalError, EvalErrorKind, type_err},
    lit, ops,
    value::{self, BytesKind, Ty, Value},
};
use proc_macro2::Span;
use quick_impl::quick_impl;
use ruint::aliases::U256;
use sha3::{Digest, Keccak256};
use std::{iter, num::NonZeroU16};
use syn::{Token, punctuated::Punctuated};
use syn_solidity::{
    ArgList, ArgListImpl, BinOp, Expr, Lit, SolIdent, SolPath, Spanned, Type, UnOp,
};

type Result<T, E> = std::result::Result<T, EvalError<E>>;
type Args = Punctuated<Expr, Token![,]>;

const RUNTIME_ROOTS: &[&str] = &["msg", "block", "tx", "abi", "this", "super", "now"];

/// Evaluates constant expressions, resolving identifiers with a [`Resolver`].
#[derive(Debug, Clone, PartialEq, Eq)]
#[quick_impl]
pub struct Evaluator<R = ()> {
    #[quick_impl(pub get, pub get_mut, pub into, replace)]
    resolver: R,
    depth: usize,
    #[quick_impl(pub with, pub get_clone = "{}")]
    max_depth: usize,
}

impl<'e, R: Resolver<'e> + Default> Default for Evaluator<R> {
    fn default() -> Self {
        Self::new(R::default())
    }
}

impl<'e, R: Resolver<'e>> Evaluator<R> {
    /// Default nesting limit, counting the expressions returned by the resolver.
    pub const DEFAULT_MAX_DEPTH: usize = 256;

    /// Creates an evaluator using `resolver`, with the default depth limit.
    pub const fn new(resolver: R) -> Self {
        Self {
            resolver,
            depth: 0,
            max_depth: Self::DEFAULT_MAX_DEPTH,
        }
    }

    /// Evaluates `expr` to a 256-bit word, laid out as on the EVM stack.
    pub fn eval(&mut self, expr: &Expr) -> Result<U256, R::Error> {
        Ok(self.eval_scalar(expr)?.0)
    }

    fn eval_expr_with(&mut self, expr: &Expr, resolver: R) -> Result<Value, R::Error> {
        let resolver = self.replace_resolver(resolver);
        let result = self.eval_expr(expr);
        self.replace_resolver(resolver);
        result
    }

    fn eval_expr(&mut self, expr: &Expr) -> Result<Value, R::Error> {
        if self.depth >= self.max_depth {
            return Err(EvalError::recursion_limit(self.max_depth, expr.span()));
        }
        self.depth += 1;
        let result = self.eval_expr_inner(expr);
        self.depth -= 1;
        result
    }

    fn eval_expr_inner(&mut self, expr: &Expr) -> Result<Value, R::Error> {
        let span = expr.span();
        match expr {
            Expr::Lit(Lit::Bool(lit)) => Ok(Value::bool(lit.value)),
            Expr::Lit(Lit::Number(lit)) => lit::number(lit, 1).map(Value::literal).at(span),
            Expr::LitDenominated(lit) => lit::number(&lit.number, lit.denom.value())
                .map(Value::literal)
                .at(span),
            Expr::Lit(Lit::Str(lit)) => {
                Ok(Value::Bytes(lit.value().into_bytes(), BytesKind::Literal))
            }
            Expr::Lit(Lit::Unicode(lit)) => {
                Ok(Value::Bytes(lit.value().into_bytes(), BytesKind::Literal))
            }
            Expr::Lit(Lit::Hex(lit)) => lit::hex_str(lit)
                .map(|data| Value::Bytes(data, BytesKind::Literal))
                .at(span),
            Expr::Ident(ident) => self.resolve(iter::once(ident.clone()).collect(), span),
            Expr::Tuple(tuple) if tuple.elems.len() == 1 => self.eval_expr(&tuple.elems[0]),
            Expr::Tuple(_) => unsupported("tuple", span),
            Expr::Payable(payable) => {
                let [value] = self.eval_args("payable", args_list(&payable.args, span)?, span)?;
                value.convert(&Type::Address(span, None)).at(span)
            }
            Expr::Member(member) => self.eval_member(&member.expr, &member.member),
            Expr::Call(call) => self.eval_call(&call.expr, &call.args, span),
            Expr::Unary(unary) => match unary.op {
                UnOp::Increment(..) | UnOp::Decrement(..) => {
                    unsupported("increment/decrement", span)
                }
                op => {
                    let value = self.eval_expr(&unary.expr)?;
                    ops::unary(op, value).at(op.span())
                }
            },
            Expr::Binary(binary) => self.eval_binary(&binary.left, binary.op, &binary.right),
            Expr::Ternary(ternary) => {
                let branch = if self.eval_bool(&ternary.cond)? {
                    &ternary.if_true
                } else {
                    &ternary.if_false
                };
                self.eval_expr(branch)
            }
            Expr::Postfix(_) => unsupported("increment/decrement", span),
            Expr::Index(_) => unsupported("index access", span),
            Expr::CallOptions(_) => unsupported("call options", span),
            Expr::Type(ty) => unsupported(format!("type `{ty}` used as a value"), span),
            Expr::TypeCall(_) => unsupported("`type(..)` without member access", span),
            Expr::Array(_) => unsupported("array literal", span),
            Expr::New(_) => unsupported("`new` expression", span),
            Expr::Delete(_) => unsupported("`delete` expression", span),
        }
    }

    fn resolve(&mut self, path: SolPath, span: Span) -> Result<Value, R::Error> {
        if RUNTIME_ROOTS.iter().any(|root| path.first() == root) {
            return unsupported(format!("`{path}` is not a compile-time constant"), span);
        }
        let resolved = if path.len() == 1 {
            self.resolver.resolve_ident(path.first())
        } else {
            self.resolver.resolve(&path)
        };
        match resolved {
            Ok(Resolved { expr, resolver }) => self.eval_expr_with(expr, resolver),
            Err(error) => Err(EvalError::new(
                EvalErrorKind::Resolver {
                    path: path.to_string(),
                    error,
                },
                span,
            )),
        }
    }

    fn eval_member(&mut self, base: &Expr, member: &Expr) -> Result<Value, R::Error> {
        let span = member.span();
        let Expr::Ident(name) = member else {
            return unsupported("member access", span);
        };
        if let Expr::TypeCall(call) = base {
            return type_member(&call.ty, name).at(span);
        }
        if name == "length" {
            return match self.eval_expr(base)? {
                Value::Bytes(data, _) => Ok(Value::uint256(data.len())),
                Value::Word(_, Ty::FixedBytes(len)) => Ok(Value::uint256(len.into())),
                other => {
                    type_err(format!("`{}` has no member `length`", other.type_name())).at(span)
                }
            };
        }
        match expr_path(base) {
            Some(mut path) => {
                path.push(name.clone());
                self.resolve(path, span)
            }
            None => unsupported(format!("member access `.{name}`"), span),
        }
    }

    fn eval_call(&mut self, callee: &Expr, args: &ArgList, span: Span) -> Result<Value, R::Error> {
        let args = args_list(args, span)?;
        match callee {
            Expr::Type(ty) => {
                let [value] = self.eval_args(&ty.to_string(), args, span)?;
                value.convert(ty).at(span)
            }
            Expr::Ident(name) if name == "keccak256" => {
                let [data] = self.eval_args("keccak256", args, span)?;
                let hash = keccak256(data.into_bytes("keccak256").at(span)?);
                Ok(Value::Word(U256::from_be_bytes(hash), Ty::FixedBytes(32)))
            }
            Expr::Ident(name) if name == "addmod" || name == "mulmod" => {
                let args: [Value; 3] = self.eval_args(&name.as_string(), args, span)?;
                let mut words = [U256::ZERO; 3];
                for (word, arg) in words.iter_mut().zip(args) {
                    *word = arg
                        .convert(&Type::Uint(span, None))
                        .and_then(Value::into_scalar)
                        .at(span)?
                        .0;
                }
                let [a, b, m] = words;
                if m.is_zero() {
                    return Err(EvalError::new(EvalErrorKind::DivisionByZero, span));
                }
                let r = if name == "addmod" {
                    a.add_mod(b, m)
                } else {
                    a.mul_mod(b, m)
                };
                Ok(Value::Word(r, Ty::UINT256))
            }
            Expr::Member(member) => {
                let Expr::Ident(method) = &*member.member else {
                    return unsupported("function call", span);
                };
                match &*member.expr {
                    Expr::Ident(abi) if abi == "abi" => self.eval_abi(method, args, span),
                    Expr::Type(ty @ (Type::Bytes(_) | Type::String(_))) if method == "concat" => {
                        self.eval_concat(ty, args)
                    }
                    _ => unsupported(format!("call to `.{method}`"), span),
                }
            }
            Expr::Ident(name) => unsupported(format!("call to `{name}`"), span),
            _ => unsupported("function call", span),
        }
    }

    fn eval_concat(&mut self, ty: &Type, args: &Args) -> Result<Value, R::Error> {
        let kind = if matches!(ty, Type::Bytes(_)) {
            BytesKind::Bytes
        } else {
            BytesKind::String
        };
        let mut data = Vec::new();
        for arg in args {
            match self.eval_expr(arg)? {
                Value::Bytes(bytes, _) => data.extend(bytes),
                Value::Word(word, Ty::FixedBytes(len)) if kind == BytesKind::Bytes => {
                    data.extend(&word.to_be_bytes::<32>()[..len as usize]);
                }
                other => {
                    return type_err(format!("`{ty}.concat` cannot take `{}`", other.type_name()))
                        .at(arg.span());
                }
            }
        }
        Ok(Value::Bytes(data, kind))
    }

    fn eval_abi(&mut self, method: &SolIdent, args: &Args, span: Span) -> Result<Value, R::Error> {
        let method = method.as_string();
        if !matches!(
            method.as_str(),
            "encode" | "encodePacked" | "encodeWithSelector" | "encodeWithSignature"
        ) {
            return unsupported(format!("`abi.{method}`"), span);
        }
        let values = args
            .iter()
            .map(|arg| self.eval_expr(arg))
            .collect::<Result<Vec<_>, _>>()?;
        let data = match method.as_str() {
            "encode" => value::abi_encode(&values),
            "encodePacked" => value::abi_encode_packed(&values).at(span)?,
            _ => {
                let Some((first, rest)) = values.split_first() else {
                    return type_err(format!("`abi.{method}` expects at least 1 argument"))
                        .at(span);
                };
                let selector = if method == "encodeWithSelector" {
                    let bytes4 = Type::FixedBytes(span, NonZeroU16::new(4).unwrap());
                    let (selector, _) = first
                        .clone()
                        .convert(&bytes4)
                        .and_then(Value::into_scalar)
                        .at(span)?;
                    selector.to_be_bytes::<32>()
                } else {
                    keccak256(
                        first
                            .clone()
                            .into_bytes("abi.encodeWithSignature")
                            .at(span)?,
                    )
                };
                [&selector[..4], &value::abi_encode(rest)].concat()
            }
        };
        Ok(Value::Bytes(data, BytesKind::Bytes))
    }

    fn eval_binary(&mut self, lhs: &Expr, op: BinOp, rhs: &Expr) -> Result<Value, R::Error> {
        let span = op.span();
        match op {
            BinOp::And(..) => Ok(Value::bool(self.eval_bool(lhs)? && self.eval_bool(rhs)?)),
            BinOp::Or(..) => Ok(Value::bool(self.eval_bool(lhs)? || self.eval_bool(rhs)?)),
            _ if op.is_assignment_op() => unsupported("assignment", span),
            BinOp::Sar(..) => unsupported("operator `>>>`", span),
            _ => {
                let a = self.eval_scalar(lhs)?;
                let b = self.eval_scalar(rhs)?;
                ops::binary(op, a, b).at(span)
            }
        }
    }

    fn eval_scalar(&mut self, expr: &Expr) -> Result<(U256, Ty), R::Error> {
        self.eval_expr(expr)?.into_scalar().at(expr.span())
    }

    fn eval_bool(&mut self, expr: &Expr) -> Result<bool, R::Error> {
        Ok(!self.eval_scalar(expr)?.0.is_zero())
    }

    fn eval_args<const N: usize>(
        &mut self,
        name: &str,
        args: &Args,
        span: Span,
    ) -> Result<[Value; N], R::Error> {
        if args.len() != N {
            return type_err(format!(
                "`{name}` expects {N} argument(s), found {}",
                args.len()
            ))
            .at(span);
        }
        let values = args
            .iter()
            .map(|arg| self.eval_expr(arg))
            .collect::<Result<Vec<_>, _>>()?;
        Ok(values.try_into().unwrap_or_else(|_| unreachable!()))
    }
}

fn args_list<E>(args: &ArgList, span: Span) -> Result<&Args, E> {
    match &args.list {
        ArgListImpl::Unnamed(args) => Ok(args),
        ArgListImpl::Named(_) => unsupported("named arguments", span),
    }
}

fn type_member<E>(ty: &Type, name: &SolIdent) -> std::result::Result<Value, EvalErrorKind<E>> {
    let (signed, size) = match ty {
        Type::Uint(_, size) => (false, *size),
        Type::Int(_, size) => (true, *size),
        _ => return Err(EvalErrorKind::Unsupported(format!("`type({ty}).{name}`"))),
    };
    let bits = value::int_bits(size, ty)?;
    let ty = Ty::Int { signed, bits };
    let max = value::low_mask(if signed { bits - 1 } else { bits });
    if name == "max" {
        Ok(Value::Word(max, ty))
    } else if name == "min" {
        Ok(Value::Word(if signed { !max } else { U256::ZERO }, ty))
    } else {
        Err(EvalErrorKind::Unsupported(format!("`type({ty}).{name}`")))
    }
}

fn expr_path(expr: &Expr) -> Option<SolPath> {
    match expr {
        Expr::Ident(ident) => Some(iter::once(ident.clone()).collect()),
        Expr::Member(member) => {
            let Expr::Ident(ident) = &*member.member else {
                return None;
            };
            let mut path = expr_path(&member.expr)?;
            path.push(ident.clone());
            Some(path)
        }
        _ => None,
    }
}

fn unsupported<T, E>(what: impl Into<String>, span: Span) -> Result<T, E> {
    Err(EvalError::new(
        EvalErrorKind::Unsupported(what.into()),
        span,
    ))
}

fn keccak256(data: impl AsRef<[u8]>) -> [u8; 32] {
    Keccak256::digest(data).into()
}
