use crate::error::{EvalErrorKind, type_err};
use alloy_primitives::U256;
use std::{fmt, num::NonZeroU16};
use syn_solidity::Type;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Ty {
    Literal { signed: bool },
    Int { signed: bool, bits: u16 },
    Address,
    Bool,
    FixedBytes(u8),
}

impl Ty {
    pub(crate) const UINT256: Self = Self::Int {
        signed: false,
        bits: 256,
    };

    pub(crate) const fn is_signed(self) -> bool {
        matches!(
            self,
            Self::Literal { signed: true } | Self::Int { signed: true, .. }
        )
    }

    pub(crate) const fn is_integer(self) -> bool {
        matches!(self, Self::Literal { .. } | Self::Int { .. })
    }

    pub(crate) fn normalize(self, word: U256) -> U256 {
        match self {
            Self::Literal { .. } => word,
            Self::Int {
                signed: false,
                bits,
            } => word & low_mask(bits),
            Self::Int { signed: true, bits } => sign_extend(word, bits),
            Self::Address => word & low_mask(160),
            Self::Bool => U256::from(!word.is_zero()),
            Self::FixedBytes(len) => word & high_mask(len),
        }
    }
}

impl fmt::Display for Ty {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Literal { .. } => f.write_str("number literal"),
            Self::Int { signed: true, bits } => write!(f, "int{bits}"),
            Self::Int {
                signed: false,
                bits,
            } => write!(f, "uint{bits}"),
            Self::Address => f.write_str("address"),
            Self::Bool => f.write_str("bool"),
            Self::FixedBytes(len) => write!(f, "bytes{len}"),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum BytesKind {
    Literal,
    Bytes,
    String,
}

#[derive(Clone, Debug)]
pub(crate) enum Value {
    Word(U256, Ty),
    Bytes(Vec<u8>, BytesKind),
}

impl Value {
    pub(crate) fn word(word: U256, ty: Ty) -> Self {
        Self::Word(ty.normalize(word), ty)
    }

    pub(crate) const fn literal(word: U256) -> Self {
        Self::Word(word, Ty::Literal { signed: false })
    }

    pub(crate) fn bool(value: bool) -> Self {
        Self::Word(U256::from(value), Ty::Bool)
    }

    pub(crate) fn uint256(value: usize) -> Self {
        Self::Word(U256::from(value), Ty::UINT256)
    }

    pub(crate) fn type_name(&self) -> String {
        match self {
            Self::Word(_, ty) => ty.to_string(),
            Self::Bytes(_, BytesKind::Literal) => "string literal".into(),
            Self::Bytes(_, BytesKind::Bytes) => "bytes".into(),
            Self::Bytes(_, BytesKind::String) => "string".into(),
        }
    }

    pub(crate) fn into_scalar<E>(self) -> Result<(U256, Ty), EvalErrorKind<E>> {
        match self {
            Self::Word(word, ty) => Ok((word, ty)),
            Self::Bytes(data, BytesKind::Literal) if data.len() <= 32 => {
                let len = data.len().max(1) as u8;
                Ok((left_align(&data), Ty::FixedBytes(len)))
            }
            other => type_err(format!(
                "`{}` value does not fit in a 256-bit word",
                other.type_name()
            )),
        }
    }

    pub(crate) fn into_bytes<E>(self, context: &str) -> Result<Vec<u8>, EvalErrorKind<E>> {
        match self {
            Self::Bytes(data, _) => Ok(data),
            Self::Word(_, ty) => type_err(format!("{context} expects bytes, found `{ty}`")),
        }
    }

    pub(crate) fn convert<E>(self, target: &Type) -> Result<Self, EvalErrorKind<E>> {
        let mismatch = |from: &Self| {
            type_err(format!(
                "cannot convert `{}` to `{target}`",
                from.type_name()
            ))
        };
        match target {
            Type::Uint(_, size) | Type::Int(_, size) => {
                let signed = matches!(target, Type::Int(..));
                let bits = int_bits(*size, target)?;
                let word = match self {
                    Self::Word(word, Ty::FixedBytes(len)) => word >> (256 - 8 * len as usize),
                    Self::Word(word, _) => word,
                    Self::Bytes(..) => return mismatch(&self),
                };
                Ok(Self::word(word, Ty::Int { signed, bits }))
            }
            Type::Address(..) => match self {
                Self::Word(word, Ty::FixedBytes(len)) => {
                    Ok(Self::word(word >> (256 - 8 * len as usize), Ty::Address))
                }
                Self::Word(word, Ty::Literal { .. } | Ty::Int { .. } | Ty::Address) => {
                    Ok(Self::word(word, Ty::Address))
                }
                _ => mismatch(&self),
            },
            Type::Bool(_) => match self {
                Self::Word(_, Ty::Bool) => Ok(self),
                _ => mismatch(&self),
            },
            Type::FixedBytes(_, len) => {
                let len = match u8::try_from(len.get()) {
                    Ok(len @ 1..=32) => len,
                    _ => return Err(EvalErrorKind::Unsupported(format!("type `{target}`"))),
                };
                let ty = Ty::FixedBytes(len);
                match self {
                    Self::Word(word, Ty::FixedBytes(_)) => Ok(Self::word(word, ty)),
                    Self::Word(word, Ty::Literal { signed: false }) => {
                        literal_to_fixed_bytes(word, len).map(|word| Self::Word(word, ty))
                    }
                    Self::Word(word, Ty::Int { bits, .. }) if bits == 8 * len as u16 => {
                        Ok(Self::Word(word << (256 - bits as usize), ty))
                    }
                    Self::Word(word, Ty::Address) if len == 20 => Ok(Self::Word(word << 96, ty)),
                    Self::Bytes(ref data, kind)
                        if kind != BytesKind::Literal || data.len() <= len as usize =>
                    {
                        Ok(Self::word(left_align(&data[..data.len().min(32)]), ty))
                    }
                    _ => mismatch(&self),
                }
            }
            Type::Bytes(_) => match self {
                Self::Bytes(data, _) => Ok(Self::Bytes(data, BytesKind::Bytes)),
                _ => mismatch(&self),
            },
            Type::String(_) => match self {
                Self::Bytes(data, _) => Ok(Self::Bytes(data, BytesKind::String)),
                _ => mismatch(&self),
            },
            _ => Err(EvalErrorKind::Unsupported(format!(
                "conversion to `{target}`"
            ))),
        }
    }

