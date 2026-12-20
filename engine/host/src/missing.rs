//! What a plugin gets back from a function Rustcordia doesn't have yet.
//!
//! Sunbird's interface already lets a function be missing from a Discord build, and plugins are
//! written to carry on without it. So a missing function answers the way a missing feature would:
//! an error that says so where it can return one, else an empty value. Only one that has to hand
//! back an object gets a placeholder, which does nothing.

use wasmtime::component::{ResourceType, Val, types::Type};

/// Makes a placeholder object of a type, when it is one of ours.
pub type Mint<'a> = &'a mut dyn FnMut(&ResourceType) -> Option<Val>;

/// Error names that mean "this isn't here", best first.
const ABSENT: [&str; 6] = ["not-found-in-this-build", "unsupported", "not-supported", "not-on-this-platform", "not-found", "failed"];
const TEXT: &str = "Rustcordia doesn't have this yet";

/// The answer for a missing function returning `ty`, or `None` if there is no safe one.
pub fn answer(ty: &Type, mint: Mint<'_>) -> Option<Val> {
    Some(match ty {
        Type::Result(result) => Val::Result(Err(match result.err() {
            None => None,
            Some(err) => Some(Box::new(error(&err, mint)?)),
        })),
        _ => empty(ty, mint)?,
    })
}

fn error(ty: &Type, mint: Mint<'_>) -> Option<Val> {
    match ty {
        Type::String => Some(Val::String(TEXT.into())),
        Type::Enum(cases) => {
            let names: Vec<&str> = cases.names().collect();
            let best = ABSENT.iter().find(|name| names.contains(name)).copied().or(names.first().copied())?;
            Some(Val::Enum(best.into()))
        }
        Type::Variant(variant) => {
            let cases: Vec<_> = variant.cases().collect();
            let best = ABSENT
                .iter()
                .find_map(|name| cases.iter().find(|case| case.name == *name))
                .or_else(|| cases.iter().find(|case| case.ty.is_none()))
                .or(cases.first())?;
            let payload = match &best.ty {
                None => None,
                Some(Type::String) => Some(Box::new(Val::String(TEXT.into()))),
                Some(ty) => Some(Box::new(empty(ty, mint)?)),
            };
            Some(Val::Variant(best.name.into(), payload))
        }
        other => empty(other, mint),
    }
}

/// The emptiest value of `ty`.
pub fn empty(ty: &Type, mint: Mint<'_>) -> Option<Val> {
    Some(match ty {
        Type::Bool => Val::Bool(false),
        Type::S8 => Val::S8(0),
        Type::U8 => Val::U8(0),
        Type::S16 => Val::S16(0),
        Type::U16 => Val::U16(0),
        Type::S32 => Val::S32(0),
        Type::U32 => Val::U32(0),
        Type::S64 => Val::S64(0),
        Type::U64 => Val::U64(0),
        Type::Float32 => Val::Float32(0.0),
        Type::Float64 => Val::Float64(0.0),
        Type::Char => Val::Char('\0'),
        Type::String => Val::String(String::new()),
        Type::List(_) => Val::List(Vec::new()),
        Type::Map(_) => Val::Map(Vec::new()),
        Type::Option(_) => Val::Option(None),
        Type::Flags(_) => Val::Flags(Vec::new()),
        Type::Result(_) => answer(ty, mint)?,
        Type::Enum(cases) => Val::Enum(cases.names().next()?.into()),
        Type::Record(record) => Val::Record(
            record.fields().map(|field| Some((field.name.to_owned(), empty(&field.ty, mint)?))).collect::<Option<_>>()?,
        ),
        Type::Tuple(tuple) => Val::Tuple(tuple.types().map(|ty| empty(&ty, mint)).collect::<Option<_>>()?),
        Type::Variant(variant) => {
            let mut cases: Vec<_> = variant.cases().collect();
            // A case that says "nothing" first, like `value.none`.
            cases.sort_by_key(|case| (case.ty.is_some(), !matches!(case.name, "none" | "keep" | "empty")));
            let mut found = None;
            for case in &cases {
                found = match &case.ty {
                    None => Some(Val::Variant(case.name.into(), None)),
                    Some(ty) => empty(ty, mint).map(|value| Val::Variant(case.name.into(), Some(Box::new(value)))),
                };
                if found.is_some() {
                    break;
                }
            }
            found?
        }
        Type::Own(ty) => mint(ty)?,
        Type::FixedLengthList(_) | Type::Borrow(_) | Type::Future(_) | Type::Stream(_) | Type::ErrorContext => {
            return None;
        }
    })
}
