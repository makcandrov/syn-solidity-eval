use crate::{
    error::{EvalErrorKind, type_err},
    value::{Ty, Value},
};
use alloy_primitives::U256;
use syn_solidity::{BinOp, UnOp};

const SIGN_BIT: U256 = U256::from_limbs([0, 0, 0, 1 << 63]);

pub(crate) fn binary<E>(
    op: BinOp,
    (a, ta): (U256, Ty),
    (b, tb): (U256, Ty),
) -> Result<Value, EvalErrorKind<E>> {
    match op {
        BinOp::Shl(..) | BinOp::Shr(..) => {
            if !ta.is_integer() && !matches!(ta, Ty::FixedBytes(_)) {
                return type_err(format!("operator `{op}` cannot be applied to `{ta}`"));
            }
            let n = shift_amount(b, tb)?;
            let word = match op {
                BinOp::Shl(..) => a.wrapping_shl(n),
                _ if ta.is_signed() => a.arithmetic_shr(n),
                _ => a.wrapping_shr(n),
            };
            return Ok(Value::word(word, ta));
        }
        BinOp::Pow(..) => {
            if !ta.is_integer() {
                return type_err(format!("operator `{op}` cannot be applied to `{ta}`"));
            }
            if !tb.is_integer() || (tb.is_signed() && b.bit(255)) {
                return type_err("exponent must be a non-negative integer");
            }
            return Ok(Value::word(a.wrapping_pow(b), ta));
        }
        _ => {}
    }

    let (ty, a, b) = unify((a, ta), (b, tb))?;
    let invalid = || type_err(format!("operator `{op}` cannot be applied to `{ty}`"));
    let word = match op {
        BinOp::Eq(..) => return Ok(Value::bool(a == b)),
        BinOp::Neq(..) => return Ok(Value::bool(a != b)),
        BinOp::Lt(..) | BinOp::Le(..) | BinOp::Gt(..) | BinOp::Ge(..) => {
            if ty == Ty::Bool {
                return invalid();
            }
            let ord = if ty.is_signed() {
                (a ^ SIGN_BIT).cmp(&(b ^ SIGN_BIT))
            } else {
                a.cmp(&b)
            };
            return Ok(Value::bool(match op {
                BinOp::Lt(..) => ord.is_lt(),
                BinOp::Le(..) => ord.is_le(),
                BinOp::Gt(..) => ord.is_gt(),
                _ => ord.is_ge(),
            }));
        }
        BinOp::BitAnd(..) | BinOp::BitOr(..) | BinOp::BitXor(..) => {
            if !ty.is_integer() && !matches!(ty, Ty::FixedBytes(_)) {
                return invalid();
            }
            match op {
                BinOp::BitAnd(..) => a & b,
                BinOp::BitOr(..) => a | b,
                _ => a ^ b,
            }
        }
        BinOp::Add(..) | BinOp::Sub(..) | BinOp::Mul(..) | BinOp::Div(..) | BinOp::Rem(..) => {
            if !ty.is_integer() {
                return invalid();
            }
            match op {
                BinOp::Add(..) => a.wrapping_add(b),
                BinOp::Sub(..) => a.wrapping_sub(b),
                BinOp::Mul(..) => a.wrapping_mul(b),
                _ if b.is_zero() => return Err(EvalErrorKind::DivisionByZero),
                BinOp::Div(..) if ty.is_signed() => sdiv(a, b),
                BinOp::Div(..) => a / b,
                _ if ty.is_signed() => smod(a, b),
                _ => a % b,
            }
        }
        _ => return Err(EvalErrorKind::Unsupported(format!("operator `{op}`"))),
    };
    Ok(Value::word(word, ty))
}

pub(crate) fn unary<E>(op: UnOp, value: Value) -> Result<Value, EvalErrorKind<E>> {
    let (word, ty) = value.into_scalar()?;
    match op {
        UnOp::Not(..) => Ok(Value::bool(word.is_zero())),
        UnOp::Neg(..) if ty.is_integer() => {
            Ok(Value::word(word.wrapping_neg(), signed_literal(ty)))
        }
        UnOp::BitNot(..) if ty.is_integer() || matches!(ty, Ty::FixedBytes(_)) => {
            Ok(Value::word(!word, signed_literal(ty)))
        }
        UnOp::Increment(..) | UnOp::Decrement(..) => {
            Err(EvalErrorKind::Unsupported("increment/decrement".into()))
        }
        _ => type_err(format!("operator `{op}` cannot be applied to `{ty}`")),
    }
}

fn unify<E>(
    (a, ta): (U256, Ty),
    (b, tb): (U256, Ty),
) -> Result<(Ty, U256, U256), EvalErrorKind<E>> {
    let ty = match (ta, tb) {
        (Ty::Literal { signed: sa }, Ty::Literal { signed: sb }) => {
            Ty::Literal { signed: sa || sb }
        }
        (Ty::Literal { .. }, _) => tb,
        (_, Ty::Literal { .. }) => ta,
        (
            Ty::Int {
                signed: sa,
                bits: ba,
            },
            Ty::Int {
                signed: sb,
                bits: bb,
            },
        ) => Ty::Int {
            signed: sa || sb,
            bits: ba.max(bb),
        },
        (Ty::FixedBytes(la), Ty::FixedBytes(lb)) => Ty::FixedBytes(la.max(lb)),
        _ if ta == tb => ta,
        _ => return type_err(format!("mismatched types `{ta}` and `{tb}`")),
    };
    Ok((ty, Value::implicit(a, ta, ty)?, Value::implicit(b, tb, ty)?))
}

fn shift_amount<E>(n: U256, ty: Ty) -> Result<usize, EvalErrorKind<E>> {
    if !ty.is_integer() || (ty.is_signed() && n.bit(255)) {
        return type_err("shift amount must be a non-negative integer");
    }
    Ok(if n > U256::from(256) {
        256
    } else {
        n.as_limbs()[0] as usize
    })
}

// Negating or complementing a literal yields a negative rational in Solidity.
const fn signed_literal(ty: Ty) -> Ty {
    match ty {
        Ty::Literal { .. } => Ty::Literal { signed: true },
        _ => ty,
    }
}

fn abs(x: U256) -> U256 {
    if x.bit(255) { x.wrapping_neg() } else { x }
}

fn sdiv(a: U256, b: U256) -> U256 {
    let q = abs(a) / abs(b);
    if a.bit(255) != b.bit(255) {
        q.wrapping_neg()
    } else {
        q
    }
}

fn smod(a: U256, b: U256) -> U256 {
    let r = abs(a) % abs(b);
    if a.bit(255) { r.wrapping_neg() } else { r }
}