    pub(crate) fn implicit<E>(word: U256, from: Ty, to: Ty) -> Result<U256, EvalErrorKind<E>> {
        match (from, to) {
            (Ty::Literal { .. }, Ty::Literal { .. } | Ty::Int { .. } | Ty::Address) => {
                Ok(to.normalize(word))
            }
            (Ty::Literal { signed: false }, Ty::FixedBytes(len)) => {
                literal_to_fixed_bytes(word, len)
            }
            (Ty::Int { .. }, Ty::Int { .. }) | (Ty::FixedBytes(_), Ty::FixedBytes(_)) => Ok(word),
            _ if from == to => Ok(word),
            _ => type_err(format!("cannot implicitly convert `{from}` to `{to}`")),
        }
    }
}

pub(crate) fn abi_encode(values: &[Value]) -> Vec<u8> {
    let head_len = 32 * values.len();
    let mut head = Vec::with_capacity(head_len);
    let mut tail = Vec::new();
    for value in values {
        match value {
            Value::Word(word, _) => head.extend(word.to_be_bytes::<32>()),
            Value::Bytes(data, _) => {
                head.extend(U256::from(head_len + tail.len()).to_be_bytes::<32>());
                tail.extend(U256::from(data.len()).to_be_bytes::<32>());
                tail.extend(data);
                tail.resize(tail.len().next_multiple_of(32), 0);
            }
        }
    }
    head.extend(tail);
    head
}

pub(crate) fn abi_encode_packed<E>(values: &[Value]) -> Result<Vec<u8>, EvalErrorKind<E>> {
    let mut out = Vec::new();
    for value in values {
        let (word, ty) = match value {
            Value::Bytes(data, _) => {
                out.extend(data);
                continue;
            }
            Value::Word(word, ty) => (word.to_be_bytes::<32>(), *ty),
        };
        match ty {
            Ty::Literal { .. } => {
                return type_err(
                    "cannot packed-encode a number literal, convert it to a sized type first",
                );
            }
            Ty::Int { bits, .. } => out.extend(&word[32 - bits.div_ceil(8) as usize..]),
            Ty::Address => out.extend(&word[12..]),
            Ty::Bool => out.push(word[31]),
            Ty::FixedBytes(len) => out.extend(&word[..len as usize]),
        }
    }
    Ok(out)
}

pub(crate) fn int_bits<E>(size: Option<NonZeroU16>, ty: &Type) -> Result<u16, EvalErrorKind<E>> {
    match size.map_or(256, NonZeroU16::get) {
        bits @ 8..=256 if bits % 8 == 0 => Ok(bits),
        _ => Err(EvalErrorKind::Unsupported(format!("type `{ty}`"))),
    }
}

fn literal_to_fixed_bytes<E>(word: U256, len: u8) -> Result<U256, EvalErrorKind<E>> {
    let shift = 256 - 8 * len as usize;
    if word.wrapping_shr(8 * len as usize).is_zero() {
        Ok(word << shift)
    } else {
        type_err(format!("number literal does not fit in `bytes{len}`"))
    }
}

pub(crate) fn left_align(data: &[u8]) -> U256 {
    let mut buf = [0u8; 32];
    buf[..data.len()].copy_from_slice(data);
    U256::from_be_bytes(buf)
}

pub(crate) fn low_mask(bits: u16) -> U256 {
    U256::MAX.wrapping_shr(256 - bits as usize)
}

fn high_mask(len: u8) -> U256 {
    !U256::MAX.wrapping_shr(8 * len as usize)
}

fn sign_extend(word: U256, bits: u16) -> U256 {
    let mask = low_mask(bits);
    let word = word & mask;
    if bits < 256 && word.bit(bits as usize - 1) {
        word | !mask
    } else {
        word
    }
}
